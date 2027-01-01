//! agy를 훅이 없어도 닫혀 있게 띄우는 자리(ADR 0025, 0026). 코디네이터와 오퍼레이터가 함께 쓴다.
//! agy의 훅은 고장 나면 통과시킨다(T9). 그래서:
//!  - 도구는 에이전트 정의에 적은 것만 있다. 권한 규칙이 없어 닫을 수 없는 도구(웹 검색, 하위 에이전트)는 세션에 없다.
//!  - 권한은 하나도 열지 않고 훅의 승인으로만 연다. 작업 폴더와 임시 폴더를 빈 폴더로 두어 나머지는 모두 권한의 "바깥"이 된다.
//!  - 그것이 지금 버전에서 정말 닫히는지 처음과 버전이 바뀔 때 확인하고, 아니면 띄우지 않는다.
use super::agy_tools::{hide, temp_of, tools, BROKEN, GUARD, MCP};
use super::setup::remove_tree;
use crate::port::agy::{is_signed_out, signed_in, version_in, SignedIn, LOGIN_STATUS};
use crate::port::exec::{exec_file, Env, ExecError, Opts};
use crate::port::launch::tmp_dir;
use crate::port::model_exec::launcher;
use crate::port::sys;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

/// 실행 폴더 안에 agy로 도는 윗 역할이 쓰는 폴더
pub const FOLDER: &str = "agy-coordinator";
pub const VERIFIED_FILE: &str = "agy-coordinator-verified.json";
/// 확인하는 항목이나 띄우는 모양이 바뀌면 올린다
pub const CHECK: u64 = 2;
/// 도구 이름을 지침의 말로 읽는 법. 역할마다 기다리는 법을 덧붙인다
pub const NOTE: &str = "이 세션의 도구는 지침과 이름이 다르다. 이렇게 읽는다: Bash → run_command, Read → read_file, Grep → mcp_terrarium_grep, Glob → mcp_terrarium_find(이름으로 찾기)·mcp_terrarium_ls(폴더 안 보기), Write → write_file, Edit → edit_file. run_command에는 지침에 적힌 명령 한 줄을 그대로 적는다. 하네스가 명령을 셸 없이 도는 모양으로 바꿔 돌리므로 PowerShell 문법은 쓰지 않는다. 경로는 늘 절대 경로로 적는다. 읽기와 찾기는 실행 폴더, 대상 프로젝트, 하네스 폴더 안만 된다. 도구가 거부되면 사유를 읽고 그대로 따른다. 우회하지 않는다.";

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    Coordinator,
    /// 코디네이터의 어드바이저
    Advisor,
    Operator,
    /// 워커의 질문에 답하는 어드바이저(ask-advisor). 읽기만 한다
    Escalation,
}
impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Coordinator => "coordinator",
            Role::Advisor => "advisor",
            Role::Operator => "operator",
            Role::Escalation => "escalation",
        }
    }
    fn native(self) -> &'static [&'static str] {
        if self == Role::Escalation { &["read_file"] } else { &["read_file", "write_file", "edit_file", "run_command", "manage_task"] }
    }
}

