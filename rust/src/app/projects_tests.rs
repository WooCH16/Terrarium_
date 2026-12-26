//! 모든 프로젝트 화면의 상태 판정.
use super::*;
use crate::app::testing::Temp;
use crate::port::sys;

const LIVE: i64 = 777;
fn alive(pid: &Value) -> bool {
    pid.as_i64() == Some(LIVE)
}
fn read(run: &Temp) -> Value {
    read_project(&run.0, &alive, sys::now_ms())
}
fn project() -> Temp {
    let run = Temp::new("project");
    run.write("harness.json", r#"{"designatedRepo":"o/r","projectName":"memo"}"#);
    run
}
/// h<n>. running이면 살아 있는 pid로 끝나지 않은 하달, 아니면 끝난 하달
fn handoff(run: &Temp, n: u32, running: bool, issues: &[u32], workers: &[Value], extra: Value) {
    let d = format!("handoffs/h{n}");
    let end = if running { Value::Null } else { json!("2026-12-26T01:30:00Z") };
    run.write(&format!("{d}/session.json"), json!({ "mode": "work", "issues": issues, "pid": if running { LIVE } else { 1 }, "startedAt": "2026-12-26T01:00:00Z", "endedAt": end }).to_string());
    let mut dispatch = json!({ "team": "dev", "mode": "work", "requested": issues, "live": issues, "excluded": [], "startedAt": "2026-12-26T01:00:00Z", "endedAt": end, "sessionOk": if running { Value::Null } else { json!(true) } });
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        dispatch[k] = v;
    }
    run.write(&format!("{d}/dispatch.json"), dispatch.to_string());
    let lines: Vec<String> = workers.iter().map(Value::to_string).collect();
    run.write(&format!("{d}/workers.jsonl"), lines.join("\n") + "\n");
}
fn start(issue: u32, model: &str) -> Value {
    json!({ "event": "start", "issue": issue, "model": model })
}
fn end(issue: u32, status: &str) -> Value {
    json!({ "event": "end", "issue": issue, "status": status, "attempts": 1 })
}
fn issues(p: &Value) -> Value {
    json!(p["issues"].as_array().unwrap().iter().map(|i| json!([i["number"], i["state"]])).collect::<Vec<_>>())
}

#[test]
fn a_folder_without_handoffs_waits() {
    let run = project();
    let p = read(&run);
    assert_eq!((&p["state"], &p["path"], &p["project"]), (&json!("wait"), &json!(run.0), &json!("memo")));
    assert_eq!((issues(&p), &p["handoffs"]), (json!([]), &json!([])));
}

#[test]
fn a_running_handoff_shows_each_issue() {
    let run = project();
    handoff(&run, 1, true, &[21, 22, 23], &[start(21, "claude"), end(21, "완료"), start(22, "muse")], json!({}));
    let p = read(&run);
    assert_eq!(p["state"], "run");
    assert_eq!(issues(&p), json!([[21, "done"], [22, "doing"], [23, "next"]]));
    let h = &p["handoffs"][0];
    assert_eq!((&h["name"], &h["team"], &h["state"]), (&json!("h1"), &json!("개발"), &json!("run")));
    assert_eq!(h["workers"], json!([{ "issue": 21, "model": "claude", "state": "done" }, { "issue": 22, "model": "muse", "state": "doing" }]));
}

#[test]
fn a_question_left_after_the_session_needs_the_user_but_not_while_the_operator_works() {
    let run = project();
    let workers = [start(12, "claude"), end(12, "결정필요")];
    handoff(&run, 1, true, &[12], &workers, json!({}));
    assert_eq!((read(&run)["state"].clone(), issues(&read(&run))), (json!("run"), json!([[12, "doing"]])), "도는 오퍼레이터가 먼저 답을 찾는다");
    handoff(&run, 1, false, &[12], &workers, json!({}));
    assert_eq!((read(&run)["state"].clone(), issues(&read(&run))), (json!("ask"), json!([[12, "ask"]])));
}

