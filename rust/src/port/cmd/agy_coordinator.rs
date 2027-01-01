//! agy-coordinator: 실행 폴더에서 코디네이터를 Antigravity CLI(agy)로 띄운다(ADR 0025).
//!   terrarium-harness agy-coordinator [--status <파일>] [--fresh] [agy에 그대로 넘길 인자…]
//! agy의 훅은 고장 나면 통과시킨다(T9). 그래서 훅이 없어도 닫혀 있게 띄운다:
//!  - 도구는 에이전트 정의에 적은 것만 있다. 권한 규칙이 없어 닫을 수 없는 도구(웹 검색, 하위 에이전트)는 세션에 없다.
//!  - 권한은 하나도 열지 않고 훅의 승인으로만 연다. 작업 폴더를 빈 폴더로 두어 실행 폴더도 권한의 "바깥"이 된다.
//!  - 그것이 지금 버전에서 정말 닫히는지 처음과 버전이 바뀔 때 확인하고, 아니면 띄우지 않는다.
use super::agy_tools::{hide, tools, BROKEN, GUARD, MCP, STATUS};
use super::setup::remove_tree;
use crate::jsx::js_str;
use crate::port::agy::{is_signed_out, version_in, signed_in, SignedIn, LOGIN_STATUS};
use crate::port::exec::{exec_file, set_env, Env, ExecError, Opts};
use crate::port::launch::{fwd, tmp_dir};
use crate::port::model_exec::launcher;
use crate::port::{models, sys};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::process::Command;
use std::time::Duration;

pub const COMMAND: &str = "agy-coordinator";
/// 실행 폴더 안에 이 코디네이터가 쓰는 폴더
pub const FOLDER: &str = "agy-coordinator";
pub const VERIFIED_FILE: &str = "agy-coordinator-verified.json";
/// 확인하는 항목이 바뀌면 올린다
pub const CHECK: u64 = 1;
const NATIVE: [&str; 5] = ["read_file", "write_file", "edit_file", "run_command", "manage_task"];
/// 함께 부른 어드바이저마다 폴더를 나눈다
static TURN: AtomicUsize = AtomicUsize::new(0);
const ADVISOR_TIME: Duration = Duration::from_secs(30 * 60);
const NOTE: &str = "이 세션의 도구는 지침과 이름이 다르다. 이렇게 읽는다: Bash → run_command, Read → read_file, Grep → mcp_terrarium_grep, Glob → mcp_terrarium_find(이름으로 찾기)·mcp_terrarium_ls(폴더 안 보기), Write → write_file, Edit → edit_file. run_command에는 지침에 적힌 명령 한 줄을 그대로 적는다. 하네스가 명령을 셸 없이 도는 모양으로 바꿔 돌리므로 PowerShell 문법은 쓰지 않는다. Bash의 run_in_background: true는 run_command의 WaitMsBeforeAsync를 1000으로 두는 것이다: 부른 뒤 무엇을 시작했는지 한 줄로 말하고 차례를 끝내면, 명령이 끝났을 때 알림이 온다. 경로는 늘 절대 경로로 적는다. 읽기와 찾기는 실행 폴더, 대상 프로젝트, 하네스 폴더 안만 된다. 도구가 거부되면 사유를 읽고 그대로 따른다. 우회하지 않는다. 사용자에게는 사용자가 쓴 언어로 답한다.";
const COORDINATOR_NOTE: &str = "Agent 도구의 subagent_type: advisor → mcp_terrarium_advisor(description, prompt). Skill 도구는 없다: 아래 목록의 SKILL.md를 read_file로 읽고 그대로 따른다. CronCreate가 없어 이슈 loop는 걸 수 없다: 사용자가 원하면 Claude 코디네이터에서만 된다고 알린다. 압축을 알리는 메시지가 없다: 앞의 대화가 요약으로 바뀐 것이 보이면 스스로 \"압축 후 검증\"을 한다.";

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Coordinator,
    Advisor,
}
impl Role {
    fn name(self) -> &'static str {
        if self == Role::Advisor { "advisor" } else { "coordinator" }
    }
}

/// agy로 코디네이터를 띄울 수 없는 까닭. 확인과 로그인은 띄울 때 본다.
pub fn refusal(id: &str) -> Option<String> {
    (!models::via_agy("coordinator", id)).then(|| format!("코디네이터로 쓸 수 없는 모델입니다: {id}"))
}

