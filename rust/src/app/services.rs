//! 설정 화면 쪽: exec, install, rules, gemini, workerlimit, prefs, keys, statusline.
use super::status::{read_handoffs, Alive};
use crate::jsx::{get, js_str, js_trim, truthy, utf16_prefix};
use crate::port::agy::{allowed_env, usage_rows, verified_version};
use crate::port::exec::{env_get, new_command, set_env, Env};
use crate::port::github_flow::target_of;
use crate::port::model_exec::launcher;
use crate::port::{sys, worker_slots};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::io::Read;
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

// ---- exec.mjs ----
#[derive(Default, Clone)]
pub struct Out {
    pub status: Option<i64>,
    pub stdout: String,
    pub stderr: String,
    pub error: Option<String>,
    pub timed_out: bool,
}
impl Out {
    pub fn ok(&self) -> bool {
        self.status == Some(0)
    }
}
pub struct Call<'a> {
    pub bin: &'a str,
    pub args: &'a [String],
    /// 이 환경만 준다. None이면 앱의 환경을 모두 준다
    pub base: Option<&'a Env>,
    /// 그 환경에 더하는 변수
    pub env: &'a [(String, String)],
    pub cwd: Option<&'a str>,
    pub timeout: Duration,
}
pub type Exec<'a> = &'a dyn Fn(Call) -> Out;

fn drain(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = r.read_to_end(&mut out);
        out
    })
}
/// 바깥 실행 파일을 부른다(창 없이). 부르는 쪽이 따로 스레드에서 돌린다.
pub fn run(call: Call) -> Out {
    let failed = |e: String| Out { error: Some(e), ..Default::default() };
    let mut command = match new_command(call.bin) {
        Ok(c) => c,
        Err(code) => return failed(format!("spawn {} {code}", call.bin)),
    };
    command.args(call.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut env = call.base.cloned().unwrap_or_else(crate::port::cmd::process_env);
    for (k, v) in call.env {
        env.retain(|name, _| !name.eq_ignore_ascii_case(k));
        env.insert(k.clone(), v.clone());
    }
    set_env(&mut command, &env);
    if let Some(cwd) = call.cwd {
        command.current_dir(cwd);
    }
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => return failed(e.to_string()),
    };
    let out = child.stdout.take().map(drain);
    let err = child.stderr.take().map(drain);
    let until = Instant::now() + call.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    // 끝낸 프로세스의 자손이 파이프를 쥐고 있을 수 있어, 시간 초과 때는 읽기를 기다리지 않는다
    let text = |h: Option<std::thread::JoinHandle<Vec<u8>>>| h.filter(|_| status.is_some()).and_then(|h| h.join().ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let (stdout, stderr) = (text(out), text(err));
    match status {
        Some(s) => Out { status: s.code().map(i64::from), stdout, stderr, error: None, timed_out: false },
        None => Out { status: None, stdout, stderr, error: Some(format!("시간 초과({}초)", (call.timeout.as_secs_f64()).round())), timed_out: true },
    }
}
fn call(exec: Exec, bin: &str, args: &[&str], env: &[(String, String)], cwd: Option<&str>, secs: u64) -> Out {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    exec(Call { bin, args: &args, base: None, env, cwd, timeout: Duration::from_secs(secs) })
}

// ---- install.mjs ----
static REPO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]{1,100}/[A-Za-z0-9_.-]{1,100}$").expect("regex"));
static RUN_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$").expect("regex"));
static NOT_FOUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)Could not resolve to a Repository").expect("regex"));
static ORIGIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([A-Za-z0-9_.-]{1,100})/([A-Za-z0-9_.-]{1,100}?)(?:\.git)?/?$").expect("regex"));