#[test]
fn the_reason_a_handoff_stopped_is_kept() {
    let run = project();
    let of = |run: &Temp| (read(run)["state"].clone(), read(run)["handoffs"][0]["trouble"].clone(), issues(&read(run)));
    handoff(&run, 1, false, &[7], &[start(7, "claude"), end(7, "막힘")], json!({}));
    assert_eq!(of(&run), (json!("stop"), json!("worker"), json!([[7, "stuck"]])));
    handoff(&run, 1, false, &[7], &[start(7, "claude")], json!({ "sessionOk": false }));
    assert_eq!(of(&run), (json!("stop"), json!("failed"), json!([[7, "hold"]])));
    run.write("handoffs/h1/session.json", json!({ "mode": "work", "issues": [7], "pid": 1 }).to_string());
    run.write("handoffs/h1/dispatch.json", json!({ "team": "dev", "requested": [7] }).to_string());
    assert_eq!(of(&run), (json!("stop"), json!("died"), json!([[7, "hold"]])), "끝을 적지 못하고 죽음");
    run.write("handoffs/h1/stopped.json", "{}");
    assert_eq!(of(&run), (json!("stop"), json!("stopped"), json!([[7, "hold"]])), "사용자가 멈춤");
}

#[test]
fn a_handoff_on_another_computer_is_not_called_dead_when_only_the_link_died() {
    let run = project();
    run.write("handoffs/h1/session.json", json!({ "mode": "work", "issues": [7], "pid": 1 }).to_string());
    run.write("handoffs/h1/dispatch.json", json!({ "team": "dev", "requested": [7] }).to_string());
    let record = |state: &str| json!({ "state": state, "issues": ["7"], "startedAt": sys::iso_from_ms(sys::now_ms()) }).to_string();
    run.write("handoffs/h1/remote.json", record("running"));
    assert_eq!(read(&run)["handoffs"][0]["trouble"], "unreceived", "그 컴퓨터에서는 돌고 있을 수 있다");
    run.write("handoffs/h1/remote.json", record("done"));
    assert_eq!(read(&run)["handoffs"][0]["trouble"], "died");
}

#[test]
fn a_redone_issue_forgets_its_old_failure_and_running_handoffs_stay() {
    let run = project();
    handoff(&run, 1, false, &[1], &[start(1, "claude"), end(1, "막힘")], json!({}));
    handoff(&run, 2, false, &[1, 2], &[start(1, "claude"), end(1, "완료"), start(2, "claude"), end(2, "완료")], json!({}));
    let p = read(&run);
    assert_eq!((&p["state"], p["handoffs"].as_array().unwrap().len()), (&json!("wait"), 1), "다시 해서 끝낸 이슈의 옛 실패는 보이지 않는다");
    assert_eq!(issues(&p), json!([[1, "done"], [2, "done"]]));
    // 도는 h2 뒤에 h3이 멈췄다: 둘 다 보이고 사용자가 볼 것이 먼저다
    handoff(&run, 2, true, &[5], &[start(5, "claude")], json!({}));
    handoff(&run, 3, false, &[6], &[start(6, "claude"), end(6, "막힘")], json!({}));
    let p = read(&run);
    let names: Vec<&str> = p["handoffs"].as_array().unwrap().iter().filter_map(|h| h["name"].as_str()).collect();
    assert_eq!((&p["state"], names), (&json!("stop"), vec!["h3", "h2", "h1"]), "h2가 바뀌어 1번을 다시 맡은 하달이 없다");
    assert_eq!(issues(&p), json!([[1, "stuck"], [5, "doing"], [6, "stuck"]]));
}

