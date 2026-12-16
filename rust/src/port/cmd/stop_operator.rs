//! operator/stop-operator.mjs: 하달 중단.
use crate::jsx::{get, js_str, truthy, utf16_prefix};
use crate::job::process_alive;
use crate::port::config::load_operator_config;
use crate::port::exec::{exec_file, Env, Opts};
use crate::port::github_flow::one_line;
use crate::port::handoff::handoff_names;
use crate::port::host::Host;
use crate::port::launch::{cleanup_handoff, default_git, fwd, prune_dead_pids};
use crate::port::sys;
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

const MAX_PIDS: usize = 64;
static HANDOFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h[1-9][0-9]{0,8}$").expect("regex"));
static IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^"([^"]*)""#).expect("regex"));
static ALLOWED_IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(node|claude)(\.exe)?$").expect("regex"));

enum Failure {
    Usage(String),
    Config(String),
    Other(String),
}
impl From<String> for Failure {
    fn from(m: String) -> Failure {
        Failure::Other(m)
    }
}

/// pid 하나를 프로세스 트리째 종료한다. 이미 없으면 성공. 이미지가 node·claude가 아니면 거부한다(pid 재사용 대비).
fn default_kill(pid: u64) -> Result<(), String> {
    let root = std::env::var("SystemRoot").ok().filter(|r| !r.is_empty()).unwrap_or_else(|| "C:\\Windows".into());
    let run = |tool: &str, args: &[String]| exec_file(&format!("{root}\\System32\\{tool}"), args, Opts { timeout: Some(Duration::from_secs(10)), ..Default::default() });
    let failed = |tool: &str| format!("Command failed: {tool}");
    let image = || -> Result<Option<String>, String> {
        let out = run("tasklist.exe", &["/FI".into(), format!("PID eq {pid}"), "/FO".into(), "CSV".into(), "/NH".into()]).map_err(|_| failed("tasklist.exe"))?;
        Ok(IMAGE.captures(crate::jsx::js_trim(&out)).map(|c| c[1].to_string()))
    };
    let Some(name) = image()? else { return Ok(()) };
    if !ALLOWED_IMAGE.is_match(&name) {
        return Err(format!("pid {pid}의 이미지가 {}입니다(node/claude가 아니라 종료를 거부함)", utf16_prefix(&one_line(&name), 40)));
    }
    match run("taskkill.exe", &["/T".into(), "/F".into(), "/PID".into(), pid.to_string()]) {
        Ok(_) => Ok(()),
        Err(e) if e.status == Some(128) => Ok(()),
        // 앞서 죽인 트리에 들어 있어 끝나는 중이면 1로 끝난다. 그 pid가 이제 없으면 성공이다.
        Err(_) if image()?.is_none() => Ok(()),
        Err(_) => Err(failed("taskkill.exe")),
    }
}

struct Session {
    data: Value,
    pids: Vec<u64>,
    own: Option<u64>,
}

fn read_session(file: &str, host: &dyn Host) -> Result<Session, String> {
    let unreadable = |code: &str| format!("session.json을 읽을 수 없습니다({code}): {file}");
    let bytes = std::fs::read(file).map_err(|e| unreadable(if e.kind() == std::io::ErrorKind::NotFound { "ENOENT" } else { "EIO" }))?;
    let data: Value = serde_json::from_slice(&bytes).map_err(|_| unreadable("형식 오류"))?;
    if !data.is_object() {
        return Err("session.json 형식이 올바르지 않습니다.".into());
    }
    if truthy(get(&data, "stoppedAt")) {
        return Ok(Session { data, pids: Vec::new(), own: None });
    }
    let ended = truthy(get(&data, "endedAt"));
    let mut list: Vec<Value> = Vec::new();
    if let Some(p) = get(&data, "pid").filter(|_| !ended) {
        list.push(p.clone());
    }
    if let Some(p) = get(&data, "pids") {
        list.extend(p.as_array().ok_or("session.json의 pids가 배열이 아닙니다.")?.iter().cloned());
    }
    if list.is_empty() {
        if ended {
            return Ok(Session { data, pids: Vec::new(), own: None });
        }
        return Err("session.json에 종료할 pid가 없습니다.".into());
    }
    if list.len() > MAX_PIDS {
        return Err(format!("session.json의 pid가 {MAX_PIDS}개를 넘습니다."));
    }
    let mut pids = Vec::new();
    for p in &list {
        let n = p.as_f64().filter(|n| n.fract() == 0.0 && *n > 1.0 && *n <= 9_007_199_254_740_991.0).map(|n| n as u64);
        let n = n.filter(|n| *n != u64::from(host.pid()) && *n != u64::from(host.parent_pid()));
        let Some(n) = n else { return Err(format!("session.json의 pid가 올바르지 않습니다: {}", utf16_prefix(&p.to_string(), 20))) };
        if !pids.contains(&n) {
            pids.push(n);
        }
    }
    let own = (!ended).then(|| get(&data, "pid").and_then(Value::as_f64).map(|n| n as u64)).flatten();
    Ok(Session { data, pids, own })
}