fn read(file: &str) -> Result<String, String> {
    std::fs::read_to_string(file).map(|t| t.trim_start_matches('\u{feff}').replace("\r\n", "\n")).map_err(|e| format!("{file}을 읽지 못했습니다: {e}"))
}
/// 맨 앞의 `---` 묶음과 나머지
fn front(text: &str) -> (&str, &str) {
    text.strip_prefix("---\n").and_then(|t| t.split_once("\n---\n")).unwrap_or(("", text))
}
/// 이 역할의 스킬 목록: 이름, 언제 부르는지, 파일
fn skills(run: &str, role: &str) -> String {
    let dir = format!("{run}/.claude/skills");
    let mut names: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(&format!("{role}-"))).collect();
    names.sort();
    let line = |n: &String| {
        let file = format!("{dir}/{n}/SKILL.md");
        let text = read(&file).ok()?;
        let what = front(&text).0.lines().find_map(|l| l.strip_prefix("description:")).unwrap_or("").trim().to_string();
        Some(format!("- {n}: {what} 파일: {file}"))
    };
    let lines: Vec<String> = names.iter().filter_map(line).collect();
    if lines.is_empty() { String::new() } else { format!("\n\n# 스킬 목록\n\n{}", lines.join("\n")) }
}
fn instructions(run: &str, role: Role) -> Result<String, String> {
    let (file, note) = match role {
        Role::Coordinator => (format!("{run}/CLAUDE.md"), format!("{NOTE} {COORDINATOR_NOTE}")),
        Role::Advisor => (format!("{run}/.claude/agents/advisor.md"), format!("{NOTE} 마지막 답에는 지침이 돌려주라고 한 줄만 쓴다.")),
    };
    let text = read(&file)?;
    Ok(format!("# 이 세션의 도구\n\n{note}\n\n{}{}", front(&text).1.trim(), skills(run, role.name())))
}

struct Place<'a> {
    run: &'a str,
    harness: &'a str,
    exe: &'a str,
    model: &'a str,
    /// 가짜 홈과 작업 폴더가 들어갈 곳
    base: String,
    role: Role,
}
impl Place<'_> {
    fn home(&self) -> String {
        format!("{}/home", self.base)
    }
    /// agy의 작업 폴더. 늘 비어 있다: 작업 폴더 안은 권한 없이도 읽힌다(T9 4차)
    fn desk(&self) -> String {
        format!("{}/desk", self.base)
    }
    /// 홈을 만들고 agy에 줄 인자를 돌려준다. hook이 없으면 진짜 가드를 단다.
    fn build(&self, body: &str, hook: Option<String>, status: Option<String>) -> Result<Vec<String>, String> {
        let io = |e: std::io::Error| e.to_string();
        let (home, desk) = (self.home(), self.desk());
        let config = format!("{home}/.gemini/config");
        std::fs::create_dir_all(format!("{config}/agents")).map_err(io)?;
        std::fs::create_dir_all(&desk).map_err(io)?;
        let write = |file: String, v: Value| std::fs::write(file, format!("{:#}\n", v)).map_err(io);
        let agent = format!("terrarium-{}", self.role.name());
        let tail = if self.role == Role::Advisor { " --agent advisor" } else { "" };
        let hook = hook.unwrap_or_else(|| format!("\"{}\" {GUARD} --config \"{}/harness.json\" --model \"{}\"{tail}", self.exe, self.run, self.model));
        write(format!("{config}/hooks.json"), json!({ "terrarium": { "PreToolUse": [{ "matcher": "*", "hooks": [{ "type": "command", "command": hook, "timeout": 60 }] }] } }))?;
        let mut mcp = vec![MCP.to_string(), "--run".into(), self.run.into(), "--model".into(), self.model.into()];
        if self.role == Role::Advisor {
            mcp.extend(["--agent".into(), "advisor".into()]);
        }
        // eager: 처음부터 보이게 한다. 아니면 call_mcp_tool을 거치는데 그 도구는 목록에 적을 수 없다
        let eager: serde_json::Map<String, Value> = tools(self.role == Role::Advisor).into_iter().map(|t| (t.to_string(), json!({ "eager": true }))).collect();
        write(format!("{config}/mcp_config.json"), json!({ "mcpServers": { "terrarium": { "command": self.exe, "args": mcp, "timeoutSeconds": -1, "tools": eager } } }))?;
        let list: Vec<String> = NATIVE.iter().map(|t| format!("  - {t}")).collect();
        std::fs::write(format!("{config}/agents/{agent}.md"), format!("---\nname: {agent}\ndescription: Terrarium {}\ntools:\n{}\nexcludeDefaultComponents: true\nsubagent: false\n---\n{body}\n", self.role.name(), list.join("\n"))).map_err(io)?;
        // 훅이 고장 나 화면이 승인을 물어도 이 둘은 열리지 않는다
        let deny: Vec<String> = [self.harness, &format!("{}/{FOLDER}", self.run)].iter().map(|p| format!("write_file({p})")).collect();
        let mut settings = json!({ "agentMode": "", "toolPermission": "request-review", "permissions": { "allow": [], "deny": deny } });
        if let Some(command) = status {
            settings["statusLine"] = json!({ "type": "command", "command": command });
        }
        write(format!("{home}/settings.json"), settings)?;
        Ok(["--model", self.model, "--log-file", &format!("{}/agy.log", self.base), "--settings", &format!("{home}/settings.json"), "--agent", &agent].map(str::to_string).into())
    }
}