#[test]
fn an_unfinished_issue_stays_until_a_newer_handoff_takes_it() {
    let run = project();
    let names = |p: &Value| json!(p["handoffs"].as_array().unwrap().iter().map(|h| h["name"].clone()).collect::<Vec<_>>());
    handoff(&run, 1, false, &[5, 8], &[start(5, "claude"), end(5, "막힘"), start(8, "claude"), end(8, "결정필요")], json!({}));
    for running in [true, false] {
        handoff(&run, 2, running, &[6], &[start(6, "claude"), end(6, "완료")], json!({ "team": "design" }));
        let p = read(&run);
        assert_eq!((&p["state"], names(&p)), (&json!("ask"), json!(["h2", "h1"])), "뒤의 하달이 돌거나 끝나도 앞의 막힌 이슈를 숨기지 않는다");
        assert_eq!(issues(&p), json!([[5, "stuck"], [6, "done"], [8, "ask"]]));
    }
    // 8번을 다시 맡기면 앞 하달에는 5번만 남는다
    handoff(&run, 3, false, &[8], &[start(8, "claude"), end(8, "완료")], json!({}));
    let p = read(&run);
    assert_eq!((&p["state"], names(&p), issues(&p)), (&json!("stop"), json!(["h3", "h1"]), json!([[5, "stuck"], [8, "done"]])));
    assert_eq!(p["handoffs"][1]["workers"].as_array().unwrap().len(), 1, "다시 맡긴 이슈의 옛 워커는 뺀다");
    handoff(&run, 4, false, &[5], &[start(5, "claude"), end(5, "완료")], json!({}));
    assert_eq!((read(&run)["state"].clone(), names(&read(&run))), (json!("wait"), json!(["h4"])));
}

#[test]
fn research_has_no_workers_and_excluded_issues_are_left_out() {
    let run = project();
    handoff(&run, 1, false, &[30, 31], &[], json!({ "mode": "research", "team": null, "live": [30], "excluded": [{ "issue": 31, "reason": "닫힘" }] }));
    run.write("handoffs/h1/session.json", json!({ "mode": "research", "issues": [30], "pid": 1, "endedAt": "2026-12-26T01:30:00Z" }).to_string());
    let p = read(&run);
    assert_eq!((&p["state"], issues(&p), &p["handoffs"][0]["team"]), (&json!("wait"), json!([[30, "done"]]), &json!("조사")));
}

#[test]
fn a_handoff_that_is_just_starting_is_working_and_an_old_one_that_never_started_is_not() {
    let run = project();
    run.write("handoffs/h1/dispatch.json", json!({ "team": "design", "requested": [4], "live": [4] }).to_string());
    assert_eq!((read(&run)["state"].clone(), issues(&read(&run))), (json!("run"), json!([[4, "next"]])));
    let later = read_project(&run.0, &alive, sys::now_ms() + 10 * 60 * 1000);
    assert_eq!((&later["state"], &later["handoffs"][0]["trouble"]), (&json!("stop"), &json!("died")));
}

#[test]
fn titles_are_read_for_the_shown_issues_only_however_old_they_are() {
    let run = project();
    let calls = std::cell::RefCell::new(Vec::new());
    let answer = |args: &[String]| {
        calls.borrow_mut().push(args.to_vec());
        Ok(json!({ "data": { "repository": { "i53": { "title": "옛 이슈" }, "i74": null } } }).to_string())
    };
    assert_eq!(read_titles(&run.0, &[json!(53), json!(74), json!("x) { evil"), json!(-1)], &answer).unwrap(), json!([{ "number": 53, "title": "옛 이슈" }]));
    let query = calls.borrow()[0].last().unwrap().clone();
    assert_eq!((calls.borrow().len(), &calls.borrow()[0][..2]), (1, &["api".to_string(), "graphql".to_string()][..]), "GitHub는 한 번만 부른다");
    assert!(query.contains("owner: \"o\", name: \"r\"") && query.contains("i53: issueOrPullRequest(number: 53)") && !query.contains("evil") && !query.contains("-1"), "{query}");
    assert_eq!(read_titles(&run.0, &[], &answer).unwrap(), json!([]));
    assert_eq!(calls.borrow().len(), 1, "번호가 없으면 부르지 않는다");
    assert_eq!(read_titles(&run.0, &[json!(1)], &|_| Err("로그인 필요".into())), Err("로그인 필요".into()));
    run.write("harness.json", r#"{"designatedRepo":"o/r\") evil"}"#);
    assert!(read_titles(&run.0, &[json!(1)], &answer).is_err(), "저장소 이름이 이상하면 부르지 않는다");
    assert_eq!(calls.borrow().len(), 1);
}

#[test]
fn a_broken_settings_file_still_gives_a_card() {
    let run = project();
    run.write("harness.json", "{ 깨짐");
    assert_eq!(read(&run)["state"], "wait");
}