pub fn is_repo_name(v: &str) -> bool {
    REPO.is_match(v)
}
/// 입력이 잘못됐으면 이유
pub fn check_install_input(input: &Value) -> Option<&'static str> {
    let text = |k: &str| get(input, k).filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default();
    let repo = text("repo"); // 비우면 setup.mjs가 이름을 정하고 비공개로 만든다(결정 8-46)
    if !repo.is_empty() && !REPO.is_match(&repo) {
        return Some("지정 저장소는 <소유자>/<이름> 모양이어야 합니다.");
    }
    if !RUN_NAME.is_match(&text("runName")) {
        return Some("실행 폴더 이름은 영문·숫자로 시작하는 64자 이하의 영문·숫자·점·밑줄·붙임표여야 합니다.");
    }
    match get(input, "project") {
        None | Some(Value::Null) | Some(Value::String(_)) => None,
        _ => Some("대상 프로젝트 경로가 올바르지 않습니다."),
    }
}
fn repo_visibility(repo: &str, exec: Exec) -> Value {
    let r = call(exec, "gh", &["repo", "view", repo, "--json", "visibility", "-q", ".visibility"], &[], None, 60);
    if !r.ok() {
        let why = js_trim(if r.stderr.is_empty() { r.error.as_deref().unwrap_or("") } else { &r.stderr }).to_string();
        if NOT_FOUND.is_match(&why) {
            return json!({ "ok": false, "missing": true, "error": format!("지정 저장소 {repo}가 없습니다.") });
        }
        return json!({ "ok": false, "error": format!("저장소를 읽지 못했습니다: {}", utf16_prefix(&why, 200)) });
    }
    json!({ "ok": true, "visibility": js_trim(&r.stdout) })
}
pub fn github_repo_from_url(url: &str) -> Option<String> {
    ORIGIN.captures(js_trim(url)).map(|m| format!("{}/{}", &m[1], &m[2]))
}
pub fn origin_repo(project: Option<&str>, exec: Exec) -> Option<String> {
    let project = project.filter(|p| !p.is_empty())?;
    let r = call(exec, "git", &["-C", project, "remote", "get-url", "origin"], &[], None, 60);
    r.ok().then(|| github_repo_from_url(&r.stdout)).flatten()
}
/// 사전 점검이 볼 저장소와 그것을 찾은 곳: { from: run|project|none, name, repo, target, ignored }.
/// 방금 고른 프로젝트 폴더(아직 설치 안 함), 실행 폴더의 harness.json, 입력란 차례로 본다.
/// ignored: 실행 폴더에 적힌 것과 달라서 쓰지 않은 입력란의 이름
pub fn seen_repos(run: Option<&str>, project: Option<&str>, typed: Option<&str>, exec: Exec) -> Value {
    if let Some(project) = project.filter(|p| !p.is_empty()) {
        return json!({ "from": "project", "name": project, "repo": null, "target": origin_repo(Some(project), exec), "ignored": null });
    }
    let Some(run) = run else { return json!({ "from": "none", "name": null, "repo": typed, "target": null, "ignored": null }) };
    let config = std::fs::read(format!("{run}/harness.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
    let own = config["designatedRepo"].as_str().filter(|r| is_repo_name(r));
    let target = target_of(&config).map(|(repo, _)| repo);
    json!({ "from": "run", "name": run.rsplit('/').next(), "repo": own.or(typed), "target": target, "ignored": typed.filter(|t| own.is_some_and(|o| !o.eq_ignore_ascii_case(t))) })
}
pub fn seen_args(seen: &Value) -> Vec<String> {
    [("--repo", "repo"), ("--target-repo", "target")].iter().filter_map(|(flag, key)| Some([flag.to_string(), seen[*key].as_str()?.to_string()])).flatten().collect()
}
/// 대상 저장소를 찾지 못한 줄: 터미널 명령 안내를 앱에서 할 수 있는 말로 바꾼다.
pub fn explain_target(report: &mut Value, seen: &Value) {
    if seen["target"].is_string() {
        return;
    }
    let why = match seen["from"].as_str() {
        Some("run") => "이 실행 폴더에 연결된 GitHub 저장소가 없음",
        Some("project") => "이 폴더에 GitHub 원격(origin)이 없음",
        _ => "실행 폴더를 고르면 자동으로 찾습니다",
    };
    for c in report["checks"].as_array_mut().into_iter().flatten().filter(|c| c["id"] == "target-remote") {
        c["detail"] = json!(why);
        c["fix"] = json!("그대로 써도 됩니다. 결과를 이 컴퓨터 안에서 합치고, PR과 CI만 없습니다. PR과 CI를 쓰려면 프로젝트를 GitHub에 올린 뒤 그 폴더로 새 프로젝트를 만드세요.");
    }
}
pub struct Install<'a> {
    pub harness_dir: &'a str,
    pub runs_dir: &'a str,
    /// { repo, runName, project } (화면의 입력)
    pub input: &'a Value,
    pub create_repo: bool,
    pub target_repo: Option<&'a str>,
    pub add_workflows: bool,
}
pub fn install(i: &Install, exec: Exec) -> Value {
    install_with(i, exec, &|_| Ok(None))
}
/// prepare: 대상 프로젝트를 복제할 수 있게 갖추고 한 일을 알리는 글을 준다(prepare.rs). 입력과 지정 저장소를 확인한 뒤에 부른다.
pub fn install_with(i: &Install, exec: Exec, prepare: &dyn Fn(&str) -> Result<Option<String>, String>) -> Value {
    let fail = |error: String| json!({ "ok": false, "error": error });
    if let Some(bad) = check_install_input(i.input) {
        return fail(bad.into());
    }
    let repo = get(i.input, "repo").and_then(Value::as_str).unwrap_or("").to_string();
    let v = if repo.is_empty() { json!({ "ok": true, "visibility": "PRIVATE" }) } else { repo_visibility(&repo, exec) };
    let missing = truthy(get(&v, "missing"));
    if !truthy(get(&v, "ok")) && !(missing && i.create_repo) {
        return v;
    }
    let visibility = js_str(get(&v, "visibility"));
    if truthy(get(&v, "ok")) && visibility != "PRIVATE" {
        return fail(format!("지정 저장소 {repo}가 비공개가 아닙니다({visibility}). 하네스는 비공개 저장소에만 씁니다. 저장소를 비공개로 바꾸거나 다른 저장소를 고르세요."));
    }
    let run_dir = format!("{}/{}", i.runs_dir.replace('\\', "/"), js_str(get(i.input, "runName")));
    if i.target_repo.is_some_and(|t| !REPO.is_match(t)) {
        return fail("대상 저장소는 <소유자>/<이름> 모양이어야 합니다.".into());
    }
    let project = get(i.input, "project").and_then(Value::as_str).filter(|p| !p.is_empty());
    let prepared = match project.map(prepare).transpose() {
        Ok(said) => said.flatten(),
        Err(e) => return fail(e),
    };
    let setup = format!("{}/setup.mjs", i.harness_dir);
    let mut args: Vec<&str> = vec![&setup, "--run", &run_dir];
    if !repo.is_empty() {
        args.extend(["--repo", &repo]);
    }
    if let Some(project) = project {
        args.extend(["--project", project]);
    }
    if missing {
        args.push("--create-repo");
    }
    if let Some(t) = i.target_repo {
        args.extend(["--target-repo", t, if i.add_workflows { "--add-workflows" } else { "--no-workflows" }]);
    }
    let r = call(exec, "node", &args, &[], None, 300);
    let output = js_trim(&format!("{}{}", r.stdout, r.stderr)).to_string();
    if !r.ok() {
        let why = if r.timed_out { r.error.clone().unwrap_or_default() } else { format!("종료 코드 {}", r.status.map(|s| s.to_string()).unwrap_or_else(|| "null".into())) };
        return json!({ "ok": false, "error": format!("setup.mjs가 실패했습니다({why})."), "output": output });
    }
    let mut done = json!({ "ok": true, "run": run_dir, "output": output });
    if let Some(said) = prepared {
        done["prepared"] = json!(said);
    }
    done
}

// ---- rules.mjs ----
static BACKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^백업: (.+)$").expect("regex"));
fn setup_refresh(harness: &str, run_dir: &str, flags: &[&str], exec: Exec) -> Out {
    let setup = format!("{harness}/setup.mjs");
    let mut args: Vec<&str> = vec![&setup, "--run", run_dir, "--refresh"];
    args.extend_from_slice(flags);
    call(exec, "node", &args, &[], None, 60)
}
/// { state: current|outdated|other|unknown, run, files }
pub fn check_rules(run_dir: &str, harness: &str, exec: Exec) -> Value {
    let none = |state: &str| json!({ "state": state, "run": run_dir, "files": [] });
    let theirs = std::fs::read(format!("{run_dir}/harness.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(|v| !v.is_null());
    let Some(theirs) = theirs else { return none("unknown") };
    if js_str(get(&theirs, "harnessDir")).replace('\\', "/") != harness.replace('\\', "/") {
        return none("other");
    }
    let r = setup_refresh(harness, run_dir, &["--check"], exec);
    if !r.ok() {
        return none("unknown");
    }
    let last = js_trim(&r.stdout).split('\n').next_back().unwrap_or("").trim_end_matches('\r');
    match serde_json::from_str::<Value>(last).ok().and_then(|v| v.get("changed").and_then(Value::as_array).cloned()) {
        Some(files) => json!({ "state": if files.is_empty() { "current" } else { "outdated" }, "run": run_dir, "files": files }),
        None => none("unknown"),
    }
}
pub fn apply_rules(run_dir: &str, harness: &str, exec: Exec) -> Value {
    let now = check_rules(run_dir, harness, exec);
    match now["state"].as_str() {
        Some("current") => return json!({ "ok": true, "files": [], "backup": null }),
        Some("outdated") => {}
        _ => return json!({ "ok": false, "error": "이 실행 폴더의 규칙은 앱에서 갱신하지 않습니다." }),
    }
    let r = setup_refresh(harness, run_dir, &["--backup", "--no-workflows"], exec);
    if !r.ok() {
        let why = [&r.stderr, r.error.as_ref().unwrap_or(&String::new()), &r.stdout].into_iter().find(|s| !s.is_empty()).map(|s| js_trim(s).to_string()).unwrap_or_default();
        let units: Vec<u16> = why.encode_utf16().collect();
        let tail = String::from_utf16_lossy(&units[units.len().saturating_sub(300)..]);
        return json!({ "ok": false, "error": format!("규칙을 갱신하지 못했습니다: {tail}") });
    }
    let backup = BACKUP.captures(&r.stdout).map(|m| js_trim(&m[1]).to_string());
    json!({ "ok": true, "files": now["files"], "backup": backup })
}

// ---- gemini.mjs ----
const VERIFY_TIMEOUT_S: u64 = 12 * 60;
static SEMVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:\b)[0-9]+\.[0-9]+\.[0-9]+(?-u:\b)").expect("regex"));
fn local_file(run_dir: &str) -> String {
    format!("{run_dir}/operator.local.json")
}
fn read_local(run_dir: &str) -> Result<Map<String, Value>, String> {
    let file = local_file(run_dir);
    if !std::path::Path::new(&file).exists() {
        return Ok(Map::new());
    }
    let unreadable = |e: String| format!("{file}을 읽을 수 없습니다({e}). 고치거나 지운 뒤 다시 하세요.");
    let text = std::fs::read(&file).map_err(|e| unreadable(e.to_string()))?;
    let data: Value = serde_json::from_str(&String::from_utf8_lossy(&text)).map_err(|e| unreadable(e.to_string()))?;
    data.as_object().cloned().ok_or_else(|| format!("{file}의 모양이 올바르지 않습니다. 고치거나 지운 뒤 다시 하세요."))
}
pub fn read_gemini_cli(run_dir: &str) -> Result<&'static str, String> {
    let data = Value::Object(read_local(run_dir)?);
    Ok(if data.pointer("/runners/gemini/cli").and_then(Value::as_str) == Some("agy") { "agy" } else { "pi" })
}
/// ...펼치기: 객체가 아니면 비어 있는 것
fn spread(v: Option<&Value>) -> Map<String, Value> {
    v.and_then(Value::as_object).cloned().unwrap_or_default()
}
pub fn write_gemini_cli(run_dir: &str, cli: &str) -> Result<(), String> {
    if cli != "agy" && cli != "pi" {
        return Err("Gemini 워커는 agy 또는 pi여야 합니다.".into());
    }
    let mut data = read_local(run_dir)?;
    let mut runners = spread(data.get("runners"));
    let mut gemini = spread(runners.get("gemini"));
    gemini.insert("cli".into(), json!(cli));
    runners.insert("gemini".into(), Value::Object(gemini));
    data.insert("runners".into(), Value::Object(runners));
    let tmp = format!("{}.tmp", local_file(run_dir));
    std::fs::write(&tmp, format!("{}\n", serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, local_file(run_dir)).map_err(|e| e.to_string())
}
/// 앱이 agy를 부르는 하나뿐인 길. 워커와 같은 허용 목록의 환경만 준다(키·토큰이 agy에 보이지 않게). 없으면 None.
pub fn run_agy(env: &Env, args: &[&str], extra: &[(String, String)], exec: Exec) -> Option<Out> {
    let l = launcher("agy", env)?;
    let mut full: Vec<String> = l.args.clone();
    full.extend(args.iter().map(|a| a.to_string()));
    let cwd = crate::port::launch::tmp_dir(env);
    Some(exec(Call { bin: &l.bin, args: &full, base: Some(&allowed_env(env)), env: extra, cwd: Some(&cwd), timeout: Duration::from_secs(30) }))
}
/// 이 실행 폴더에서 하달이 도는가
pub fn run_busy(run_dir: &str, alive: Alive) -> bool {
    read_handoffs(run_dir, alive, None).iter().any(|h| truthy(get(h, "running")))
}
/// state: off(Pi) | unverified | verified | changed
pub fn gemini_state(run_dir: &str, env: &Env, alive: Alive, exec: Exec) -> Value {
    let cli = match read_gemini_cli(run_dir) {
        Ok(c) => c,
        Err(e) => return json!({ "error": e }),
    };
    let version = run_agy(env, &["--version"], &[], exec).filter(Out::ok).and_then(|out| SEMVER.find(&out.stdout).map(|m| m.as_str().to_string()));
    let verified = verified_version(run_dir);
    let state = if cli != "agy" {
        "off"
    } else if !verified.as_ref().is_some_and(|v| truthy(Some(v))) {
        "unverified"
    } else if verified.as_ref().and_then(Value::as_str) == version.as_deref() {
        "verified"
    } else {
        "changed"
    };
    json!({ "cli": cli, "installed": version.is_some(), "version": version, "verified": verified, "state": state, "busy": run_busy(run_dir, alive) })
}
/// Gemini 남은 한도. 못 읽으면 null.
pub fn agy_quota(env: &Env, exec: Exec) -> Value {
    let home = format!("{}\\agy-usage-{}-{}", crate::port::launch::tmp_dir(env), std::process::id(), sys::now_ms());
    if std::fs::create_dir(&home).is_err() {
        return Value::Null;
    }
    let extra = [("USERPROFILE".to_string(), home.clone()), ("HOME".to_string(), home.clone())];
    let rows = usage_rows(&run_agy(env, &["usage"], &extra, exec).filter(Out::ok).map(|out| out.stdout).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&home);
    if rows.is_empty() { Value::Null } else { Value::Array(rows) }
}
/// [agy 확인하기]. 부르는 쪽이 한 번에 하나만 돌린다.
pub fn verify_agy(run_dir: &str, harness: &str, alive: Alive, exec: Exec) -> Value {
    if run_busy(run_dir, alive) {
        return json!({ "ok": false, "output": "이 실행 폴더에서 하달이 도는 중이라 확인하지 않았습니다. 끝난 뒤 다시 누르세요." });
    }
    let script = format!("{harness}/agy-verify.mjs");
    let r = call(exec, "node", &[&script, "--run", run_dir], &[], None, VERIFY_TIMEOUT_S);
    let parts: Vec<&str> = [r.stdout.as_str(), r.stderr.as_str(), r.error.as_deref().unwrap_or("")].into_iter().filter(|s| !s.is_empty()).collect();
    let joined = parts.join("\n");
    let units: Vec<u16> = js_trim(&joined).encode_utf16().collect();
    json!({ "ok": r.ok(), "output": String::from_utf16_lossy(&units[units.len().saturating_sub(2000)..]) })
}

// ---- workerlimit.mjs ----
pub struct Machine {
    pub cores: usize,
    pub total_mem: f64,
    pub free_mem: f64,
}
pub fn worker_limit_state(run_dir: &str, m: &Machine) -> Value {
    let setting = worker_slots::read_setting(run_dir);
    let stats = worker_slots::learned(run_dir);
    let (count, mem_bytes, cpu_pct) = (stats.count, stats.mem_bytes, stats.cpu_pct);
    let auto = worker_slots::auto_limit(m.cores, m.total_mem, m.free_mem, 0.0, stats);
    let round = |f: f64| (f + 0.5).floor();
    let gb = round(mem_bytes / 1_073_741_824.0 * 10.0) / 10.0;
    let number = |f: f64| if f.fract() == 0.0 { json!(f as i64) } else { json!(f) };
    let setting_value = setting.map(|n| json!(n)).unwrap_or_else(|| json!("auto"));
    json!({
        "setting": setting_value, "max": worker_slots::HARD_MAX, "auto": auto,
        "effective": setting.unwrap_or(auto),
        "learned": { "count": count, "memGb": number(gb), "cpuPct": number(round(cpu_pct)) },
        "needed": worker_slots::MIN_SAMPLES,
    })
}
pub fn set_worker_limit(run_dir: &str, value: &Value) -> Result<(), String> {
    if value.as_str() == Some("auto") {
        return worker_slots::write_setting(run_dir, None);
    }
    // Number(value)
    let n = match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => js_trim(s).parse::<f64>().ok(),
        _ => None,
    };
    let n = n.filter(|n| n.fract() == 0.0).map(|n| n as i64).unwrap_or(i64::MIN);
    worker_slots::write_setting(run_dir, Some(n))
}
pub fn worker_limit_text(st: &Value) -> String {
    let n = |p: &str| js_str(st.pointer(p));
    let count = st.pointer("/learned/count").and_then(Value::as_u64).unwrap_or(0);
    let learn = if count >= st["needed"].as_u64().unwrap_or(0) {
        format!("워커 1개당 약 {}GB·CPU {}%로 학습({count}회)", n("/learned/memGb"), n("/learned/cpuPct"))
    } else {
        format!("아직 학습 중({count}/{}회): 처음에는 보수적으로 잡습니다", n("/needed"))
    };
    if st["setting"].as_str() == Some("auto") {
        format!("자동: 지금은 {}개까지. {learn}", n("/auto"))
    } else {
        format!("직접 정함: {}개. (자동이었다면 {}개. {learn})", n("/setting"), n("/auto"))
    }
}

// ---- computers.mjs ----
const MAX_COMPUTERS: usize = 32;
static HOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[A-Za-z0-9][A-Za-z0-9._-]{0,252}|[0-9A-Fa-f]{0,4}(?::[0-9A-Fa-f.]{0,15}){2,8})$").expect("regex"));
static USER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[A-Za-z0-9_][A-Za-z0-9._\\-]{0,63})?$").expect("regex"));
static PORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{1,5}$").expect("regex"));
/// 오퍼레이터 컴퓨터 목록을 저장 전에 검사한다. 암호나 키는 받지 않는다.
/// 주소와 사용자 이름은 나중에 명령줄에 들어갈 수 있어, '-'로 시작하는 것과 빈칸·기호는 받지 않는다.
pub fn check_computers(list: Option<&Value>) -> Result<Vec<Value>, String> {
    let list = list.and_then(Value::as_array).ok_or("컴퓨터 목록 모양이 올바르지 않습니다.")?;
    if list.len() > MAX_COMPUTERS {
        return Err(format!("컴퓨터는 {MAX_COMPUTERS}대까지 등록할 수 있습니다."));
    }
    let mut names = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (i, c) in list.iter().enumerate() {
        let fail = |why: &str| format!("{}번째 컴퓨터: {why}", i + 1);
        if !c.is_object() {
            return Err(fail("모양이 올바르지 않습니다."));
        }
        let text = |k: &str| get(c, k).and_then(Value::as_str).map(|s| js_trim(s).to_string()).unwrap_or_default();
        let (name, host, user) = (text("name"), text("host"), text("user"));
        if name.is_empty() || name.encode_utf16().count() > 40 || name.chars().any(|c| c.is_ascii_control()) {
            return Err(fail("이름은 1~40자여야 합니다."));
        }
        if !names.insert(name.to_lowercase()) {
            return Err(fail("같은 이름이 있습니다."));
        }
        if !HOST.is_match(&host) {
            return Err(fail("주소는 호스트 이름이나 IP여야 합니다."));
        }
        if !USER.is_match(&user) {
            return Err(fail("사용자 이름 모양이 올바르지 않습니다."));
        }
        let given = match get(c, "port") {
            Some(Value::Number(n)) => n.to_string(),
            _ => text("port"),
        };
        let port = match given.as_str() {
            "" => Value::Null,
            p => match p.parse::<u32>().ok().filter(|n| PORT.is_match(p) && (1..=65535).contains(n)) {
                Some(n) => json!(n),
                None => return Err(fail("포트는 1~65535 사이 숫자여야 합니다.")),
            },
        };
        out.push(json!({ "name": name, "host": host, "user": user, "port": port }));
    }
    Ok(out)
}

