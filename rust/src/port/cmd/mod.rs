//! 명령줄 진입점들(operator/*.mjs의 main).
pub mod agy;
pub mod agy_closed;
pub mod agy_coordinator;
pub mod agy_operator;
pub mod agy_tools;
pub mod agy_verify;
pub mod ask_advisor;
pub mod issues;
pub mod merge_adapter;
pub mod pi_coordinator;
pub mod preflight;
pub mod push_branch;
pub mod result_draft;
pub mod route_issue;
pub mod run_operator;
pub mod run_research;
pub mod run_reviewer;
pub mod run_train;
pub mod run_worker;
pub mod setup;
pub mod stop_operator;
pub mod wait_operator;

use super::exec::{env_get, exec_file, script_aware, Env, Opts};
use super::host::Host;
use super::jev::{ask_jev_with_retry, https, HttpFail, HttpReply, HttpRequest, RETRIES};
use super::launch::fwd;
use serde_json::{json, Value};

/// 원본의 UsageError·ConfigError·그 밖의 구분. 보고 줄의 머리말이 다르다.
pub enum Failure {
    Usage(String),
    Config(String),
    Other(String),
}
impl From<String> for Failure {
    fn from(m: String) -> Failure {
        Failure::Other(m)
    }
}
impl Failure {
    pub fn reason(&self) -> String {
        match self {
            Failure::Usage(m) => format!("인자 오류: {m}"),
            Failure::Config(m) => format!("설정 오류: {m}"),
            Failure::Other(m) => m.clone(),
        }
    }
}

/// HARNESS_RUN_DIR 또는 지금 폴더(슬래시)
pub fn run_dir(env: &Env) -> String {
    let dir = env_get(env, "HARNESS_RUN_DIR").filter(|d| !d.is_empty()).cloned();
    fwd(&dir.unwrap_or_else(|| std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()))
}

/// 원본의 launchSession은 main에 넘긴 env가 아니라 process.env를 읽는다.
/// 유니코드가 아닌 값은 대체 글자로 바꿔 담는다(std::env::vars()는 그런 변수가 하나만 있어도 멈춘다).
pub fn process_env() -> Env {
    std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect()
}