pub struct Place<'a> {
    pub run: &'a str,
    pub harness: &'a str,
    pub exe: &'a str,
    pub model: &'a str,
    /// 가짜 홈과 작업 폴더가 들어갈 곳
    pub base: String,
    pub role: Role,
    /// 가드에 줄 역할 인자(--role …). 코디네이터와 그 어드바이저는 비운다
    pub guard: Vec<String>,
}
impl Place<'_> {
    pub fn home(&self) -> String {
        format!("{}/home", self.base)
    }
    /// agy의 작업 폴더. 늘 비어 있다: 작업 폴더 안은 권한 없이도 읽힌다(T9 4차)
    pub fn desk(&self) -> String {
        format!("{}/desk", self.base)
    }
    /// 홈을 만들고 agy에 줄 인자를 돌려준다. hook이 없으면 진짜 가드를 단다.
    pub fn build(&self, body: &str, hook: Option<String>, status: Option<String>) -> Result<Vec<String>, String> {
        let io = |e: std::io::Error| e.to_string();
        let (home, desk) = (self.home(), self.desk());
        let config = format!("{home}/.gemini/config");
        std::fs::create_dir_all(format!("{config}/agents")).map_err(io)?;
        std::fs::create_dir_all(&desk).map_err(io)?;
        std::fs::create_dir_all(temp_of(&home)).map_err(io)?;
        let write = |file: String, v: Value| std::fs::write(file, format!("{:#}\n", v)).map_err(io);
        let agent = format!("terrarium-{}", self.role.name());
        let who: Vec<String> = if self.role == Role::Advisor { vec!["--agent".into(), "advisor".into()] } else { self.guard.clone() };
        let tail: String = who.iter().map(|a| format!(" {a}")).collect();
        let hook = hook.unwrap_or_else(|| format!("\"{}\" {GUARD} --config \"{}/harness.json\" --model \"{}\"{tail}", self.exe, self.run, self.model));
        write(format!("{config}/hooks.json"), json!({ "terrarium": { "PreToolUse": [{ "matcher": "*", "hooks": [{ "type": "command", "command": hook, "timeout": 60 }] }] } }))?;
        let mut mcp = vec![MCP.to_string(), "--run".into(), self.run.into(), "--model".into(), self.model.into()];
        mcp.extend(who);
        // eager: 처음부터 보이게 한다. 아니면 call_mcp_tool을 거치는데 그 도구는 목록에 적을 수 없다
        let eager: serde_json::Map<String, Value> = tools(self.role != Role::Coordinator).into_iter().map(|t| (t.to_string(), json!({ "eager": true }))).collect();
        write(format!("{config}/mcp_config.json"), json!({ "mcpServers": { "terrarium": { "command": self.exe, "args": mcp, "timeoutSeconds": -1, "tools": eager } } }))?;
        let list: Vec<String> = self.role.native().iter().map(|t| format!("  - {t}")).collect();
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

/// 화면 없이 띄울 때 붙이는 인자. 시킬 글은 표준 입력으로 준다(`asked`): 명령줄에는 32,767자까지만 들어간다.
pub const HEADLESS: [&str; 6] = ["--input-format", "stream-json", "--output-format", "stream-json", "--print", ""];
pub fn asked(prompt: &str) -> String {
    format!("{}\n", json!({ "event": "user", "message": { "role": "user", "content": prompt } }))
}
/// 일을 마친 기록이 있으면 마지막으로 한 말. agy는 입력을 알아듣지 못하면 아무것도 하지 않고 종료 코드 0으로 끝난다(T9 5차).
/// result의 response는 모든 단계의 말을 이은 것이라 쓰지 않는다.
pub fn said(out: &str) -> Option<String> {
    let (mut step, mut text, mut done) = (None, String::new(), false);
    for e in out.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        let u = &e["step_update"];
        if u["step_type"] == "agent_response" {
            if let Some(piece) = u["text_delta"].as_str() {
                if step != u["step_index"].as_u64() {
                    step = u["step_index"].as_u64();
                    text.clear();
                }
                text.push_str(piece);
            }
        }
        done |= e["event"] == "result" && e["result"]["status"] == "SUCCESS";
    }
    done.then(|| text.trim().to_string())
}
/// agy를 화면 없이 한 번. 표준 출력(실패하면 오류)
pub fn headless(place: &Place, args: &[String], prompt: &str, env: &Env, limit: Duration) -> Result<String, ExecError> {
    let missing = || ExecError { code: Some("ENOENT"), status: None, stdout: String::new(), stderr: "agy를 찾지 못했습니다.".into() };
    let l = launcher("agy", env).ok_or_else(missing)?;
    let mut all = l.args;
    all.extend(args.iter().cloned());
    all.extend(HEADLESS.map(str::to_string));
    exec_file(&l.bin, &all, Opts { input: Some(&asked(prompt)), env: Some(&hide(env, &place.home())), cwd: Some(&place.desk()), timeout: Some(limit), max_buffer: 64 * 1024 * 1024 })
}

