//! operator/wait-operator.mjs: 분리 실행한 하달·조사를 이어서 기다린다.
use crate::jsx::js_str;
use crate::port::background::{is_token, read_bg, report, wait_for, wait_ms_of};
use crate::port::exec::Env;
use crate::port::host::Host;
use crate::port::launch::fwd;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let token = match argv {
        [flag, token] if flag == "--wait" && is_token(token) => token,
        _ => {
            host.write("오류: 사용법: node wait-operator.mjs --wait <대기 번호(12자리)>");
            return Ok(2);
        }
    };
    let run = super::run_dir(env);
    if !Path::new(&format!("{run}/harness.json")).exists() {
        host.write(&format!("오류: 실행 폴더에 harness.json이 없습니다: {run}"));
        return Ok(2);
    }
    let config: Value = serde_json::from_slice(&std::fs::read(format!("{run}/harness.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let harness_dir = fwd(&js_str(config.get("harnessDir")));
    if read_bg(&run, token).is_none() {
        std::thread::sleep(Duration::from_millis(300));
        if read_bg(&run, token).is_none() {
            host.write(&format!("오류: 대기 번호 {token}의 분리 실행 기록이 없습니다."));
            return Ok(2);
        }
    }
    let wait_ms = host.value("waitMs").and_then(|v| v.as_f64()).unwrap_or_else(|| wait_ms_of(env));
    let poll_ms = host.value("pollMs").and_then(|v| v.as_u64()).unwrap_or(1000);
    let waited = wait_for(&run, token, wait_ms, poll_ms, None);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = report(waited, token, &harness_dir, Some(&run), &mut |l| out.push(l.to_string()), &mut |l| err.push(l.to_string()));
    out.iter().for_each(|l| host.write(l));
    err.iter().for_each(|l| host.err(l));
    Ok(code)
}