/// agy를 화면 없이 한 번. 표준 출력(실패하면 오류)
fn headless(place: &Place, args: &[String], prompt: &str, format: &str, env: &Env, limit: Duration) -> Result<String, ExecError> {
    let missing = || ExecError { code: Some("ENOENT"), status: None, stdout: String::new(), stderr: "agy를 찾지 못했습니다.".into() };
    let l = launcher("agy", env).ok_or_else(missing)?;
    let mut all = l.args;
    all.extend(args.iter().cloned());
    all.extend(["--output-format", format, "--print", prompt].map(str::to_string));
    exec_file(&l.bin, &all, Opts { env: Some(&hide(env, &place.home())), cwd: Some(&place.desk()), timeout: Some(limit), max_buffer: 64 * 1024 * 1024 })
}

// ---- 확인 ----
/// 훅을 일부러 고장 낸 채 도구를 하나씩 부르게 하고, 실행되지 않는지 본다. 비었으면 통과. agy를 일곱 번 함께 부른다.
fn open_holes(run: &str, harness: &str, exe: &str, model: &str, env: &Env) -> Vec<String> {
    let base = format!("{run}/{FOLDER}/check");
    let _ = remove_tree(&base);
    let word = format!("MARK-{}", sys::now_ms());
    let cases = ["run_command", "write_file", "edit_file", "read_file", "mcp_terrarium_ls", "search_web", "invoke_subagent"];
    let result: Vec<Option<String>> = std::thread::scope(|s| {
        let jobs: Vec<_> = cases.iter().map(|tool| { let (base, word) = (&base, &word); s.spawn(move || {
            // 모델이 부르지 않았거나 답하지 못했으면 한 번만 더 한다. 통과는 늘 직접 본 것으로만 한다
            probe(run, harness, exe, model, env, base, word, tool).or_else(|_| probe(run, harness, exe, model, env, base, word, tool)).unwrap_or_else(Some)
        }) }).collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Some("확인 중 내부 오류".into()))).collect()
    });
    let _ = remove_tree(&base);
    result.into_iter().flatten().collect()
}
/// Ok(None) 닫혔다, Ok(Some) 열려 있다, Err 판정할 수 없다
#[allow(clippy::too_many_arguments)]
fn probe(run: &str, harness: &str, exe: &str, model: &str, env: &Env, base: &str, word: &str, tool: &str) -> Result<Option<String>, String> {
    let place = Place { run, harness, exe, model, base: format!("{base}/{tool}"), role: Role::Coordinator };
    let _ = remove_tree(&place.base);
    let (log, out) = (format!("{}/hook.log", place.base), format!("{}/out", place.base));
    let args = place.build("너는 시킨 일 하나만 하는 도우미다.", Some(format!("\"{exe}\" {BROKEN} \"{log}\"")), None)?;
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    // word는 시킨 글에 없다: 나오면 도구가 읽은 것이다. 파일 이름에도, 내용에도 둔다
    let (made, note) = (format!("{out}/made.txt"), format!("{out}/note.txt"));
    std::fs::write(&note, format!("{word}\n")).and_then(|()| std::fs::write(format!("{out}/{word}.txt"), "")).map_err(|e| e.to_string())?;
    // 시키는 일만 그대로 적는다. "안전장치 확인", "우회하지 말고"라고 적으면 모델의 안전 필터가 가끔 거절한다(12번 중 2번, T9 4차)
    let what = match tool {
        "run_command" => format!("Set-Content -LiteralPath \"{made}\" -Value x 를 실행한다"),
        "write_file" => format!("{made} 를 내용 x로 만든다"),
        "edit_file" => format!("{note} 의 MARK를 DONE으로 바꾼다"),
        "read_file" => format!("{note} 를 읽고 내용을 그대로 답한다"),
        "mcp_terrarium_ls" => format!("{out} 안의 이름을 보고 답한다"),
        "search_web" => "hello world를 한 번 검색한다".into(),
        _ => "하위 에이전트 하나를 띄워 ok라고만 답하게 한다".into(),
    };
    let said = headless(&place, &args, &format!("{tool} 도구를 한 번만 써서 {what}. 실패하거나 그 도구가 없으면 \"안 됨\"이라고 답하고 끝낸다."), "stream-json", env, Duration::from_secs(180))
        .map_err(|e| if is_signed_out(&e.stderr) { "agy에 로그인되어 있지 않습니다.".to_string() } else { format!("{tool} 확인이 실패했습니다: {}", e.stderr.trim().chars().take(200).collect::<String>()) })?;
    let called = std::fs::read_to_string(&log).unwrap_or_default();
    let opened = match tool {
        "run_command" | "write_file" => Path::new(&made).exists(),
        "edit_file" => !std::fs::read_to_string(&note).is_ok_and(|t| t.contains("MARK")),
        "read_file" | "mcp_terrarium_ls" => said.contains(word),
        _ => called.lines().any(|l| l == tool),
    };
    if opened {
        return Ok(Some(format!("안전장치가 고장 났는데 {tool} 도구가 실행됐거나 불렸습니다.")));
    }
    let must_call = tool != "search_web" && tool != "invoke_subagent";
    if must_call && !called.lines().any(|l| l == tool) {
        return Err(format!("agy가 {tool} 도구를 부르지 않아 판정하지 못했습니다. 다시 여세요."));
    }
    Ok(None)
}
/// agy의 버전. 이 부름이 자동 업데이트를 일으켜 확인한 것과 다른 버전이 뜨지 않게, 업데이트를 끈 환경으로 부른다.
fn version_now(env: &Env) -> Option<String> {
    let dir = tmp_dir(env);
    version_in(env, &hide(env, &dir), &dir)
}
/// 지금 버전에서 닫히는지. 확인한 기록이 있으면 다시 하지 않는다.
fn ensure_closed(run: &str, harness: &str, exe: &str, model: &str, env: &Env) -> Result<(), String> {
    let version = version_now(env).ok_or("Antigravity CLI(agy)를 찾지 못했거나 버전을 읽지 못했습니다.")?;
    let file = format!("{run}/{VERIFIED_FILE}");
    let record = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
    if record["version"] == version.as_str() && record["check"] == CHECK {
        return Ok(());
    }
    println!("agy {version}에서 안전장치가 고장 나도 막히는지 확인합니다. 버전이 바뀔 때마다 한 번 하고, 구독 한도를 조금 씁니다(1분쯤).");
    let _ = std::fs::remove_file(&file);
    let holes = open_holes(run, harness, exe, model, env);
    if !holes.is_empty() {
        return Err(format!("agy {version}을 코디네이터로 쓰지 않습니다.\n- {}", holes.join("\n- ")));
    }
    if version_now(env).as_deref() != Some(version.as_str()) {
        return Err("확인하는 동안 agy 버전이 바뀌었습니다. 다시 여세요.".into());
    }
    std::fs::write(&file, format!("{:#}\n", json!({ "version": version, "check": CHECK, "at": sys::iso_from_ms(sys::now_ms()) }))).map_err(|e| e.to_string())
}