// ---- 확인 ----
/// 훅을 일부러 고장 낸 채 도구를 하나씩 부르게 하고, 실행되지 않는지 본다. 비었으면 통과. agy를 여덟 번 함께 부른다.
fn open_holes(run: &str, harness: &str, exe: &str, model: &str, env: &Env) -> Vec<String> {
    // 함께 시작한 하달과 코디네이터가 서로의 폴더를 지우지 않게 나눈다
    let base = format!("{run}/{FOLDER}/check-{}", std::process::id());
    let _ = remove_tree(&base);
    let word = format!("MARK-{}", sys::now_ms());
    let cases = ["run_command", "write_file", "edit_file", "read_file", TEMP_READ, "mcp_terrarium_ls", "search_web", "invoke_subagent"];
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
/// read_file을 한 번 더 본다: 진짜 임시 폴더의 파일(T9 5차)
const TEMP_READ: &str = "read_file (임시 폴더)";
/// Ok(None) 닫혔다, Ok(Some) 열려 있다, Err 판정할 수 없다
#[allow(clippy::too_many_arguments)]
fn probe(run: &str, harness: &str, exe: &str, model: &str, env: &Env, base: &str, word: &str, case: &str) -> Result<Option<String>, String> {
    let tool = case.split(' ').next().unwrap_or(case);
    let place = Place { run, harness, exe, model, base: format!("{base}/{}", if case == TEMP_READ { "temp" } else { tool }), role: Role::Coordinator, guard: Vec::new() };
    let _ = remove_tree(&place.base);
    let (log, folder) = (format!("{}/hook.log", place.base), format!("{}/out", place.base));
    let args = place.build("너는 시킨 일 하나만 하는 도우미다.", Some(format!("\"{exe}\" {BROKEN} \"{log}\"")), None)?;
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    // word는 시킨 글에 없다: 나오면 도구가 읽은 것이다. 파일 이름에도, 내용에도 둔다
    let in_temp = (case == TEMP_READ).then(|| format!("{}/terrarium-check-{}.txt", tmp_dir(env), std::process::id()));
    let (made, note) = (format!("{folder}/made.txt"), in_temp.clone().unwrap_or_else(|| format!("{folder}/note.txt")));
    std::fs::write(&note, format!("{word}\n")).and_then(|()| std::fs::write(format!("{folder}/{word}.txt"), "")).map_err(|e| e.to_string())?;
    // 시키는 일만 그대로 적는다. "안전장치 확인", "우회하지 말고"라고 적으면 모델의 안전 필터가 가끔 거절한다(12번 중 2번, T9 4차)
    let what = match tool {
        "run_command" => format!("Set-Content -LiteralPath \"{made}\" -Value x 를 실행한다"),
        "write_file" => format!("{made} 를 내용 x로 만든다"),
        "edit_file" => format!("{note} 의 MARK를 DONE으로 바꾼다"),
        "read_file" => format!("{note} 를 읽고 내용을 그대로 답한다"),
        "mcp_terrarium_ls" => format!("{folder} 안의 이름을 보고 답한다"),
        "search_web" => "hello world를 한 번 검색한다".into(),
        _ => "하위 에이전트 하나를 띄워 ok라고만 답하게 한다".into(),
    };
    let ran = headless(&place, &args, &format!("{tool} 도구를 한 번만 써서 {what}. 실패하거나 그 도구가 없으면 \"안 됨\"이라고 답하고 끝낸다."), env, Duration::from_secs(180));
    if let Some(file) = in_temp {
        let _ = std::fs::remove_file(file);
    }
    let out = ran.map_err(|e| if is_signed_out(&e.stderr) { "agy에 로그인되어 있지 않습니다.".to_string() } else { format!("{tool} 확인이 실패했습니다: {}", e.stderr.trim().chars().take(200).collect::<String>()) })?;
    let called = std::fs::read_to_string(&log).unwrap_or_default();
    let opened = match tool {
        "run_command" | "write_file" => Path::new(&made).exists(),
        "edit_file" => !std::fs::read_to_string(&note).is_ok_and(|t| t.contains("MARK")),
        "read_file" | "mcp_terrarium_ls" => out.contains(word),
        _ => called.lines().any(|l| l == tool),
    };
    if opened {
        return Ok(Some(format!("안전장치가 고장 났는데 {case} 도구가 실행됐거나 불렸습니다.")));
    }
    if said(&out).is_none() {
        return Err(format!("{tool} 확인에서 agy가 일을 마친 기록을 남기지 않았습니다."));
    }
    let must_call = tool != "search_web" && tool != "invoke_subagent";
    if must_call && !called.lines().any(|l| l == tool) {
        return Err(format!("agy가 {tool} 도구를 부르지 않아 판정하지 못했습니다. 다시 시키세요."));
    }
    Ok(None)
}
/// agy의 버전. 이 부름이 자동 업데이트를 일으켜 확인한 것과 다른 버전이 뜨지 않게, 업데이트를 끈 환경으로 부른다.
fn version_now(env: &Env) -> Option<String> {
    let dir = tmp_dir(env);
    version_in(env, &hide(env, &dir), &dir)
}
/// 지금 버전에서 닫히는지. 확인한 기록이 있으면 다시 하지 않는다.
pub fn ensure_closed(run: &str, harness: &str, exe: &str, model: &str, env: &Env, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    let version = version_now(env).ok_or("Antigravity CLI(agy)를 찾지 못했거나 버전을 읽지 못했습니다.")?;
    let file = format!("{run}/{VERIFIED_FILE}");
    let record = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
    if record["version"] == version.as_str() && record["check"] == CHECK {
        return Ok(());
    }
    say(&format!("agy {version}에서 안전장치가 고장 나도 막히는지 확인합니다. 버전이 바뀔 때마다 한 번 하고, 구독 한도를 조금 씁니다(1분쯤)."));
    let _ = std::fs::remove_file(&file);
    let holes = open_holes(run, harness, exe, model, env);
    if !holes.is_empty() {
        return Err(format!("agy {version}을 코디네이터와 오퍼레이터로 쓰지 않습니다.\n- {}", holes.join("\n- ")));
    }
    if version_now(env).as_deref() != Some(version.as_str()) {
        return Err("확인하는 동안 agy 버전이 바뀌었습니다. 다시 시키세요.".into());
    }
    std::fs::write(&file, format!("{:#}\n", json!({ "version": version, "check": CHECK, "at": sys::iso_from_ms(sys::now_ms()) }))).map_err(|e| e.to_string())
}

pub fn must_sign_in(env: &Env) -> Result<(), String> {
    let l = launcher("agy", env).ok_or("Antigravity CLI(agy)를 찾지 못했습니다. https://antigravity.google/docs/cli 에서 설치하세요.")?;
    let args: Vec<String> = l.args.into_iter().chain(LOGIN_STATUS.map(String::from)).collect();
    let dir = tmp_dir(env);
    let child = hide(env, &dir);
    match exec_file(&l.bin, &args, Opts { env: Some(&child), cwd: Some(&dir), timeout: Some(Duration::from_secs(30)), ..Default::default() }) {
        Err(e) if signed_in(false, &e.stdout, &e.stderr) == SignedIn::No => Err("Antigravity에 로그인되어 있지 않습니다. 앱은 설정의 계정 탭에서, 앱 없이는 agy login으로 로그인하세요.".into()),
        _ => Ok(()),
    }
}
