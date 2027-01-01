//! operator/launch.mjs(와 guard-command.mjs, supervisor.mjs): 세션 설정, 자식 claude 실행, 하달 이름 공간 정리.
use super::cmd::agy_operator::Seat;
use super::exec::{env_get, exec_file, new_command, node_bin, Env, Opts};
use super::model_exec::{is_script, kill_tree, launcher, Utf8Stream};
use super::sys;
use crate::jsx::{get, js_str, truthy, utf16_prefix};
use crate::job::process_alive;
use regex::Regex;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const MODES: [&str; 3] = ["work", "research", "reflect"];
pub const DEFAULT_OPERATOR_MODEL: &str = "sonnet";

static HANDOFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h[1-9][0-9]*$").expect("regex"));
static UNSAFE: LazyLock<Regex> = LazyLock::new(|| Regex::new("[\"`$%\\p{Cc}\\p{Zl}\\p{Zp}]").expect("regex"));
static FRONTMATTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^---\r?\n(?s:.)*?\r?\n---\r?\n(?:\r?\n)?").expect("regex"));
static ABSOLUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([a-zA-Z]:/|/)").expect("regex"));
static ISSUE_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[1-9][0-9]{0,8}$").expect("regex"));
static OPERATOR_MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._:\[\]-]*$").expect("regex"));
static ISSUE_BRANCH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(h[1-9][0-9]*)/issue-([1-9][0-9]*)$").expect("regex"));

pub fn fwd(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_string()
}
fn show(v: Option<&Value>, n: usize) -> String {
    utf16_prefix(&serde_json::to_string(&js_str(v)).expect("string"), n)
}

fn tool_list(mode: &str) -> Option<&'static str> {
    match mode {
        "work" => Some("Bash Write Edit Read Glob Grep"),
        "research" => Some("Bash Write Read Glob Grep WebFetch WebSearch Agent"),
        "reflect" => Some("Bash Write Read Glob Grep"),
        "advise" => Some("Read Glob Grep"),
        _ => None,
    }
}

fn check_handoff(handoff: Option<&Value>) -> Result<String, String> {
    match handoff {
        Some(Value::String(h)) if HANDOFF.is_match(h) => Ok(h.clone()),
        other => Err(format!("하달 이름이 올바르지 않습니다: {}", show(other, 40))),
    }
}
fn check_handoff_str(handoff: &str) -> Result<(), String> {
    check_handoff(Some(&Value::String(handoff.to_string()))).map(|_| ())
}

pub fn prune_dead_pids(pids: &[Value], alive: &dyn Fn(u32) -> bool) -> Vec<Value> {
    pids.iter().filter(|p| p.as_u64().is_some_and(|p| alive(p as u32))).cloned().collect()
}

pub fn is_stopped(run: &str, handoff: &str) -> bool {
    Path::new(&format!("{}/handoffs/{handoff}/stopped.json", fwd(run))).exists()
}

/// SKILL.md 머리의 frontmatter를 뗀다.
pub fn strip_frontmatter(text: &str) -> &str {
    FRONTMATTER.find(text).map(|m| &text[m.end()..]).unwrap_or(text)
}

fn error_code(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "ENOENT".into(),
        std::io::ErrorKind::PermissionDenied => "EACCES".into(),
        std::io::ErrorKind::AlreadyExists => "EEXIST".into(),
        _ => e.to_string(),
    }
}

pub fn load_mode_docs(mode: &str, harness_dir: &str) -> Result<String, String> {
    if !MODES.contains(&mode) {
        return Err(format!("알 수 없는 모드입니다: {}", show(Some(&Value::String(mode.into())), 40)));
    }
    let mut parts = Vec::new();
    for name in ["AGENT.md".to_string(), format!("skills/operator-{mode}/SKILL.md")] {
        let file = format!("{}/operator/{name}", fwd(harness_dir));
        let text = fs::read(&file).map_err(|e| format!("모드 문서를 읽을 수 없습니다: {file} ({})", error_code(&e)))?;
        parts.push(strip_frontmatter(&String::from_utf8_lossy(&text)).to_string());
    }
    Ok(parts.join("\n\n"))
}

/// os.homedir()
pub fn home_dir(env: &Env) -> String {
    env_get(env, "USERPROFILE").filter(|v| !v.is_empty()).cloned().or_else(|| std::env::home_dir().map(|p| p.to_string_lossy().into_owned())).unwrap_or_default()
}
/// os.tmpdir()
pub fn tmp_dir(env: &Env) -> String {
    let pick = |k: &str| env_get(env, k).filter(|v| !v.is_empty()).cloned();
    let dir = pick("TEMP").or_else(|| pick("TMP")).unwrap_or_else(|| format!("{}\\temp", pick("SystemRoot").or_else(|| pick("windir")).unwrap_or_default()));
    if dir.len() > 1 && dir.ends_with('\\') && !dir.ends_with(":\\") {
        dir[..dir.len() - 1].to_string()
    } else {
        dir
    }
}

fn resolve_path(p: &str) -> std::path::PathBuf {
    std::path::absolute(if p.is_empty() { "." } else { p }).unwrap_or_else(|_| p.into())
}