// ---- prefs.mjs ----
pub fn read_prefs(file: &str) -> Value {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or_else(|| json!({}))
}
/// { ...지금 값, ...patch }를 임시 파일에 쓴 뒤 이름을 바꾼다.
pub fn write_prefs(file: &str, patch: &Value) -> Result<(), String> {
    if let Some(dir) = std::path::Path::new(file).parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut merged = spread(Some(&read_prefs(file)));
    merged.extend(spread(Some(patch)));
    let tmp = format!("{file}.tmp");
    std::fs::write(&tmp, Value::Object(merged).to_string()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file).map_err(|e| e.to_string())
}
pub fn preflight_record(ok: bool, app_version: &str) -> Value {
    json!({ "preflightOk": ok, "preflightAt": sys::iso_from_ms(sys::now_ms()), "preflightApp": app_version })
}

// ---- keys.mjs ----
pub const KEY_NAMES: [&str; 3] = ["TYPESAFE_API_KEY", "GEMINI_API_KEY", "OPENCODE_API_KEY"];
pub fn key_labels() -> Value {
    json!({ "TYPESAFE_API_KEY": "Jev(TypeSafe) — 리뷰어·라우팅", "GEMINI_API_KEY": "Gemini API 키 — Antigravity 워커", "OPENCODE_API_KEY": "OpenCode API 키 — opencode 워커" })
}
/// Electron safeStorage와 같은 모양
pub trait Safe {
    fn available(&self) -> bool;
    fn encrypt(&self, text: &str) -> Result<Vec<u8>, String>;
    fn decrypt(&self, bytes: &[u8]) -> Result<String, String>;
}
pub struct KeyStore<'a> {
    pub file: &'a str,
    pub safe: &'a dyn Safe,
}
impl KeyStore<'_> {
    /// 파일이 없으면 {}, 깨졌으면 None
    fn parse(&self) -> Option<Map<String, Value>> {
        if !std::path::Path::new(self.file).exists() {
            return Some(Map::new());
        }
        serde_json::from_slice::<Value>(&std::fs::read(self.file).ok()?).ok()?.as_object().cloned()
    }
    fn read(&self) -> Map<String, Value> {
        self.parse().unwrap_or_default()
    }
    pub fn status(&self) -> Value {
        let d = self.read();
        Value::Object(KEY_NAMES.iter().map(|k| (k.to_string(), json!(d.get(*k).and_then(Value::as_str).is_some_and(|v| !v.is_empty())))).collect())
    }
    pub fn set(&self, name: &str, value: Option<&Value>) -> Result<(), String> {
        use base64::Engine;
        if !KEY_NAMES.contains(&name) {
            return Err(format!("보관할 수 없는 키 이름입니다: {name}"));
        }
        let text = value.filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default();
        let v = js_trim(&text);
        if v.contains(['\r', '\n']) || v.encode_utf16().count() > 512 {
            return Err("키 값 모양이 올바르지 않습니다.".into());
        }
        if !self.safe.available() {
            return Err("이 컴퓨터에서 암호화 저장소를 쓸 수 없어 키를 보관하지 않습니다.".into());
        }
        if self.parse().is_none() {
            std::fs::rename(self.file, format!("{}.broken", self.file)).map_err(|e| e.to_string())?;
        }
        let mut d = self.read();
        if v.is_empty() {
            d.remove(name);
        } else {
            d.insert(name.into(), json!(base64::engine::general_purpose::STANDARD.encode(self.safe.encrypt(v)?)));
        }
        if let Some(dir) = std::path::Path::new(self.file).parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = format!("{}.tmp", self.file);
        std::fs::write(&tmp, Value::Object(d).to_string()).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.file).map_err(|e| e.to_string())
    }
    /// 코디네이터에 넘길 환경 변수. 복호화하지 못한 키는 뺀다.
    pub fn env(&self) -> Vec<(String, String)> {
        use base64::Engine;
        let d = self.read();
        KEY_NAMES
            .iter()
            .filter_map(|k| {
                let stored = d.get(*k).and_then(Value::as_str).filter(|v| !v.is_empty())?;
                let bytes = base64::engine::general_purpose::STANDARD.decode(stored).ok()?;
                Some((k.to_string(), self.safe.decrypt(&bytes).ok()?))
            })
            .collect()
    }
}

