//! app/test의 진행 표시·하달 기록 읽기 시험(lib.test.mjs, robust.test.mjs)을 옮긴 것.
use super::*;
use crate::app::testing::{repo, Temp};

fn no_gh(_: &[String]) -> Result<String, String> {
    Ok("[]".into())
}
fn nobody(_: &Value) -> bool {
    false
}

/// h<N>: 팀, 세션, 하달 기록(legacy면 없음), 워커 기록 줄.
struct Handoff<'a> {
    team: Option<&'a str>,
    session: Value,
    dispatch: Value,
    workers: &'a [&'a str],
    legacy: bool,
}
impl Default for Handoff<'_> {
    fn default() -> Self {
        Handoff { team: None, session: Value::Null, dispatch: json!({}), workers: &[], legacy: false }
    }
}
fn handoff(run: &Temp, n: u32, h: Handoff) {
    let d = format!("handoffs/h{n}");
    std::fs::create_dir_all(run.path(&d)).unwrap();
    if !h.session.is_null() {
        run.write(&format!("{d}/session.json"), h.session.to_string());
    }
    if !h.legacy {
        let mut dispatch = json!({ "team": h.team, "mode": "work", "requested": [n], "live": [n], "excluded": [], "base": null, "startedAt": "2026-11-20T01:00:00Z", "endedAt": "2026-11-20T01:30:00Z", "sessionOk": true });
        for (k, v) in h.dispatch.as_object().cloned().unwrap_or_default() {
            dispatch[k] = v;
        }
        run.write(&format!("{d}/dispatch.json"), dispatch.to_string());
    }
    if !h.workers.is_empty() {
        run.write(&format!("{d}/workers.jsonl"), format!("{}\n", h.workers.join("\n")));
    }
}
fn tower_run() -> Temp {
    let run = Temp::new("tower");
    run.write("harness.json", r#"{"designatedRepo":"o/r"}"#);
    std::fs::create_dir_all(run.path("handoffs")).unwrap();
    run
}
fn ended(n: u32) -> Value {
    json!({ "mode": "work", "issues": [n], "pids": [], "startedAt": "2026-11-20T01:00:00Z", "endedAt": "2026-11-20T01:30:00Z" })
}

#[test]
fn reads_labels_handoffs_advice_and_refusals_without_writing() {
    let run = Temp::new("status");
    run.write("harness.json", r#"{"designatedRepo":"o/r","projectName":"memo"}"#);
    run.write("handoffs/h1/session.json", r#"{"mode":"work","issues":[3],"pids":[]}"#);
    run.write("handoffs/h2/session.json", r#"{"mode":"work","issues":[4],"pids":[9]}"#);
    run.write("handoffs/h1/stopped.json", "{}");
    let advice = |time: &str, verdict: &str, sha: &str, attempt: u32| json!({ "time": time, "adviceId": "adv-1", "verdict": verdict, "sha256": sha.repeat(64), "attempt": attempt }).to_string();
    run.write("advice-log.jsonl", format!("{}\n{}\n", advice("t", "거부", "a", 1), advice("t2", "허용", "b", 2)));
    run.write("guard.log", format!("{}\n{}\nbroken\n", json!({ "time": "t", "agent_type": null, "tool_name": "Write", "allow": false, "reason": "대상 프로젝트" }), json!({ "time": "t", "agent_type": null, "tool_name": "Bash", "allow": true })));
    let calls = std::cell::RefCell::new(Vec::new());
    let gh = |args: &[String]| {
        calls.borrow_mut().push(args.to_vec());
        Ok(json!([{ "number": 4, "title": "정렬", "state": "OPEN", "labels": [{ "name": "enhancement" }, { "name": "리뷰대기" }], "url": "https://github.com/o/r/issues/4" }, { "number": 3, "title": "x", "state": "CLOSED", "labels": [], "url": "u" }]).to_string())
    };
    let s = read_status(&run.0, &gh, &|p| p.as_i64() == Some(9)).unwrap();
    assert_eq!(calls.borrow()[0][..2], ["issue", "list"], "이슈는 list로만 읽는다");
    let issues: Vec<Value> = s["issues"].as_array().unwrap().iter().map(|i| json!([i["number"], i["label"], i["open"]])).collect();
    assert_eq!(json!(issues), json!([[4, "리뷰대기", true], [3, "라벨 없음", false]]));
    let handoffs: Vec<Value> = s["handoffs"].as_array().unwrap().iter().map(|h| json!([h["name"], h["running"], h["stopped"]])).collect();
    assert_eq!(json!(handoffs), json!([["h2", true, false], ["h1", false, true]]));
    let verdicts: Vec<&str> = s["advice"].as_array().unwrap().iter().filter_map(|a| a["verdict"].as_str()).collect();
    assert_eq!(verdicts, ["허용", "거부"]);
    assert_eq!(s["guard"]["total"], 2);
    assert_eq!(s["guard"]["denied"][0]["tool"], "Write");
    let bad = read_status(&run.0, &|_| Err("gh 로그인 필요".into()), &nobody).unwrap();
    assert!(bad["issuesError"].as_str().unwrap().contains("gh 로그인 필요"));
}

#[test]
fn old_handoffs_have_no_team_and_broken_or_end_only_lines_are_not_workers() {
    let run = tower_run();
    for n in 1..=2 {
        handoff(&run, n, Handoff { legacy: true, session: ended(n), ..Default::default() });
    }
    let line = |v: Value| v.to_string();
    let start = |i: u32| line(json!({ "event": "start", "issue": i, "requestedModel": "claude", "model": "claude", "base": "main" }));
    let end = |i: u32, attempts: u32, status: &str| line(json!({ "event": "end", "issue": i, "status": status, "attempts": attempts, "model": "claude", "actualModel": "claude" }));
    let lines = [start(1), end(1, 1, "완료"), "{깨진 줄".to_string(), start(2), end(2, 3, "막힘"), line(json!({ "event": "end", "issue": 3, "status": "막힘", "attempts": 0, "model": null }))];
    let workers: Vec<&str> = lines.iter().map(String::as_str).collect();
    handoff(&run, 3, Handoff { team: Some("design"), session: ended(3), dispatch: json!({ "live": [1, 2, 3] }), workers: &workers, ..Default::default() });
    let s = read_status(&run.0, &no_gh, &nobody).unwrap();
    let all = s["handoffs"].as_array().unwrap();
    assert_eq!(all.len(), 3);
    for h in all.iter().filter(|h| h["name"] != "h3") {
        assert_eq!((&h["team"], &h["workers"]), (&Value::Null, &Value::Null), "옛 하달은 팀 없음, 워커 모름(0이 아님)");
    }
    let h3 = all.iter().find(|h| h["name"] == "h3").unwrap();
    let seen: Vec<Value> = h3["workers"].as_array().unwrap().iter().map(|w| json!([w["issue"], w["done"], w["status"], w["attempts"]])).collect();
    assert_eq!(json!(seen), json!([[1, true, "완료", 1], [2, true, "막힘", 3]]));
}

#[test]
fn a_remote_handoff_shows_only_after_its_records_arrive() {
    let run = tower_run();
    run.write("handoffs/h1/remote.json", r#"{"state":"starting","issues":["84","85"]}"#);
    let names = |run: &Temp| read_handoffs(&run.0, &nobody, None).iter().map(|h| js_str(h.get("name"))).collect::<Vec<_>>();
    assert!(names(&run).is_empty(), "팀과 이슈를 모르는 동안은 보이지 않는다");
    handoff(&run, 1, Handoff { team: Some("dev"), dispatch: json!({ "live": [84, 85], "endedAt": null, "sessionOk": null }), ..Default::default() });
    let h = &read_handoffs(&run.0, &nobody, None)[0];
    assert_eq!((&h["team"], &h["dispatch"]["live"]), (&json!("dev"), &json!([84, 85])));
    // 기록이 오기 전에 멈춘 하달은 보인다
    run.write("handoffs/h2/remote.json", r#"{"state":"starting"}"#);
    run.write("handoffs/h2/stopped.json", "{}");
    assert_eq!(names(&run), ["h2", "h1"]);
}

#[test]
fn a_handoff_whose_processes_died_is_orphaned_a_live_driver_keeps_it_running() {
    let run = tower_run();
    handoff(&run, 1, Handoff { team: Some("dev"), session: json!({ "mode": "work", "issues": [1], "pid": 111, "driverPid": 222 }), dispatch: json!({ "endedAt": null, "sessionOk": null }), ..Default::default() });
    let state = |s: &Value| (s["handoffs"][0]["running"] == true, s["handoffs"][0]["orphaned"] == true);
    assert_eq!(state(&read_status(&run.0, &no_gh, &nobody).unwrap()), (false, true));
    assert_eq!(state(&read_status(&run.0, &no_gh, &|p| p.as_i64() == Some(222)).unwrap()), (true, false));
    let few = read_status(&run.0, &|_| Err("gh 로그인 필요".into()), &nobody).unwrap();
    assert!(few["issuesError"].as_str().unwrap().contains("gh 로그인 필요"));
}

#[test]
fn knows_every_harness_state_and_the_decision_label() {
    use crate::port::protocol::{DECISION_LABEL, STATES};
    let renderer = std::fs::read_to_string(format!("{}/app/renderer/app.js", repo())).unwrap();
    let start = renderer.find("const LABEL_CLASS = {").expect("LABEL_CLASS");
    let classes = &renderer[start..start + renderer[start..].find('}').unwrap()];
    for label in STATES.iter().chain([&DECISION_LABEL]) {
        assert!(STATE_LABELS.contains(label), "{label}: status.rs");
        assert!(classes.contains(&format!("{label}:")), "{label}: 설정 화면 색");
    }
}
