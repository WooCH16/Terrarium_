//! 명령줄 진입점들(operator/*.mjs의 main).
pub mod wait_operator;

use super::exec::{env_get, Env};
use super::host::Host;
use super::launch::fwd;

/// HARNESS_RUN_DIR 또는 지금 폴더(슬래시)
pub fn run_dir(env: &Env) -> String {
    let dir = env_get(env, "HARNESS_RUN_DIR").filter(|d| !d.is_empty()).cloned();
    fwd(&dir.unwrap_or_else(|| std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()))
}

pub type Main = fn(&[String], &Env, &mut dyn Host) -> Result<i32, String>;

/// 옮긴 명령만 있다. (진입점, 시험이 넣을 수 있는 가짜 함수 이름)
pub fn find(name: &str) -> Option<(Main, &'static [&'static str])> {
    match name {
        "wait-operator" => Some((wait_operator::main, &["write"])),
        _ => None,
    }
}