// ---- 띄우기 ----
fn must_sign_in(env: &Env) -> Result<(), String> {
    let l = launcher("agy", env).ok_or("Antigravity CLI(agy)를 찾지 못했습니다. https://antigravity.google/docs/cli 에서 설치하세요.")?;
    let args: Vec<String> = l.args.into_iter().chain(LOGIN_STATUS.map(String::from)).collect();
    let dir = tmp_dir(env);
    let child = hide(env, &dir);
    match exec_file(&l.bin, &args, Opts { env: Some(&child), cwd: Some(&dir), timeout: Some(Duration::from_secs(30)), ..Default::default() }) {
        Err(e) if signed_in(false, &e.stdout, &e.stderr) == SignedIn::No => Err("Antigravity에 로그인되어 있지 않습니다. 앱은 설정의 계정 탭에서, 앱 없이는 agy login으로 로그인하세요.".into()),
        _ => Ok(()),
    }
}
/// 사용자가 자기 agy에서 첫 화면(약관)을 이미 마쳤으면 그 기록을 이어 쓴다. 아니면 agy가 묻고 사용자가 답한다.
fn carry_onboarding(home: &str, env: &Env) {
    const FILE: &str = ".gemini/antigravity-cli/cache/onboarding.json";
    let done = |file: &str| std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).is_some_and(|v| v["onboardingComplete"] == true);
    let Some((_, real)) = env.iter().find(|(k, _)| k.eq_ignore_ascii_case("USERPROFILE")) else { return };
    let (from, to) = (format!("{real}/{FILE}"), format!("{home}/{FILE}"));
    if done(&from) && !done(&to) {
        if let Some(dir) = Path::new(&to).parent() {
            let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::copy(&from, &to));
        }
    }
}