fn run(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, Failure> {
    let handoff = match argv {
        [flag, h] if flag == "--handoff" => {
            if !HANDOFF.is_match(h) {
                return Err(Failure::Usage("--handoff는 h<번호> 모양이어야 합니다(예: h1).".into()));
            }
            h.clone()
        }
        _ => return Err(Failure::Usage("사용법: --handoff h<N> (다른 인자와 중복은 허용하지 않습니다)".into())),
    };
    let run = super::run_dir(env);
    let config_file = format!("{run}/harness.json");
    if !Path::new(&config_file).exists() {
        return Err(Failure::Other(format!("실행 폴더에 harness.json이 없습니다: {run}")));
    }
    let config = super::read_json(&config_file)?;
    load_operator_config(&format!("{}/operator/operator.config.json", fwd(&js_str(config.get("harnessDir")))), None).map_err(Failure::Config)?;
    if !Path::new(&format!("{run}/handoffs/{handoff}")).exists() {
        return Err(Failure::Other(format!("하달 {handoff} 폴더가 없습니다.")));
    }
    let names = handoff_names(Some(&json!(handoff)), None, Some(&json!(run)))?;
    let session_file = js_str(names.get("sessionFile"));

    // 1. 아무것도 읽거나 종료하기 전에 중단 표시를 먼저 쓴다.
    let stopped_at = sys::iso_from_ms(sys::now_ms());
    let marker = format!("{run}/handoffs/{handoff}/stopped.json");
    let created = !Path::new(&marker).exists();
    super::write_pretty(&marker, &json!({ "stoppedAt": stopped_at }))?;
    if host.injected("afterMarker") {
        host.call("afterMarker", json!([])).map_err(|e| Failure::Other(e.message))?;
    }
    // 첫 kill 전에 실패하면 이번 호출이 만든 표시는 지운다
    let mut first = Some(read_session(&session_file, host).inspect_err(|_| {
        if created {
            let _ = std::fs::remove_file(&marker);
        }
    })?);

    // 2. 새 pid가 더 나오지 않을 때까지 다시 읽으며 종료한다.
    let mut killed: Vec<u64> = Vec::new();
    let mut did_kill = false;
    for _ in 0..5 {
        let Session { data, pids, own } = match first.take() {
            Some(s) => s,
            None => read_session(&session_file, host)?,
        };
        let others: Vec<Value> = pids.iter().filter(|p| Some(**p) != own).map(|p| json!(p)).collect();
        let alive: Vec<Value> = if host.injected("probe") {
            let mut kept = Vec::new();
            for p in others {
                if truthy(Some(&host.call("probe", json!([p])).map_err(|e| Failure::Other(e.message))?)) {
                    kept.push(p);
                }
            }
            kept
        } else {
            prune_dead_pids(&others, &process_alive)
        };
        let todo: Vec<u64> = pids.iter().copied().filter(|p| !killed.contains(p) && (Some(*p) == own || alive.contains(&json!(p)))).collect();
        if truthy(get(&data, "stoppedAt")) || todo.is_empty() {
            break;
        }
        let mut failed = Vec::new();
        for pid in todo {
            killed.push(pid);
            let done = if host.injected("kill") { host.call("kill", json!([pid])).map(|_| ()).map_err(|e| e.message) } else { default_kill(pid) };
            if let Err(e) = done {
                failed.push(format!("{pid}({})", utf16_prefix(&one_line(&e), 80)));
            }
        }
        if !failed.is_empty() {
            return Err(Failure::Other(format!("프로세스를 종료하지 못했습니다: {}. 이름 공간은 정리하지 않았습니다.", failed.join(", "))));
        }
        did_kill = true;
    }
    // 가장 새 session.json에 stoppedAt만 더한다
    if did_kill {
        let mut data = read_session(&session_file, host)?.data;
        data["stoppedAt"] = json!(stopped_at);
        super::write_pretty(&session_file, &data)?;
    }

    let memo = fwd(&js_str(config.get("targetProject")));
    if host.injected("cleanupHandoff") {
        host.call("cleanupHandoff", json!([{ "handoff": handoff, "run": run, "memo": memo }])).map_err(|e| Failure::Other(e.message))?;
    } else {
        cleanup_handoff(&handoff, &run, &memo, &default_git)?;
    }
    Ok(3)
}

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    Ok(run(argv, env, host).unwrap_or_else(|e| {
        let reason = match e {
            Failure::Usage(m) => format!("인자 오류: {m}"),
            Failure::Config(m) => format!("설정 오류: {m}"),
            Failure::Other(m) => m,
        };
        host.write(&format!("오류: {}", one_line(&reason)));
        2
    }))
}
