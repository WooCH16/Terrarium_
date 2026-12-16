//! 명령줄 진입점들(operator/*.mjs의 main).
pub mod ask_advisor;
pub mod result_draft;
pub mod route_issue;
pub mod stop_operator;
pub mod wait_operator;

use super::exec::{env_get, exec_file, script_aware, Env, Opts};
use super::host::Host;
use super::launch::fwd;
use serde_json::Value;

/// HARNESS_RUN_DIR 또는 지금 폴더(슬래시)
pub fn run_dir(env: &Env) -> String {
    let dir = env_get(env, "HARNESS_RUN_DIR").filter(|d| !d.is_empty()).cloned();
    fwd(&dir.unwrap_or_else(|| std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()))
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
    exec_file(&file, &full, Opts { env: None, timeout: None, max_buffer: 16 * 1024 * 1024 }).map_err(|e| format!("Command failed: {file} {}\n{}", full.join(" "), e.stderr))
}

pub type Main = fn(&[String], &Env, &mut dyn Host) -> Result<i32, String>;

/// 옮긴 명령만 있다. (진입점, 시험이 넣을 수 있는 가짜 함수 이름)
pub fn find(name: &str) -> Option<(Main, &'static [&'static str])> {
    match name {
        "wait-operator" => Some((wait_operator::main, &["write"])),
        "stop-operator" => Some((stop_operator::main, &["write", "kill", "probe", "afterMarker", "cleanupHandoff"])),
        "ask-advisor" => Some((ask_advisor::main, &["write", "issueText", "advise"])),
        "result-draft" => Some((result_draft::main, &["write", "fetchBody", "git"])),
        "route-issue" => Some((route_issue::main, &["write", "writeErr", "askJev", "sleep", "fetch"])),
        _ => None,
    }
}