// ---- statusline.mjs ----
/// Claude Code가 stdin으로 주는 JSON에서 (파일에 쓸 값, 터미널에 찍을 줄)
pub fn statusline(raw: &str) -> (Value, String) {
    let j: Value = serde_json::from_str(raw).unwrap_or_else(|_| json!({}));
    let round = |f: f64| {
        let r = (f + 0.5).floor();
        if r.abs() < 9e15 { json!(r as i64) } else { json!(r) }
    };
    let pick = |w: Option<&Value>| match w.and_then(|w| get(w, "used_percentage")).and_then(Value::as_f64) {
        Some(p) => json!({ "pct": round(p), "resetsAt": w.and_then(|w| get(w, "resets_at")).filter(|r| r.is_number()) }),
        None => Value::Null,
    };
    let text = |p: &str| j.pointer(p).filter(|v| v.is_string()).cloned().unwrap_or(Value::Null);
    let limits = get(&j, "rate_limits");
    let snap = json!({
        "at": sys::iso_from_ms(sys::now_ms()),
        "model": text("/model/display_name"),
        "version": text("/version"),
        "fiveHour": pick(limits.and_then(|l| get(l, "five_hour"))),
        "sevenDay": pick(limits.and_then(|l| get(l, "seven_day"))),
        "context": j.pointer("/context_window/used_percentage").and_then(Value::as_f64).map(round),
    });
    let mut parts = vec![snap["model"].as_str().unwrap_or("Claude").to_string()];
    for (key, label) in [("fiveHour", "5h"), ("sevenDay", "7d")] {
        if !snap[key].is_null() {
            parts.push(format!("{label} {}%", js_str(snap[key].get("pct"))));
        }
    }
    if !snap["context"].is_null() {
        parts.push(format!("ctx {}%", js_str(Some(&snap["context"]))));
    }
    (snap, format!("{} · Terrarium 코디네이터", parts.join(" · ")))
}

/// process.env 조회(윈도우는 대소문자를 가리지 않는다)
pub fn env_of<'a>(env: &'a Env, name: &str) -> Option<&'a String> {
    env_get(env, name)
}

#[cfg(test)]
#[path = "services_tests.rs"]
mod app_tests;