pub fn read_json(file: &str) -> Result<Value, String> {
    serde_json::from_slice(&std::fs::read(file).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
pub fn write_pretty(file: &str, v: &Value) -> Result<(), String> {
    std::fs::write(file, serde_json::to_string_pretty(v).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// run-operator.mjs의 defaultExec: HARNESS_GH_BIN이 있으면 그것을(.mjs·.js는 node로). 실패 메시지는 원본과 같은 모양.
pub fn gh_exec(env: &Env, bin: &str, args: &[&str]) -> Result<String, String> {
    let (file, mut full) = match env_get(env, "HARNESS_GH_BIN").filter(|c| !c.is_empty()) {
        Some(custom) => script_aware(custom),
        None => (bin.to_string(), Vec::new()),
    };
    full.extend(args.iter().map(|a| a.to_string()));
    exec_file(&file, &full, Opts { env: None, timeout: None, max_buffer: 16 * 1024 * 1024, ..Default::default() }).map_err(|e| format!("Command failed: {file} {}\n{}", full.join(" "), e.stderr))
}

/// Jev를 부른다. 시험의 가짜(askJev, fetch, sleep)가 있으면 그것을 쓴다. 실패는 (JevError인가, 말).
pub fn ask_jev_through(host: &mut dyn Host, jev: &Value, key: &str, state: &Value, questions: &Value) -> Result<Value, (bool, String)> {
    if host.injected("askJev") {
        return host.call("askJev", json!([{ "jev": jev, "key": key, "state": state, "questions": questions }, {}])).map_err(|e| (e.name == "JevError", e.message));
    }
    let host = std::cell::RefCell::new(host);
    let sleep = |ms: u64| {
        let mut h = host.borrow_mut();
        if h.injected("sleep") {
            let _ = h.call("sleep", json!([ms]));
        } else {
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
    };
    // 시험의 가짜 fetch: [url, { method, headers, body }] → { status, retryAfter, text }
    let transport = |request: &HttpRequest| -> Result<HttpReply, HttpFail> {
        let mut h = host.borrow_mut();
        if !h.injected("fetch") {
            drop(h);
            return https(request);
        }
        let headers: serde_json::Map<String, Value> = request.headers.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        let reply = h.call("fetch", json!([request.url, { "method": "POST", "headers": headers, "body": request.body }])).map_err(|e| HttpFail::Failed(e.message))?;
        Ok(HttpReply {
            status: reply.get("status").and_then(Value::as_u64).unwrap_or(0) as u16,
            retry_after: reply.get("retryAfter").filter(|v| !v.is_null()).map(|v| crate::jsx::js_str(Some(v))),
            text: crate::jsx::str_or_empty(reply.get("text")),
        })
    };
    ask_jev_with_retry(jev, Some(key), state, questions, &sleep, RETRIES, &transport).map(|(body, _)| body).map_err(|e| (true, e.message))
}

pub type Main = fn(&[String], &Env, &mut dyn Host) -> Result<i32, String>;

/// 하달 명령에 시험이 넣는 가짜(이슈 쪽은 issues::NAMES).
const OPERATOR_NAMES: &[&str] = &[
    "write", "writeErr", "onAsk", "onAnswered", "git", "launchSession", "cleanupHandoff", "handoffHasWork", "removeHandoffWorktrees", "provenOnMain",
    "fetchIssue", "setState", "prefetch", "prefetchFailures", "refresh", "ensureLabels", "countReports", "countReviewed",
    "fetchDependsOn", "fetchTeam", "fetchIssueData", "createIssue", "comment",
];

/// 옮긴 명령만 있다. (진입점, 시험이 넣을 수 있는 가짜 함수 이름)
pub fn find(name: &str) -> Option<(Main, &'static [&'static str])> {
    match name {
        "wait-operator" => Some((wait_operator::main, &["write"])),
        "stop-operator" => Some((stop_operator::main, &["write", "kill", "probe", "afterMarker", "cleanupHandoff"])),
        "ask-advisor" => Some((ask_advisor::main, &["write", "issueText", "advise"])),
        "result-draft" => Some((result_draft::main, &["write", "fetchBody", "git"])),
        "route-issue" => Some((route_issue::main, &["write", "writeErr", "askJev", "sleep", "fetch"])),
        "run-operator" => Some((run_operator::main, OPERATOR_NAMES)),
        "run-research" => Some((run_research::main, OPERATOR_NAMES)),
        "run-reviewer" => Some((run_reviewer::main, &["write", "writeErr", "git", "gh", "askJev", "fetch", "sleep", "fetchIssue", "postComment"])),
        "run-worker" => Some((run_worker::main, &["write", "writeErr", "fetchIssueBody", "fetchIssueComments", "available", "git", "probe", "onAsk", "onAnswered"])),
        "merge-adapter-enqueue" => Some((merge_adapter::main_enqueue, &["write", "writeErr", "fetchIssueData", "setState", "isStopped", "runTests", "afterTest", "beforeFinal", "now", "adapter.enqueue", "adapter.land"])),
        "merge-adapter-land" => Some((merge_adapter::main_land, &["write", "writeErr", "fetchIssueData", "setState", "isStopped", "runTests", "afterTest", "beforeFinal", "now", "adapter.enqueue", "adapter.land"])),
        "run-reflect" => Some((merge_adapter::main_reflect, &["write", "writeErr", "fetchIssueData", "setState", "isStopped", "runTests", "afterTest", "beforeFinal", "now", "adapter.enqueue", "adapter.land"])),
        "push-branch" => Some((push_branch::main, &["write", "writeErr", "remoteGit"])),
        "run-train" => Some((run_train::main, &["write", "writeErr"])),
        "agy-guard" => Some((agy::guard_main, &["write", "writeErr"])),
        "agy-mcp" => Some((agy::mcp_main, &["write", "writeErr"])),
        "compact-notice" => Some((agy::notice_main, &["write", "writeErr"])),
        "preflight" => Some((preflight::main, &["write", "writeErr"])),
        "setup" => Some((setup::main, &["write", "writeErr"])),
        "agy-verify" => Some((agy_verify::main, &["write", "writeErr"])),
        "local-enqueue" => Some((merge_adapter::adapter_enqueue, &["write", "runTests", "isStopped", "now", "afterTest", "beforeFinal"])),
        "local-land" => Some((merge_adapter::adapter_land, &["write", "runTests", "isStopped", "now", "afterTest", "beforeFinal"])),
        _ => None,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStringExt;

    // 유니코드가 아닌 값이 든 환경 변수 하나 때문에 멈추면 안 된다. 다른 시험에 섞이지 않게 도우미 시험을 자식으로 띄운다.
    fn helper_passes_with_a_broken_variable(helper: &str) -> bool {
        let broken = std::ffi::OsString::from_wide(&[0x61, 0xD800, 0x62]);
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("port::cmd::tests::{helper}")])
            .env("TERRARIUM_TEST_BROKEN", broken)
            .env("TERRARIUM_TEST_INTACT", "그대로")
            .output()
            .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("1 passed"))
    }

    #[test]
    fn a_broken_variable_does_not_stop_process_env() {
        assert!(helper_passes_with_a_broken_variable("helper_process_env"));
    }
    #[test]
    fn helper_process_env() {
        if std::env::var_os("TERRARIUM_TEST_BROKEN").is_none() {
            return;
        }
        let env = process_env();
        assert!(env["TERRARIUM_TEST_BROKEN"] == "a\u{FFFD}b" && env["TERRARIUM_TEST_INTACT"] == "그대로");
    }

    #[test]
    fn a_broken_variable_does_not_stop_the_app_from_running_programs() {
        assert!(helper_passes_with_a_broken_variable("helper_app_run"));
    }
    #[test]
    fn helper_app_run() {
        if std::env::var_os("TERRARIUM_TEST_BROKEN").is_none() {
            return;
        }
        let args = ["/d", "/c", "exit 0"].map(String::from);
        let out = crate::app::services::run(crate::app::services::Call { bin: "cmd", args: &args, base: None, env: &[], cwd: None, timeout: std::time::Duration::from_secs(20) });
        assert!(out.ok());
    }
}