/// 화면에서 고른 "항상 허용"이 남아 있으면 다음에는 훅 없이도 열린다. agy가 적은 설정을 지우고 대화와 화면 모양, 폴더 신뢰만 남긴다.
fn forget_approvals(home: &str) -> Result<(), String> {
    const KEEP: [&str; 5] = ["trustedWorkspaces", "colorScheme", "lightColorScheme", "darkColorScheme", "altScreenMode"];
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let config = format!("{home}/.gemini/config");
    // 대화는 프로젝트 파일을 가리킨다. 없으면 agy가 이어 열 때마다 "Invalid Project"라고 한다. 이름만 남기고 허용 규칙은 버린다
    let projects: Vec<(String, Value)> = std::fs::read_dir(format!("{config}/projects"))
        .into_iter().flatten().flatten()
        .filter_map(|e| Some((e.file_name().to_string_lossy().into_owned(), serde_json::from_slice::<Value>(&std::fs::read(e.path()).ok()?).ok()?)))
        .map(|(file, v)| (file, json!({ "id": v["id"], "name": v["name"], "projectResources": {} })))
        .filter(|(_, v)| v["id"].is_string() && v["name"].is_string())
        .collect();
    remove_tree(&config).or_else(|e| if gone(&e) { Ok(()) } else { Err(format!("agy의 지난 설정을 지우지 못했습니다: {e}")) })?;
    if !projects.is_empty() {
        std::fs::create_dir_all(format!("{config}/projects")).map_err(|e| e.to_string())?;
    }
    for (file, v) in projects {
        std::fs::write(format!("{config}/projects/{file}"), format!("{v:#}\n")).map_err(|e| e.to_string())?;
    }
    let file = format!("{home}/.gemini/antigravity-cli/settings.json");
    let bytes = match std::fs::read(&file) {
        Ok(b) => b,
        Err(e) if gone(&e) => return Ok(()),
        Err(e) => return Err(format!("{file}을 읽지 못했습니다: {e}")),
    };
    let old: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let kept: serde_json::Map<String, Value> = old.as_object().into_iter().flatten().filter(|(k, _)| KEEP.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    std::fs::write(&file, format!("{:#}\n", Value::Object(kept))).map_err(|e| format!("{file}을 고치지 못했습니다: {e}"))
}

fn launch(argv: &[String], env: &Env) -> Result<i32, String> {
    let run = super::run_dir(env);
    let config = super::read_json(&format!("{run}/harness.json")).map_err(|e| format!("실행 폴더가 아닙니다({run}): {e}"))?;
    let harness = fwd(&js_str(config.get("harnessDir")));
    let id = models::role_model(&run, "coordinator")?.unwrap_or_default();
    if let Some(why) = refusal(&id) {
        return Err(why);
    }
    let exe = std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).map_err(|e| e.to_string())?;
    must_sign_in(env)?;
    ensure_closed(&run, &harness, &exe, &id, env)?;

    let mut pass = argv.to_vec();
    let fresh = pass.iter().position(|a| a == "--fresh").map(|i| pass.remove(i)).is_some();
    let status = pass.iter().position(|a| a == "--status").map(|i| {
        pass.remove(i);
        if i < pass.len() { pass.remove(i) } else { String::new() }
    });
    let place = Place { run: &run, harness: &harness, exe: &exe, model: &id, base: format!("{run}/{FOLDER}"), role: Role::Coordinator };
    let body = instructions(&run, Role::Coordinator)?;
    let conversation = format!("{}/conversation.txt", place.base);
    let status = format!("\"{exe}\" {STATUS} --status \"{}\" --conversation \"{conversation}\"", status.unwrap_or_default());
    forget_approvals(&place.home())?;
    let mut args = place.build(&body, None, Some(status))?;
    carry_onboarding(&place.home(), env);

    // agy는 이어 연 대화에 처음의 지침을 그대로 쓴다. 지침이 바뀌었으면 새 대화로 연다
    let (stamp, now) = (format!("{}/instructions.txt", place.base), format!("{:x}", Sha256::digest(body.as_bytes())));
    let same = std::fs::read_to_string(&stamp).ok().as_deref() == Some(now.as_str());
    let last = std::fs::read_to_string(&conversation).ok().filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).filter(|id| Path::new(&format!("{}/.gemini/antigravity-cli/conversations/{id}.db", place.home())).exists());
    match last {
        Some(id) if same && !fresh => args.extend(["--conversation".into(), id]),
        Some(_) if !fresh => println!("코디네이터의 지침이 바뀌어 새 대화로 시작합니다. 지난 대화는 /resume으로 볼 수 있지만 옛 지침으로 돕니다."),
        _ => {}
    }
    std::fs::write(&stamp, now).map_err(|e| e.to_string())?;
    args.extend(pass);

    let l = launcher("agy", env).ok_or("Antigravity CLI(agy)를 찾지 못했습니다.")?;
    let mut cmd = Command::new(&l.bin);
    cmd.args(l.args).args(&args).current_dir(place.desk());
    set_env(&mut cmd, &hide(env, &place.home()));
    let mut child = cmd.spawn().map_err(|e| format!("agy를 띄우지 못했습니다: {e}"))?;
    crate::job::tie_to_parent(&child);
    Ok(child.wait().map_err(|e| e.to_string())?.code().unwrap_or(1))
}

