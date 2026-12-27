//! operator/run-research.mjs: 조사 모드 세션 시작.
use super::issues::Issues;
use super::run_operator::{write_dispatch, Record};
use super::Failure;
use crate::jsx::{js_str, str_or_empty, truthy};
use crate::port::config::load_operator_config;
use crate::port::exec::Env;
use crate::port::github_flow::one_line;
use crate::port::handoff::next_handoff;
use crate::port::host::Host;
use crate::port::launch::{fwd, is_stopped, launch_session, load_mode_docs, Session};
use crate::port::report::{exit_code, format_line};
use crate::port::sys;
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::LazyLock;

const DEFAULT_TIMEOUT_MS: u64 = 2 * 60 * 60 * 1000;
static ISSUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[1-9][0-9]{0,8}$").expect("regex"));

fn run(argv: &[String], env: &Env, host: &mut dyn Host, open: &mut Option<Record>) -> Result<i32, Failure> {
    let issue: u64 = match argv {
        [flag, n] if flag == "--issue" => {
            if !ISSUE.is_match(n) {
                return Err(Failure::Usage("--issue는 양의 정수 이슈 번호여야 합니다(예: 9).".into()));
            }
            n.parse().expect("확인한 숫자")
        }
        _ => return Err(Failure::Usage("사용법: --issue <n> (다른 인자와 중복은 허용하지 않습니다)".into())),
    };
    let run = super::run_dir(env);
    let config_file = format!("{run}/harness.json");
    if !Path::new(&config_file).exists() {
        return Err(Failure::Other(format!("실행 폴더에 harness.json이 없습니다: {run}")));
    }
    let config = super::read_json(&config_file)?;
    let harness_dir = fwd(&js_str(config.get("harnessDir")));
    load_operator_config(&format!("{harness_dir}/operator/operator.config.json"), Some(&run)).map_err(Failure::Config)?;
    let docs = load_mode_docs("research", &harness_dir).map_err(Failure::Config)?;

    // 진행 중인 하달은 건드리지 않고 다음 빈 번호를 점유한다
    let handoff = next_handoff(&run).map_err(|e| e.to_string())?;
    let prompt = [
        "# 이번 세션".to_string(),
        format!("- 하달: {handoff}"),
        format!("- 이슈: #{issue}"),
        format!("- 실행 폴더: {run}"),
        format!("- 지정 저장소: {}", js_str(config.get("designatedRepo"))),
        format!("- 이슈 클론: {}", js_str(config.get("issuesClone"))),
        format!("- 대상 프로젝트: {}", js_str(config.get("targetProject"))),
    ]
    .join("\n")
        + &format!("\n\n{docs}");
    let mut gh = Issues::new(host, &js_str(config.get("designatedRepo")), env);

    let team = if gh.has(host, "fetchTeam") { gh.fetch_team(host, issue)? } else { None };
    let data = json!({ "team": team, "mode": "research", "requested": [issue], "live": [issue], "excluded": [], "base": null, "issueBases": {}, "startedAt": sys::iso_from_ms(sys::now_ms()), "endedAt": null, "sessionOk": null, "rows": null });
    write_dispatch(&run, &handoff, &data);
    // 여기서부터 ?로 나가면 main이 기록을 닫는다
    let record = open.insert(Record { run: run.clone(), handoff: handoff.clone(), data });
    gh.ensure_labels(host)?;
    let timeout_ms = host.value("timeoutMs").and_then(|v| v.as_u64()).unwrap_or(DEFAULT_TIMEOUT_MS);
    // 한 번만 시도한다(재시작 없음)
    let result: Value = if host.injected("launchSession") {
        host.call("launchSession", json!([{ "mode": "research", "handoff": handoff, "run": run, "harnessDir": harness_dir, "issue": issue, "prompt": prompt, "timeoutMs": timeout_ms }])).map_err(String::from)?
    } else {
        let session = Session { mode: "research", handoff: &handoff, run: &run, harness_dir: &harness_dir, issue: Some(issue), issues: &[], prompt: &prompt, timeout_ms, base_handoff: None, driver_pid: host.pid() };
        let r = launch_session(&session, &super::process_env())?;
        let mut v = json!({ "code": r.code, "timedOut": r.timed_out });
        if let Some(e) = r.spawn_error {
            v["spawnError"] = json!(e);
        }
        v
    };
    gh.refresh(host)?;
    if let Some(e) = result.get("spawnError") {
        return Err(Failure::Other(format!("세션을 시작할 수 없습니다: {}. HARNESS_CLAUDE_BIN(기본 claude)은 실행 파일로 직접 실행할 수 있어야 합니다. claude.exe 또는 .js/.mjs 진입 파일 경로를 HARNESS_CLAUDE_BIN에 지정하세요(.cmd 래퍼는 지원하지 않습니다).", js_str(Some(e)))));
    }
    if is_stopped(&run, &handoff) {
        return Ok(3);
    }
    let ok = result.get("code").and_then(Value::as_i64) == Some(0) && !truthy(result.get("timedOut"));
    if !ok {
        gh.set_state(host, issue, "보류")?;
    }
    let got = gh.fetch_issue(host, issue)?;
    let state = if ok { str_or_empty(got.get("state")) } else { "보류".into() };
    let mut row = json!({ "number": issue, "state": state });
    if let Some(url) = got.get("url") {
        row["url"] = url.clone();
    }
    record.close(Vec::new(), &[("sessionOk", json!(ok)), ("rows", json!([{ "number": issue, "state": state }]))]);
    host.write(&format_line(Some(&row))?);
    Ok(exit_code(Some(&json!([row])), None)? as i32)
}

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let mut open = None;
    Ok(run(argv, env, host, &mut open).unwrap_or_else(|e| {
        if let Some(record) = open.as_mut().filter(|r| r.data["endedAt"].is_null()) {
            record.close(Vec::new(), &[("sessionOk", json!(false))]);
        }
        host.write(&format!("오류: {}", one_line(&e.reason())));
        2
    }))
}