/// 하네스 세션에 섞이면 안 되는 CLAUDE.md 목록.
pub fn claude_md_excludes(dir: &str, home: &str) -> Vec<String> {
    let trim = |p: &str| fwd(p);
    let h = trim(home);
    let mut out = vec![format!("{h}/.claude/CLAUDE.md"), format!("{h}/.claude/rules/**")];
    let mut cur = resolve_path(dir);
    while let Some(up) = cur.parent().map(Path::to_path_buf) {
        let u = trim(&up.to_string_lossy());
        out.push(format!("{u}/CLAUDE.md"));
        out.push(format!("{u}/CLAUDE.local.md"));
        cur = up;
    }
    let mut seen = HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

/// 훅 명령은 셸이 해석하므로 풀리는 문자가 든 경로와 없는 파일은 쓰지 않는다.
pub fn guard_bin_from_env(env: &Env) -> Option<String> {
    let bin = env_get(env, "HARNESS_GUARD_BIN")?;
    (!bin.is_empty() && !UNSAFE.is_match(bin) && Path::new(bin).exists()).then(|| bin.replace('\\', "/"))
}
pub fn guard_command_prefix(harness_dir: &str, env: &Env) -> String {
    match guard_bin_from_env(env) {
        Some(bin) => format!("\"{bin}\""),
        None => format!("node \"{harness_dir}/guard.mjs\""),
    }
}
/// 감독자(job-run)를 켰으면 감싼 (bin, args).
pub fn wrap_with_job(bin: String, args: Vec<String>, env: &Env, parent_pid: u32) -> (String, Vec<String>) {
    match env_get(env, "HARNESS_JOB_BIN").filter(|j| !j.is_empty() && !UNSAFE.is_match(j) && Path::new(j).exists()) {
        Some(job) => {
            let mut wrapped = vec!["--parent".to_string(), parent_pid.to_string(), "--".to_string(), bin];
            wrapped.extend(args);
            (job.clone(), wrapped)
        }
        None => (bin, args),
    }
}

/// 세션 cwd는 실행 폴더 밖이다.
pub fn session_cwd(run: &str, handoff: &str, env: &Env) -> Result<String, String> {
    check_handoff_str(handoff)?;
    let digest = Sha1::digest(fwd(run).to_lowercase().as_bytes());
    let id: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
    Ok(format!("{}/terrarium-sessions/{id}-{handoff}", fwd(&tmp_dir(env))))
}
pub fn advise_cwd(run: &str, handoff: &str, env: &Env) -> Result<String, String> {
    Ok(format!("{}-advise", session_cwd(run, handoff, env)?))
}

/// o: { mode, handoff, run, harnessDir, issue?, worktree?, baseHandoff? }
pub fn session_settings(o: &Value, env: &Env) -> Result<Value, String> {
    let mode = get(o, "mode").and_then(Value::as_str).unwrap_or("");
    if !(MODES.contains(&mode) || mode == "worker" || mode == "advise") || !get(o, "mode").is_some_and(Value::is_string) {
        return Err(format!("알 수 없는 모드입니다: {}", show(get(o, "mode"), 40)));
    }
    let handoff = check_handoff(get(o, "handoff"))?;
    let base = get(o, "baseHandoff").filter(|v| !v.is_null());
    if base.is_some() {
        if mode != "work" {
            return Err("시작 지점 하달은 작업 모드에만 쓸 수 있습니다".into());
        }
        if check_handoff(base)? == handoff {
            return Err("시작 지점 하달은 자기 하달과 달라야 합니다".into());
        }
    }
    let worker = mode == "worker";
    let issue = get(o, "issue").filter(|v| !v.is_null());
    let text = |k: &str| js_str(get(o, k));
    let worktree = get(o, "worktree").filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default();
    if worker {
        if !ABSOLUTE.is_match(&fwd(&worktree)) {
            return Err("워커의 워크트리는 절대 경로여야 합니다".into());
        }
        if issue.is_none() {
            return Err("워커 설정에는 이슈 번호가 필요합니다".into());
        }
    } else if get(o, "worktree").is_some() {
        return Err("워크트리 인자는 워커 설정에만 쓸 수 있습니다".into());
    }
    let (run, harness_dir) = (text("run"), text("harnessDir"));
    let mut paths = vec![run.clone(), harness_dir.clone()];
    if worker {
        paths.push(worktree.clone());
    }
    for p in &paths {
        if UNSAFE.is_match(&fwd(p)) {
            return Err(format!("훅 명령에 쓸 수 없는 문자가 경로에 있습니다: {}", show(Some(&Value::String(p.clone())), 80)));
        }
    }
    let role = match mode {
        "worker" => "worker".to_string(),
        "advise" => "advisor-escalation".to_string(),
        m => format!("operator-{m}"),
    };
    let mut command = format!("{} --config \"{}/harness.json\" --role {role} --handoff {handoff}", guard_command_prefix(&fwd(&harness_dir), env), fwd(&run));
    if let Some(issue) = issue {
        let n = issue.as_f64().filter(|n| n.fract() == 0.0 && ISSUE_NUMBER.is_match(&js_str(Some(issue))));
        let Some(n) = n else { return Err("이슈 번호는 9자리 이하의 양의 정수여야 합니다".into()) };
        command.push_str(&format!(" --issue {}", n as u64));
    }
    if worker {
        command.push_str(&format!(" --worktree \"{}\"", fwd(&worktree)));
    }
    if truthy(base) {
        command.push_str(&format!(" --base-handoff {}", js_str(base)));
    }
    let who = if worker { "worker" } else { "operator" };
    let cwd = if worker {
        worktree.clone()
    } else if mode == "advise" {
        advise_cwd(&run, &handoff, env)?
    } else {
        session_cwd(&run, &handoff, env)?
    };
    let mut e = Map::new();
    let mut set = |k: &str, v: String| {
        e.insert(k.to_string(), Value::String(v));
    };
    set("HARNESS_REQUIRE_ROLE", "1".into());
    if let Some(bin) = guard_bin_from_env(env) {
        set("HARNESS_GUARD_BIN", bin);
    }
    if !worker {
        set("HARNESS_RUN_DIR", fwd(&run));
    }
    set("CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH", "1".into());
    if worker {
        set("CLAUDE_CODE_DISABLE_ADVISOR_TOOL", "1".into());
        set("PYTHONDONTWRITEBYTECODE", "1".into());
    }
    set("GIT_AUTHOR_NAME", format!("terrarium-{who}"));
    set("GIT_AUTHOR_EMAIL", format!("{who}@localhost"));
    set("GIT_COMMITTER_NAME", format!("terrarium-{who}"));
    set("GIT_COMMITTER_EMAIL", format!("{who}@localhost"));
    Ok(json!({
        "hooks": { "PreToolUse": [{ "matcher": "*", "hooks": [{ "type": "command", "command": command, "onFailure": "block" }] }] },
        "claudeMdExcludes": claude_md_excludes(&cwd, &home_dir(env)),
        "env": e,
    }))
}

pub fn operator_model(env: &Env) -> String {
    env_get(env, "HARNESS_OPERATOR_MODEL").filter(|v| OPERATOR_MODEL.is_match(v)).cloned().unwrap_or_else(|| DEFAULT_OPERATOR_MODEL.into())
}

/// 세션에 붙일 모델. None이면 붙이지 않는다(사용자 기본 모델).
/// 작업은 환경 변수, 실행 폴더에서 고른 모델, sonnet 순서다. 조사는 고른 때만 붙인다.
pub fn session_model(mode: &str, run: &str, env: &Env) -> Result<Option<String>, String> {
    if !matches!(mode, "work" | "research") {
        return Ok(None);
    }
    // 다른 회사의 모델은 other_model이 맡는다. 조사는 웹 도구가 Pi와 agy에 없어 Claude로 한다
    let chosen = super::models::role_model(run, "operator")?.filter(|id| super::models::is_claude_id(id));
    if mode == "research" {
        return Ok(chosen);
    }
    let from_env = env_get(env, "HARNESS_OPERATOR_MODEL").is_some_and(|v| OPERATOR_MODEL.is_match(v));
    Ok(Some(chosen.filter(|_| !from_env).unwrap_or_else(|| operator_model(env))))
}

/// 이 세션을 Claude가 아닌 도구(Pi, agy)로 띄울 모델(ADR 0023, 0026). 작업 세션과, 그 세션이 부르는 어드바이저가 오퍼레이터에 고른 모델을 쓴다.
/// 환경 변수로 Claude 모델을 지정했으면 그것이 먼저다.
pub fn other_model(mode: &str, run: &str, env: &Env) -> Result<Option<String>, String> {
    if !matches!(mode, "work" | "advise") || env_get(env, "HARNESS_OPERATOR_MODEL").is_some_and(|v| OPERATOR_MODEL.is_match(v)) {
        return Ok(None);
    }
    Ok(super::models::role_model(run, "operator")?.filter(|id| super::models::upper_company(id).is_some()))
}

/// operator/pi-guard.js의 PI_TOOLS와 같다. 어드바이저는 읽기만 한다
pub const PI_TOOLS: &str = "read,bash,edit,write,grep,find,ls";
const PI_READ_TOOLS: &str = "read,grep,find,ls";
/// 하네스가 띄우는 Pi는 사용자의 확장·스킬·지침 파일을 읽지 않는다. 필요한 것만 경로로 준다
pub const PI_FLAGS: [&str; 7] = ["--no-extensions", "--no-skills", "--no-mcp", "--no-context-files", "--no-prompt-templates", "--no-themes", "--no-approve"];
/// agy 세션의 출력에서 남길 뒤쪽(바이트)
const AGY_TAIL: usize = 1024 * 1024;
const PI_NOTE: &str = "\n\n# 이 세션의 도구\n\n지침의 도구 이름은 이렇게 읽는다: Bash → bash, Read → read, Grep → grep, Glob → find(이름으로 찾기)·ls(폴더 안 보기), Write → write, Edit → edit. bash의 `timeout`은 **초**다(10분 = 600). read·grep·find·ls는 실행 폴더, 대상 프로젝트, 하네스 폴더 안의 경로를 꼭 적는다. 그 밖과 비밀값 파일은 막힌다.";

/// (실행 파일, 인자, 더할 환경 변수, 뺄 환경 변수)
type PiLaunch = (String, Vec<String>, Vec<(String, String)>, Vec<String>);
fn pi_launch(s: &Session, id: &str, env: &Env) -> Result<PiLaunch, String> {
    let company = super::models::pi_upper_company(id).ok_or_else(|| format!("오퍼레이터로 쓸 수 없는 모델입니다: {id}"))?;
    let (run, home) = (fwd(s.run), fwd(s.harness_dir));
    let (bin, mut args) = pi_program(env)?;
    args.extend(["-p", "--no-session"].into_iter().chain(PI_FLAGS).chain(["--model", id]).map(str::to_string));
    let tools = if s.mode == "advise" { PI_READ_TOOLS } else { PI_TOOLS };
    args.extend(["--tools".into(), tools.into(), "-e".into(), format!("{home}/operator/pi-guard.js")]);
    let role = if s.mode == "advise" { "advisor-escalation".to_string() } else { format!("operator-{}", s.mode) };
    let mut guard = vec![node_bin(), format!("{home}/guard.mjs"), "--config".into(), format!("{run}/harness.json"), "--role".into(), role, "--handoff".into(), s.handoff.into(), "--confined".into()];
    for (flag, value) in [("--issue", s.issue.map(|n| n.to_string())), ("--base-handoff", s.base_handoff.map(str::to_string))] {
        if let Some(v) = value {
            guard.extend([flag.to_string(), v]);
        }
    }
    let mut set = vec![("HARNESS_PI_GUARD".to_string(), json!(guard).to_string())];
    let (keys, unset) = pi_keys(company, id, &run, &home, env)?;
    set.extend(keys);
    Ok((bin, args, set, unset))
}
/// Pi의 (실행 파일, 앞에 붙일 인자)
pub fn pi_program(env: &Env) -> Result<(String, Vec<String>), String> {
    let configured = env_get(env, "HARNESS_PI_BIN").filter(|b| !b.is_empty()).map(|b| super::exec::script_aware(b));
    configured.or_else(|| launcher("pi", env).map(|l| (l.bin, l.args))).ok_or_else(|| "고른 모델에 필요한 Pi(pi)를 찾지 못했습니다.".into())
}
/// (더할 환경 변수, 뺄 환경 변수)
type PiKeys = (Vec<(String, String)>, Vec<String>);
/// 그 회사의 키. 원격에서는 muse의 임시 키도 여기로 온다(remote::secrets::remote_config)
pub fn pi_keys(company: &str, id: &str, run: &str, home: &str, env: &Env) -> Result<PiKeys, String> {
    let config: Value = serde_json::from_slice(&fs::read(format!("{home}/operator/operator.config.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let names: Vec<String> = config.pointer(&format!("/runners/{company}/secretEnv")).and_then(Value::as_array).into_iter().flatten().map(|n| js_str(Some(n))).collect();
    let mut set = Vec::new();
    for name in &names {
        let found = super::env_file::read_secret(name, env, Some(run), Some(home))?.ok_or_else(|| format!("고른 모델 {id}에 필요한 비밀값 {name}이 없습니다. 앱 [설정]의 계정 탭에 넣으세요."))?;
        set.push((name.clone(), found.value));
    }
    // 로그인으로 쓰는 회사인데 사용자의 환경에 옛 키가 있으면 그것이 먼저 쓰인다: 뺀다(워커와 같다)
    let meta = super::remote::secrets::META_KEY;
    let unset = if company == "muse" && !names.iter().any(|n| n == meta) { vec![meta.to_string()] } else { Vec::new() };
    Ok((set, unset))
}

fn write_pretty(file: &str, v: &Value) -> std::io::Result<()> {
    fs::write(file, serde_json::to_string_pretty(v)?)
}

pub struct Session<'a> {
    pub mode: &'a str,
    pub handoff: &'a str,
    pub run: &'a str,
    pub harness_dir: &'a str,
    pub issue: Option<u64>,
    pub issues: &'a [u64],
    pub prompt: &'a str,
    pub timeout_ms: u64,
    pub base_handoff: Option<&'a str>,
    /// session.json의 driverPid(이 명령을 실행한 프로세스)
    pub driver_pid: u32,
}

#[derive(Default)]
pub struct SessionResult {
    pub code: i32,
    pub timed_out: bool,
    /// 어드바이저 세션의 답
    pub stdout: Option<String>,
    pub spawn_error: Option<String>,
}

/// session.json을 쓴다. 하달을 도는 쪽과 멈추는 쪽이 함께 읽고 쓴다.
pub fn write_session(file: &str, session: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(session).map_err(|e| e.to_string())?;
    super::remote::files::write_file(file, text.as_bytes()) // 한 번에 바꿔치기한다
}

pub fn launch_session(s: &Session, env: &Env) -> Result<SessionResult, String> {
    let mut o = json!({ "mode": s.mode, "handoff": s.handoff, "run": s.run, "harnessDir": s.harness_dir });
    if let Some(i) = s.issue {
        o["issue"] = json!(i);
    }
    if let Some(b) = s.base_handoff {
        o["baseHandoff"] = json!(b);
    }
    let settings = session_settings(&o, env)?;
    let advise = s.mode == "advise";
    let dir = format!("{}/handoffs/{}", fwd(s.run), s.handoff);
    let settings_file = format!("{dir}/settings-{}.json", s.mode);
    let io = |e: std::io::Error| e.to_string();
    fs::create_dir_all(&dir).map_err(io)?;
    let other = other_model(s.mode, s.run, env)?;
    let agy = other.as_ref().filter(|id| super::models::via_agy(id)).map(|id| Seat::new(s, id, env)).transpose()?;
    let cwd = match &agy {
        Some(seat) => seat.desk.clone(),
        None if advise => advise_cwd(s.run, s.handoff, env)?,
        None => session_cwd(s.run, s.handoff, env)?,
    };
    fs::create_dir_all(&cwd).map_err(io)?;
    if other.is_none() {
        write_pretty(&settings_file, &settings).map_err(io)?;
    }

    let configured = env_get(env, "HARNESS_CLAUDE_BIN").filter(|c| !c.is_empty()).cloned();
    let (bin, args) = match &configured {
        Some(c) if is_script(c) => (node_bin(), vec![c.clone()]),
        Some(c) => (c.clone(), Vec::new()),
        None => launcher("claude", env).map(|l| (l.bin, l.args)).unwrap_or_else(|| ("claude".into(), Vec::new())),
    };
    let tools = tool_list(s.mode).ok_or_else(|| format!("알 수 없는 모드입니다: {}", s.mode))?;
    let (mut bin, mut args) = (bin, args);
    let (mut set, mut unset) = (Vec::new(), Vec::new());
    if let Some(seat) = &agy {
        (bin, args) = (seat.bin.clone(), seat.args.clone());
    } else if let Some(id) = &other {
        (bin, args, set, unset) = pi_launch(s, id, env)?;
    } else {
        args.extend(["-p", "--settings", &settings_file, "--setting-sources", "user", "--allowedTools", tools, "--no-session-persistence"].map(str::to_string));
        if let Some(model) = session_model(s.mode, s.run, env)? {
            args.extend(["--model".to_string(), model]);
        }
    }
    let (bin, args) = wrap_with_job(bin, args, env, std::process::id());
    let session_json = format!("{dir}/session.json");

    let mut child_env: Env = env.clone();
    for (k, v) in settings["env"].as_object().into_iter().flatten() {
        child_env.retain(|name, _| !name.eq_ignore_ascii_case(k));
        child_env.insert(k.clone(), js_str(Some(v)));
    }
    child_env.retain(|name, _| !unset.iter().chain(set.iter().map(|(k, _)| k)).any(|k| name.eq_ignore_ascii_case(k)));
    child_env.extend(set);
    if let Some(seat) = &agy {
        child_env = super::cmd::agy_tools::hide(&child_env, &seat.home);
    }
    let spawned = new_command(&bin).map_err(str::to_string).and_then(|mut cmd| {
        crate::port::exec::set_env(&mut cmd, &child_env);
        cmd.args(&args).current_dir(&cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd.spawn().map_err(|e| error_code(&e))
    });
    if !advise {
        let mut session = json!({ "pid": spawned.as_ref().ok().map(std::process::Child::id), "startedAt": sys::iso_from_ms(sys::now_ms()), "mode": s.mode, "driverPid": s.driver_pid });
        if let Some(id) = &other {
            session["model"] = json!(id);
        }
        if !s.issues.is_empty() {
            session["issues"] = json!(s.issues);
        } else if let Some(i) = s.issue {
            session["issues"] = json!([i]);
        }
        write_session(&session_json, &session)?;
    }
    // 끝난 뒤: session.json에 endedAt과 산 pid만 얹고, 성공한 세션의 폴더는 지운다
    let finish = |result: SessionResult| {
        if !advise {
            if let Some(mut cur) = fs::read(&session_json).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(Value::is_object) {
                cur["endedAt"] = json!(sys::iso_from_ms(sys::now_ms()));
                if let Some(pids) = cur.get("pids").and_then(Value::as_array) {
                    cur["pids"] = json!(prune_dead_pids(pids, &process_alive));
                }
                let _ = write_session(&session_json, &cur);
            }
        }
        if let Some(seat) = &agy {
            seat.close();
        } else if result.spawn_error.is_none() && result.code == 0 && !result.timed_out {
            let _ = fs::remove_dir_all(&cwd);
        }
        result
    };
    let mut child = match spawned {
        Ok(c) => c,
        Err(code) => return Ok(finish(SessionResult { code: -1, spawn_error: Some(format!("spawn {bin} {code}")), ..Default::default() })),
    };
    crate::job::tie_to_parent(&child);
    let pid = child.id();
    let collected = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let out_done = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let whole = agy.is_some();
    let drain = |mut r: Box<dyn Read + Send>, keep: bool| {
        let (collected, done) = (collected.clone(), out_done.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            let mut utf8 = Utf8Stream::default();
            while let Ok(n) = r.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if keep {
                    let text = utf8.push(&buf[..n]);
                    let mut c = collected.lock().expect("stdout");
                    if whole {
                        // agy는 마지막 줄에 일을 마쳤는지를 적는다: 뒤쪽을 남긴다
                        c.push_str(&text);
                        if c.len() > 2 * AGY_TAIL {
                            let from = (c.len() - AGY_TAIL..c.len()).find(|i| c.is_char_boundary(*i)).unwrap_or(0);
                            c.drain(..from);
                        }
                    } else if c.encode_utf16().count() < 64 * 1024 {
                        c.push_str(&text);
                    }
                }
            }
            done.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
    };
    drain(Box::new(child.stdout.take().expect("stdout")), advise || whole);
    drain(Box::new(child.stderr.take().expect("stderr")), false);
    let mut stdin = child.stdin.take().expect("stdin");
    let kill = |child: &mut std::process::Child| {
        kill_tree(pid);
        let _ = child.kill();
    };
    // stop-operator가 방금 중단 표시를 썼다면 지시문을 보내지 않고 지금 끝낸다
    if is_stopped(s.run, s.handoff) {
        kill(&mut child);
    } else {
        let prompt = match (&agy, &other) {
            (Some(_), _) => super::cmd::agy_closed::asked(s.prompt),
            (None, Some(_)) => format!("{}{PI_NOTE}", s.prompt),
            _ => s.prompt.to_string(),
        };
        std::thread::spawn(move || {
            let _ = stdin.write_all(prompt.as_bytes());
        });
    }
    let started = Instant::now();
    let mut killed_at: Option<Instant> = None;
    let mut status = None;
    loop {
        if status.is_none() {
            status = child.try_wait().map_err(io)?;
        }
        if status.is_some() && out_done.load(std::sync::atomic::Ordering::SeqCst) == 2 {
            break;
        }
        match killed_at {
            None if s.timeout_ms > 0 && started.elapsed() > Duration::from_millis(s.timeout_ms) => {
                kill(&mut child);
                killed_at = Some(Instant::now());
            }
            Some(at) if at.elapsed() > Duration::from_secs(2) => break,
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let timed_out = killed_at.is_some();
    let mut code = status.and_then(|s| s.code()).unwrap_or(1);
    let mut stdout = (advise || whole).then(|| collected.lock().expect("stdout").clone());
    if whole {
        let said = stdout.as_deref().and_then(super::cmd::agy_closed::said);
        if code == 0 && said.is_none() {
            code = 1; // 종료 코드 0이어도 일을 마친 기록이 없으면 하지 않은 것이다
        }
        stdout = said.filter(|_| advise);
    }
    Ok(finish(SessionResult { code, timed_out, stdout, spawn_error: None }))
}

// ---- 하달 이름 공간 정리 ----

/// git -C <memo> <args>. 실패 메시지의 첫 줄은 원본과 같은 모양.
pub fn default_git(memo: &str, args: &[&str]) -> Result<String, String> {
    let mut full = vec!["-C".to_string(), memo.to_string()];
    full.extend(args.iter().map(|a| a.to_string()));
    exec_file("git", &full, Opts::default()).map_err(|e| format!("Command failed: git {}\n{}", full.join(" "), e.stderr))
}
pub type Git<'a> = &'a dyn Fn(&str, &[&str]) -> Result<String, String>;

fn norm(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_lowercase()
}
/// realpath.native: 앞의 \\?\ 표시는 뗀다.
pub fn real_path(p: &str) -> std::io::Result<String> {
    let s = fs::canonicalize(p)?.to_string_lossy().into_owned();
    Ok(match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => s.strip_prefix(r"\\?\").unwrap_or(&s).to_string(),
    })
}

/// 링크(심볼릭 링크·junction)이거나 실제 경로가 기대와 다르면 거부. 없는 경로는 false.
pub fn assert_plain(p: &str, expected_real: &str, what: &str) -> Result<bool, String> {
    let meta = match fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    if meta.file_type().is_symlink() {
        return Err(format!("정리를 거부합니다: {what}이(가) 링크입니다({p}). 아무것도 지우지 않았습니다."));
    }
    if norm(&real_path(p).map_err(|e| e.to_string())?) != norm(expected_real) {
        return Err(format!("정리를 거부합니다: {what}의 실제 경로가 다릅니다({p}). 아무것도 지우지 않았습니다."));
    }
    Ok(true)
}

/// 하달의 이슈 브랜치(<h>/*)나 통합 브랜치가 있으면 참.
pub fn handoff_has_work(handoff: &str, memo: &str, git: Git) -> Result<bool, String> {
    check_handoff_str(handoff)?;
    let out = git(memo, &["for-each-ref", "--format=%(refname:lstrip=2)", &format!("refs/heads/{handoff}/"), &format!("refs/heads/integration/{handoff}")])?;
    Ok(out.split('\n').map(str::trim).any(|b| b == format!("integration/{handoff}") || b.starts_with(&format!("{handoff}/"))))
}

struct Folders {
    root: String,
    exists: bool,
    folders: Vec<String>,
}
/// 링크나 밖을 가리키는 경로가 있으면 아무것도 지우기 전에 Err.
fn handoff_folders(handoff: &str, run: &str) -> Result<Folders, String> {
    let root = format!("{}/worktrees/{handoff}", run.replace('\\', "/").trim_end_matches('/'));
    let run_real = match real_path(run) {
        Ok(r) => Some(r),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let wt = &root[..root.rfind('/').expect("worktrees/<h>")];
    let exists = match &run_real {
        Some(real) => assert_plain(wt, &format!("{real}/worktrees"), "worktrees")? && assert_plain(&root, &format!("{real}/worktrees/{handoff}"), &format!("worktrees/{handoff}"))?,
        None => false,
    };
    let mut folders = Vec::new();
    if exists {
        let root_real = real_path(&root).map_err(|e| e.to_string())?;
        let mut entries: Vec<_> = fs::read_dir(&root).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
        entries.sort_by_key(|e| e.file_name().to_string_lossy().to_uppercase());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let folder = format!("{root}/{name}");
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_symlink() {
                return Err(format!("정리를 거부합니다: {folder}이(가) 링크입니다. 아무것도 지우지 않았습니다."));
            }
            if !kind.is_dir() {
                continue;
            }
            assert_plain(&folder, &format!("{root_real}/{name}"), &folder)?;
            folders.push(folder);
        }
    }
    Ok(Folders { root, exists, folders })
}

fn remove_forced(dir: &str) -> Result<(), String> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("정리 실패: 폴더를 지우지 못했습니다({dir}): {}", error_code(&e))),
    }
}
fn remove_folders(git: Git, memo: &str, f: &Folders) -> Result<(), String> {
    for folder in &f.folders {
        let _ = git(memo, &["worktree", "remove", "--force", folder]);
        remove_forced(folder)?;
    }
    if f.exists {
        remove_forced(&f.root)?;
    }
    Ok(())
}

/// 끝난 하달의 작업 폴더만 지운다(브랜치는 남긴다). 지운 폴더 이름.
pub fn remove_handoff_worktrees(handoff: &str, run: &str, memo: &str, git: Git) -> Result<Vec<String>, String> {
    check_handoff_str(handoff)?;
    let f = handoff_folders(handoff, run)?;
    remove_folders(git, memo, &f)?;
    let _ = git(memo, &["worktree", "prune"]);
    Ok(f.folders.iter().map(|p| p.rsplit('/').next().unwrap_or(p).to_string()).collect())
}

fn read_value(file: &str) -> Option<Value> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}
fn safe_positive(v: &Value) -> Option<u64> {
    v.as_f64().filter(|n| n.fract() == 0.0 && *n > 0.0 && *n <= 9_007_199_254_740_991.0).map(|n| n as u64)
}

/// 하달이 아직 도는가. 모르면 돈다고 보지 않는 것은 session.json이 없을 때뿐이다.
pub fn handoff_running(run: &str, handoff: &str) -> bool {
    let dir = format!("{run}/handoffs/{handoff}");
    if Path::new(&format!("{dir}/stopped.json")).exists() {
        return false;
    }
    if read_value(&format!("{dir}/dispatch.json")).is_some_and(|d| truthy(get(&d, "endedAt"))) {
        return false;
    }
    let Some(s) = read_value(&format!("{dir}/session.json")).filter(|s| !s.is_null()) else { return false };
    ["pid", "runnerPid", "operatorPid"].iter().filter_map(|k| get(&s, k).and_then(safe_positive)).any(|p| process_alive(p as u32))
}

/// 반영된 하달의 브랜치·작업 폴더 정리. { cleaned, failed: [{handoff, reason}] }
pub fn prune_reflected_handoffs(run: &str, memo: &str, proven: &HashSet<u64>, is_running: &dyn Fn(&str) -> bool, git: Git) -> Result<Value, String> {
    let out = git(memo, &["for-each-ref", "--format=%(refname:lstrip=2)", "refs/heads/"])?;
    let mut by_handoff: BTreeMap<(u128, String), Vec<u64>> = BTreeMap::new();
    for b in out.split('\n').map(str::trim) {
        let Some(m) = ISSUE_BRANCH.captures(b) else { continue };
        let number = m[1][1..].parse().unwrap_or(u128::MAX);
        by_handoff.entry((number, m[1].to_string())).or_default().push(m[2].parse().unwrap_or(u64::MAX));
    }
    let mut cleaned = Vec::new();
    let mut failed = Vec::new();
    for ((_, h), mut issues) in by_handoff {
        issues.sort_unstable();
        if !issues.iter().all(|n| proven.contains(n)) || is_running(&h) {
            continue;
        }
        let done = (|| {
            let dir = format!("{run}/handoffs/{h}");
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            fs::write(format!("{dir}/pruned.json"), json!({ "issues": issues, "at": sys::iso_from_ms(sys::now_ms()) }).to_string()).map_err(|e| e.to_string())?;
            cleanup_handoff(&h, run, memo, git)
        })();
        match done {
            Ok(()) => cleaned.push(h),
            Err(reason) => failed.push(json!({ "handoff": h, "reason": reason.split('\n').next().unwrap_or("") })),
        }
    }
    Ok(json!({ "cleaned": cleaned, "failed": failed }))
}

pub fn read_pruned(run: &str, handoff: &str) -> Result<Option<Vec<u64>>, String> {
    check_handoff_str(handoff)?;
    let issues: Vec<u64> = read_value(&format!("{run}/handoffs/{handoff}/pruned.json"))
        .and_then(|j| j.get("issues").and_then(Value::as_array).map(|a| a.iter().filter_map(safe_positive).collect()))
        .unwrap_or_default();
    Ok((!issues.is_empty()).then_some(issues))
}

/// 해당 하달의 worktrees/<h>/, integration/<h>, <h>/* 브랜치만 지우고 확인한다.
pub fn cleanup_handoff(handoff: &str, run: &str, memo: &str, git: Git) -> Result<(), String> {
    check_handoff_str(handoff)?;
    let integration = format!("integration/{handoff}");
    let prefix = format!("{handoff}/");
    let list_own = || -> Result<Vec<String>, String> {
        let out = git(memo, &["for-each-ref", "--format=%(refname:lstrip=2)", &format!("refs/heads/{handoff}/"), &format!("refs/heads/{integration}")])
            .map_err(|e| format!("정리 실패: 대상 프로젝트가 git 저장소가 아니거나 브랜치를 읽을 수 없습니다({memo}): {}", e.split('\n').next().unwrap_or("")))?;
        Ok(out.split('\n').map(str::trim).filter(|b| !b.is_empty() && (*b == integration || b.starts_with(&prefix))).map(str::to_string).collect())
    };
    let f = handoff_folders(handoff, run)?;
    let branches = list_own()?;
    remove_folders(git, memo, &f)?;
    let _ = git(memo, &["worktree", "prune"]);
    for branch in &branches {
        let _ = git(memo, &["branch", "-D", branch]);
    }
    let _ = git(memo, &["worktree", "prune"]);
    if fs::symlink_metadata(&f.root).is_ok() {
        return Err(format!("정리 실패: 폴더가 남아 있습니다({}).", f.root));
    }
    let remaining = list_own()?;
    if !remaining.is_empty() {
        return Err(format!("정리 실패: 브랜치가 남아 있습니다({}).", remaining.join(", ")));
    }
    Ok(())
}

#[cfg(test)]
mod session_file_tests {
    use super::*;
    /// 멈추기 명령이 session.json을 반쯤 쓰인 채로 읽어 하달을 멈추지 못한 적이 있다(문제 기록 85)
    #[test]
    fn a_reader_never_sees_a_half_written_session_file() {
        let dir = std::env::temp_dir().join(format!("terrarium-session-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = fwd(&dir.join("session.json").to_string_lossy());
        let body = json!({ "pids": (0..400).collect::<Vec<_>>() });
        write_session(&file, &body).unwrap();
        let done = std::sync::atomic::AtomicBool::new(false);
        let bad = std::thread::scope(|s| {
            let reader = s.spawn(|| {
                let mut bad = Vec::new();
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    match fs::read(&file) {
                        Ok(b) if serde_json::from_slice::<Value>(&b).is_ok() => {}
                        Ok(b) => bad.push(format!("{}바이트", b.len())),
                        Err(e) => bad.push(e.to_string()),
                    }
                }
                bad
            });
            for _ in 0..400 {
                write_session(&file, &body).unwrap();
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            reader.join().unwrap()
        });
        let _ = fs::remove_dir_all(&dir);
        assert!(bad.is_empty(), "{}번: {:?}", bad.len(), &bad[..bad.len().min(3)]);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::Temp;
    use crate::port::models::MODELS_FILE;

    #[test]
    fn the_operator_model_comes_from_the_environment_then_the_run_folder_then_the_default() {
        let run = Temp::new("session-model");
        let set: Env = [("HARNESS_OPERATOR_MODEL".to_string(), "haiku".to_string())].into();
        let of = |mode: &str, env: &Env| session_model(mode, &run.0, env).unwrap();
        let none = Env::new();
        assert_eq!((of("work", &none).as_deref(), of("work", &set).as_deref()), (Some("sonnet"), Some("haiku")));
        assert_eq!((of("research", &none), of("research", &set)), (None, None));
        run.write(MODELS_FILE, r#"{"operator":"claude-opus-5-6"}"#);
        assert_eq!((of("work", &none).as_deref(), of("work", &set).as_deref()), (Some("claude-opus-5-6"), Some("haiku")));
        assert_eq!(of("research", &none).as_deref(), Some("claude-opus-5-6"));
        assert_eq!(of("advise", &none), None, "어드바이저는 코디네이터를 따른다");
        let pi = |mode: &str, env: &Env| other_model(mode, &run.0, env).unwrap();
        assert_eq!(["work", "advise", "research"].map(|m| pi(m, &none)), [None, None, None], "Claude를 고르면 Pi를 쓰지 않는다");
        // 다른 회사: 작업과 어드바이저는 Pi로, 조사는 Claude 기본 모델로. 환경 변수의 Claude 모델이 먼저다
        run.write(MODELS_FILE, r#"{"operator":"opencode-go/deepseek-v4.1-flash"}"#);
        let id = Some("opencode-go/deepseek-v4.1-flash".to_string());
        assert_eq!(["work", "advise", "research"].map(|m| pi(m, &none)), [id.clone(), id, None]);
        assert_eq!((of("research", &none), pi("work", &set), of("work", &set).as_deref()), (None, None, Some("haiku")));
        // agy도 같다
        run.write(MODELS_FILE, r#"{"operator":"gemini-4-neon-high"}"#);
        let id = Some("gemini-4-neon-high".to_string());
        assert_eq!(["work", "advise", "research"].map(|m| pi(m, &none)), [id.clone(), id, None]);
        assert_eq!((of("research", &none), pi("work", &set)), (None, None));
        run.write(MODELS_FILE, "{");
        assert!(session_model("work", &run.0, &none).unwrap_err().contains(MODELS_FILE));
    }
}