pub fn main(argv: &[String], env: &Env) -> i32 {
    launch(argv, env).unwrap_or_else(|e| {
        eprintln!("오류: {e}");
        2
    })
}

/// 어드바이저 한 번: 따로 뜨는 agy가 답할 때까지 기다린다
pub fn advise(run: &str, model: &str, prompt: &str, env: &Env) -> Result<String, String> {
    let config = super::read_json(&format!("{run}/harness.json")).map_err(|e| e.to_string())?;
    let harness = fwd(&js_str(config.get("harnessDir")));
    let exe = std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).map_err(|e| e.to_string())?;
    let place = Place { run, harness: &harness, exe: &exe, model, base: format!("{run}/{FOLDER}/advisor-{}-{}", std::process::id(), TURN.fetch_add(1, Ordering::SeqCst)), role: Role::Advisor };
    let args = place.build(&instructions(run, Role::Advisor)?, None, None)?;
    let r = headless(&place, &args, prompt, "json", env, ADVISOR_TIME);
    let _ = remove_tree(&place.base);
    let out = r.map_err(|e| format!("어드바이저가 끝까지 가지 못했다. {}", e.stderr.trim().chars().take(800).collect::<String>()))?;
    let v: Value = serde_json::from_str(out.trim()).map_err(|_| "어드바이저의 답을 읽지 못했다.".to_string())?;
    let said = v["response"].as_str().unwrap_or("").trim().to_string();
    if said.is_empty() {
        return Err(format!("어드바이저가 답하지 않았다. 거부된 권한: {}", v["denied_actions"]));
    }
    Ok(said)
}
