//! app/test/flow.test.mjs를 옮긴 것. 기록은 하네스의 기록 함수(write_dispatch, log_worker)로 쓴다: 기록 모양이 바뀌면 여기서 걸린다.
use super::*;
use crate::app::testing::Temp;
use crate::port::cmd::run_operator::write_dispatch;
use crate::port::cmd::run_worker::log_worker;
use crate::port::sys::iso_from_ms;
use std::cell::RefCell;
use std::io::Write;

/// 2026-11-24T01:00:00Z
const T0: f64 = 1_795_482_000_000.0;

fn merged(mut base: Value, over: Value) -> Value {
    for (k, v) in over.as_object().cloned().unwrap_or_default() {
        base[k] = v;
    }
    base
}

struct Run {
    dir: Temp,
    t: f64,
    alive: RefCell<Vec<i64>>,
    cache: LineCache,
    f: FlowTracker,
    events: Vec<Value>,
}

impl Run {
    fn new(alive: &[i64]) -> Run {
        let dir = Temp::new("flow");
        std::fs::create_dir_all(dir.path("handoffs")).unwrap();
        dir.write("harness.json", r#"{"designatedRepo":"o/r"}"#);
        Run { dir, t: T0, alive: RefCell::new(alive.to_vec()), cache: LineCache::default(), f: FlowTracker::new(Some(5000.0), None), events: Vec::new() }
    }
    fn iso(&self) -> String {
        iso_from_ms(self.t as i64)
    }
    fn append(&self, file: &str, text: &str) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.path(file)).unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }
    fn guard(&self, row: Value) {
        let base = json!({ "time": self.iso(), "agent_type": null, "allow": true, "reason": "허용", "summary": "" });
        self.append("guard.log", &format!("{}\n", merged(base, row)));
    }
    fn advice(&self, verdict: &str) {
        self.append("advice-log.jsonl", &format!("{}\n", json!({ "time": self.iso(), "adviceId": "a1", "verdict": verdict })));
    }
    fn dispatch(&self, h: &str, data: Value) {
        std::fs::create_dir_all(self.dir.path(&format!("handoffs/{h}"))).unwrap();
        let base = json!({ "mode": "work", "excluded": [], "base": null, "startedAt": self.iso(), "endedAt": null, "sessionOk": null, "rows": null });
        write_dispatch(&self.dir.0, h, &merged(base, data));
    }
    fn session(&self, h: &str, data: Value) {
        let base = json!({ "mode": "work", "pids": [], "startedAt": self.iso() });
        self.dir.write(&format!("handoffs/{h}/session.json"), merged(base, data).to_string());
    }
    fn worker(&self, h: &str, entry: Value) {
        log_worker(&self.dir.0, h, entry);
    }
    fn snapshot(&mut self, skip: Option<&HashSet<String>>) -> Snapshot {
        let alive = &self.alive;
        self.cache.snapshot(&self.dir.0, &|p| p.as_i64().is_some_and(|p| alive.borrow().contains(&p)), skip)
    }
    fn drain(&mut self) {
        self.events.extend(self.f.take());
    }
    fn reset(&mut self) {
        let s = self.snapshot(None);
        self.f.set_now(self.t);
        self.f.reset(s);
        self.drain();
    }
    fn tick(&mut self) {
        let s = self.snapshot(None);
        self.f.set_now(self.t);
        self.f.update(s);
        self.drain();
    }
    fn line(&mut self, text: &str) {
        self.f.set_now(self.t);
        self.f.user_line(text);
        self.drain();
    }
    fn of(&self, kind: &str) -> Vec<&Value> {
        self.events.iter().filter(|e| e["type"] == kind).collect()
    }
    fn spawned(&self) -> Vec<Value> {
        self.of("session.spawned").iter().map(|e| e["session"].clone()).collect()
    }
    fn spawned_ids(&self) -> Vec<String> {
        ids(&self.spawned())
    }
    fn status_of(&self, id: &str) -> String {
        self.of("session.status").iter().rev().find(|e| e["id"] == id).map(|e| e["status"].as_str().unwrap_or("").to_string()).unwrap_or_default()
    }
    fn removed(&self) -> Vec<String> {
        self.of("session.removed").iter().map(|e| e["id"].as_str().unwrap_or("").to_string()).collect()
    }
}

fn ids(sessions: &[Value]) -> Vec<String> {
    sessions.iter().map(|s| s["id"].as_str().unwrap_or("").to_string()).collect()
}

#[test]
fn a_worker_left_asking_when_its_operator_ends_is_an_error() {
    let mut r = Run::new(&[42]);
    r.reset();
    r.line("하달해줘");
    r.dispatch("h1", json!({ "team": "dev", "requested": [11], "live": [11] }));
    r.session("h1", json!({ "pid": 42, "issues": [11] }));
    let start = json!({ "event": "start", "issue": 11, "model": "claude" });
    let asked = json!({ "event": "end", "issue": 11, "status": "결정필요", "attempts": 1, "model": "claude" });
    r.worker("h1", start.clone());
    r.worker("h1", asked.clone());
    r.tick();
    assert_eq!(r.status_of("wk-h1-11"), "WORKING", "오퍼레이터가 답하는 동안");
    r.worker("h1", start);
    r.worker("h1", asked);
    r.tick();
    assert_eq!(r.spawned_ids().iter().filter(|id| *id == "wk-h1-11").count(), 1, "이어 하기의 두 번째 start로 카드가 둘이 되지 않는다");
    r.alive.borrow_mut().clear();
    let now = r.iso();
    r.session("h1", json!({ "pid": 42, "issues": [11], "endedAt": now }));
    r.dispatch("h1", json!({ "team": "dev", "requested": [11], "live": [11], "endedAt": now, "sessionOk": true }));
    r.tick();
    assert_eq!(r.status_of("wk-h1-11"), "ERROR", "일하는 중으로 남지 않는다");
}

#[test]
fn only_the_dispatched_operator_and_issue_workers_appear() {
    let mut r = Run::new(&[42]);
    r.reset();
    r.line("정렬 기능 만들어줘");
    assert_eq!(r.events[0]["type"], "run.started");
    assert_eq!(r.events[0]["text"], "정렬 기능 만들어줘");

    r.guard(json!({ "tool_name": "Agent", "summary": "작업 나누기 조언" }));
    r.tick();
    r.guard(json!({ "agent_type": "advisor", "tool_name": "Bash", "summary": "node h/operator/run-reviewer.mjs --advice r/reviewer-inbox/a.md --advice-id a1" }));
    r.tick();
    assert_eq!(r.status_of("adv-1"), "REVIEWING", "Jev 조언 판정을 받는 동안");
    r.advice("허용");
    r.guard(json!({ "tool_name": "Bash", "summary": "node h/operator/run-operator.mjs --issues 11,12" }));
    // 하달 직후: live는 아직 null. 창의 할 일에는 요청된 이슈가 보여야 한다
    r.dispatch("h1", json!({ "team": "dev", "requested": [11, 12], "live": null }));
    r.tick();
    let task = r.spawned().iter().find(|s| s["id"] == "op-h1").map(|s| s["task"].as_str().unwrap_or("").to_string()).unwrap_or_default();
    assert!(task.contains("#11, #12"), "{task}");
    r.dispatch("h1", json!({ "team": "dev", "requested": [11, 12], "live": [11, 12] }));
    r.session("h1", json!({ "pid": 42, "issues": [11, 12] }));
    r.tick();
    assert_eq!(r.status_of("adv-1"), "DONE", "코디네이터가 다른 도구를 쓰면 어드바이저는 돌아온 것");
    assert_eq!(r.status_of("op-h1"), "WORKING");
    r.worker("h1", json!({ "event": "start", "issue": 11, "model": "claude" }));
    r.worker("h1", json!({ "event": "start", "issue": 12, "model": "gemini" }));
    r.tick();
    assert_eq!(r.f.status(), "DELEGATING");
    assert_eq!(r.f.busy_count(), 4, "오퍼레이터 1 + 워커 2 + 일하는 코디네이터 1");
    // 코디네이터가 하달을 백그라운드로 기다리며 차례를 끝내 조용해도(결정 8-80) 도는 하달은 끝난 것으로 보지 않는다
    r.t += 60_000.0;
    r.tick();
    assert_eq!((r.f.status(), r.f.busy_count()), ("DELEGATING", 4));
    r.worker("h1", json!({ "event": "end", "issue": 11, "status": "완료", "attempts": 1, "model": "claude" }));
    r.worker("h1", json!({ "event": "end", "issue": 12, "status": "결정필요", "attempts": 1, "model": "gemini" }));
    r.tick();
    assert_eq!(r.status_of("wk-h1-12"), "WORKING", "워커가 물으면 답할 때까지 일하는 중");
    r.worker("h1", json!({ "event": "end", "issue": 12, "status": "막힘", "attempts": 3, "model": "gemini" }));
    let now = r.iso();
    r.session("h1", json!({ "pid": 42, "issues": [11, 12], "endedAt": now }));
    r.dispatch("h1", json!({ "team": "dev", "requested": [11, 12], "live": [11, 12], "endedAt": now, "sessionOk": true }));
    r.dispatch("h2", json!({ "team": "tester", "requested": [13], "live": [], "excluded": [{ "issue": 13, "reason": "대기" }], "endedAt": now }));
    r.tick();
    let s = r.spawned();
    let shape: Vec<Value> = s.iter().map(|x| json!([x["id"], x["role"], x["parentId"]])).collect();
    assert_eq!(json!(shape), json!([["adv-1", "advisor", null], ["op-h1", "operator", null], ["wk-h1-11", "worker", "op-h1"], ["wk-h1-12", "worker", "op-h1"], ["op-h2", "operator", null]]));
    assert_eq!(s[1]["label"], "개발 Operator", "오퍼레이터 이름은 맡은 팀");
    assert_eq!(s[4]["label"], "테스터 Operator");
    assert_eq!(s[1]["handoff"], "h1");
    assert_eq!([&s[2]["model"], &s[3]["model"]], ["claude", "gemini"], "모델은 하네스 기록 그대로");
    assert_eq!(["wk-h1-11", "wk-h1-12", "op-h1", "op-h2"].map(|id| r.status_of(id)), ["DONE", "ERROR", "DONE", "DONE"]);
    let last = r.of("session.output").iter().rev().find(|e| e["id"] == "op-h2").map(|e| e["text"].as_str().unwrap_or("").to_string()).unwrap_or_default();
    assert!(last.contains("워커 없이"), "{last}");
    // 코디네이터가 잠잠해지면 실행이 끝난다(한 번만 알린다)
    r.t += 6000.0;
    r.tick();
    r.tick();
    assert_eq!(r.f.status(), "DONE");
    assert_eq!(r.of("run.finished").len(), 1);
    assert_eq!(r.f.busy_count(), 0);
    let mut removed = r.removed();
    removed.sort();
    assert_eq!(removed, ["adv-1", "op-h2", "wk-h1-11"], "오류 워커(#12)와 그 오퍼레이터는 남는다");
    // Jev 불빛: 조언 판정 동안 어드바이저 쪽, 워커 라우팅 때 오퍼레이터 쪽
    let jev: Vec<String> = r.of("jev.active").iter().map(|e| {
        let ms = e["ms"].as_f64().filter(|m| *m != 0.0).map(|m| format!(":{m}")).unwrap_or_default();
        format!("{}:{}{ms}", e["side"].as_str().unwrap_or(""), e["on"])
    }).collect();
    assert_eq!(jev[..2], ["adv:true", "adv:false"]);
    assert!(jev.iter().any(|j| j == "ops:true:2500"), "{jev:?}");
    let run_id = &r.events[0]["runId"];
    assert!(r.events.iter().all(|e| &e["runId"] == run_id), "한 실행의 이벤트는 같은 runId");
}

#[test]
fn finished_handoffs_are_not_redrawn_running_ones_continue() {
    let mut r = Run::new(&[8]);
    let t0 = r.iso();
    r.dispatch("h1", json!({ "team": "dev", "requested": [1], "live": [1], "endedAt": t0 }));
    r.session("h1", json!({ "pid": 7, "issues": [1], "endedAt": t0 }));
    r.worker("h1", json!({ "event": "start", "issue": 1, "model": "claude" }));
    r.dispatch("h2", json!({ "team": "sec", "requested": [2], "live": [2] }));
    r.session("h2", json!({ "pid": 8, "issues": [2] }));
    r.guard(json!({ "tool_name": "Agent" }));
    r.reset();
    r.tick();
    assert_eq!(r.spawned_ids(), ["op-h2"], "끝난 h1과 앞서 끝난 어드바이저는 없다");
    assert_eq!(r.events[0]["type"], "run.started", "사용자가 치지 않아도 새 세션이 생기면 실행을 연다");
}

#[test]
fn a_turn_without_subsessions_goes_quiet_and_a_new_line_keeps_the_screen() {
    let mut r = Run::new(&[5]);
    r.reset();
    r.line("지금 상태 알려줘");
    r.guard(json!({ "tool_name": "Read", "summary": "harness.json" }));
    r.tick();
    assert_eq!(r.f.status(), "THINKING");
    r.t += 6000.0;
    r.tick();
    assert_eq!(r.f.status(), "READY");
    assert!(r.spawned().is_empty());
    // 하달이 도는 중에 사용자가 답을 치면 같은 실행으로 이어 간다
    r.line("하달해줘");
    r.dispatch("h1", json!({ "team": "plan", "requested": [3], "live": [3] }));
    r.session("h1", json!({ "pid": 5, "issues": [3] }));
    r.tick();
    let runs = r.of("run.started").len();
    r.line("응 계속");
    r.tick();
    assert_eq!(runs, 1, "대기 상태에서 친 새 지시도 새 실행을 열지 않는다");
    assert_eq!(r.of("run.started").len(), runs);
    assert!(r.of("coordinator.log").iter().any(|e| e["text"] == "❯ 응 계속"));
}

#[test]
fn stopped_and_cut_off_handoffs_are_errors_and_parallel_advisors_end_together() {
    let mut r = Run::new(&[]);
    r.reset();
    r.line("두 갈래 조언 받아줘");
    r.guard(json!({ "tool_name": "Agent", "summary": "A" }));
    r.guard(json!({ "tool_name": "Agent", "summary": "B" }));
    r.guard(json!({ "agent_type": "advisor", "tool_name": "Read", "summary": "x/a.md" }));
    r.tick();
    assert_eq!(["adv-1", "adv-2"].map(|id| r.status_of(id)), ["WORKING", "WORKING"]);
    r.guard(json!({ "tool_name": "Read", "summary": "y" }));
    r.dispatch("h1", json!({ "team": "dev", "requested": [1], "live": [1] }));
    r.session("h1", json!({ "pid": 99, "issues": [1] })); // 프로세스가 없다: 끊김
    r.dispatch("h2", json!({ "team": "tester", "requested": [2], "live": [2] }));
    let t0 = r.iso();
    r.session("h2", json!({ "pid": 98, "issues": [2], "endedAt": t0, "stoppedAt": t0 }));
    r.dir.write("handoffs/h2/stopped.json", "{}");
    r.tick();
    assert_eq!(["adv-1", "adv-2", "op-h1", "op-h2"].map(|id| r.status_of(id)), ["DONE", "DONE", "ERROR", "ERROR"]);
    // 다시 읽은 화면에는 지금 세션과 상태를 그대로 다시 보낸다
    let before = r.events.len();
    r.f.set_now(r.t);
    r.f.replay();
    r.drain();
    let again = r.events.split_off(before);
    assert_eq!(again[0]["type"], "run.started");
    let spawned: Vec<Value> = again.iter().filter(|e| e["type"] == "session.spawned").map(|e| e["session"].clone()).collect();
    assert_eq!(ids(&spawned), ["adv-1", "adv-2", "op-h1", "op-h2"]);
}

#[test]
fn a_worker_without_an_end_line_is_an_error_once_its_handoff_was_stopped_or_cut_off() {
    let mut r = Run::new(&[11, 12]);
    r.reset();
    r.line("둘 하달해줘");
    for (h, pid, issue) in [("h1", 11, 1), ("h2", 12, 2)] {
        r.dispatch(h, json!({ "team": "dev", "requested": [issue], "live": [issue] }));
        r.session(h, json!({ "pid": pid, "issues": [issue] }));
        r.worker(h, json!({ "event": "start", "issue": issue, "model": "claude" }));
    }
    r.tick();
    assert_eq!(["wk-h1-1", "wk-h2-2"].map(|id| r.status_of(id)), ["WORKING", "WORKING"]);
    // 중단 표시는 프로세스를 끝내기 전에 쓴다: 아직 살아 있으면 일하는 중이다
    r.dir.write("handoffs/h1/stopped.json", "{}");
    r.tick();
    assert_eq!(r.status_of("wk-h1-1"), "WORKING", "아직 끝나지 않은 동안");
    r.alive.borrow_mut().clear();
    r.tick();
    assert_eq!(["op-h1", "wk-h1-1", "op-h2", "wk-h2-2"].map(|id| r.status_of(id)), ["ERROR"; 4]);
    let log: Vec<String> = r.of("coordinator.log").iter().map(|e| js_str(e.get("text"))).collect();
    assert!(log.iter().any(|t| t == "✗ Worker #1 멈춤") && log.iter().any(|t| t == "✗ Worker #2 끊김"), "{log:?}");
}

#[test]
fn a_passed_advisor_disappears_and_a_new_call_makes_a_new_one() {
    let mut r = Run::new(&[]);
    r.reset();
    r.line("조언 받고 리뷰해줘");
    r.guard(json!({ "tool_name": "Agent", "summary": "첫 조언" }));
    r.guard(json!({ "agent_type": "advisor", "tool_name": "Bash", "summary": "node h/operator/run-reviewer.mjs --advice a.md --advice-id a1" }));
    r.tick();
    assert_eq!(r.status_of("adv-1"), "REVIEWING");
    r.advice("허용");
    r.tick();
    assert_eq!(r.status_of("adv-1"), "DONE", "조언이 통과하면 끝");
    r.t += 4000.0;
    r.tick();
    assert!(r.removed().is_empty(), "잠깐은 ✓를 보인다");
    r.t += 2000.0;
    r.tick();
    assert_eq!(r.removed(), ["adv-1"]);
    r.guard(json!({ "tool_name": "Agent", "summary": "두 번째 조언" }));
    r.tick();
    assert_eq!(r.spawned_ids(), ["adv-1", "adv-2"], "다시 부르면 새 어드바이저가 뜬다");
    r.guard(json!({ "tool_name": "Bash", "summary": "node h/operator/run-reviewer.mjs --issue 7" }));
    r.tick();
    let jev = |r: &Run| r.of("jev.active").iter().filter(|e| e["side"] == "ops").map(|e| e["on"] == true).collect::<Vec<_>>();
    assert_eq!(jev(&r), [true], "리뷰어 판정 중");
    r.guard(json!({ "tool_name": "Bash", "summary": "git status" }));
    r.tick();
    assert_eq!(jev(&r), [true, false], "코디네이터가 다음 도구를 쓰면 판정은 끝");
}

#[test]
fn a_new_order_keeps_what_is_left_and_adds_only_new_sessions() {
    let mut r = Run::new(&[]);
    r.reset();
    r.line("첫 지시");
    r.guard(json!({ "tool_name": "Agent", "summary": "조언" }));
    r.guard(json!({ "tool_name": "Bash", "summary": "node h/operator/run-operator.mjs --issues 1" }));
    let now = r.iso();
    r.dispatch("h1", json!({ "team": "dev", "requested": [1], "live": [1], "endedAt": now, "sessionOk": true }));
    r.worker("h1", json!({ "event": "start", "issue": 1, "model": "claude" }));
    r.worker("h1", json!({ "event": "end", "issue": 1, "status": "막힘", "attempts": 3, "model": "claude" }));
    r.tick();
    r.t += 6000.0;
    r.tick();
    assert_eq!(r.f.status(), "DONE");
    assert_eq!(r.removed(), ["adv-1"], "오류 워커와 그 오퍼레이터는 남는다");
    let n = r.events.len();
    r.line("두 번째 지시");
    r.guard(json!({ "tool_name": "Agent", "summary": "두 번째 조언" }));
    r.tick();
    let after = r.events[n..].to_vec();
    assert!(!after.iter().any(|e| e["type"] == "run.started" || e["type"] == "session.removed"), "화면을 비우지도, 남은 창을 빼지도 않는다");
    let spawned: Vec<Value> = after.iter().filter(|e| e["type"] == "session.spawned").map(|e| e["session"].clone()).collect();
    assert_eq!(ids(&spawned), ["adv-2"], "새 세션만 더한다");
    assert_eq!(r.f.status(), "DELEGATING");
    assert!(["op-h1", "wk-h1-1"].iter().all(|id| r.f.sessions.iter().any(|s| s.id == *id)), "앞 차례의 오류 창은 그대로");
    // 이번 차례의 끝 판정은 이번 차례 세션만 센다
    r.guard(json!({ "tool_name": "Read", "summary": "x" }));
    r.tick();
    r.t += 6000.0;
    r.tick();
    let finals: Vec<&str> = r.events[n..].iter().filter(|e| e["type"] == "coordinator.log").filter_map(|e| e["text"].as_str()).collect();
    assert!(finals.contains(&"✓ 모든 하위 세션 완료"), "{finals:?}");
}

#[test]
fn a_half_written_line_is_counted_once_it_is_complete() {
    let mut r = Run::new(&[]);
    r.reset();
    r.line("조언 받아줘");
    let row = json!({ "time": r.iso(), "agent_type": null, "allow": true, "reason": "허용", "tool_name": "Agent", "summary": "반쪽 줄 시험" }).to_string();
    let cut = row.char_indices().nth(30).map(|(i, _)| i).unwrap();
    r.append("guard.log", &row[..cut]); // 하네스가 쓰는 도중
    r.tick();
    assert!(r.spawned().is_empty());
    r.append("guard.log", &format!("{}\n", &row[cut..])); // 다 씀
    r.tick();
    assert_eq!(r.spawned_ids(), ["adv-1"], "완성된 줄을 건너뛰지 않는다");
    r.append("guard.log", "{깨진 줄}\n");
    r.append("guard.log", &format!("{}\n", json!({ "time": r.iso(), "agent_type": null, "allow": true, "tool_name": "Agent", "summary": "둘째" })));
    let snap = r.snapshot(None);
    assert_eq!(snap.guard.len(), 3, "깨진 줄도 자리는 센다");
    assert_eq!(snap.guard[1], Value::Null);
    r.f.set_now(r.t);
    r.f.update(snap);
    r.drain();
    assert_eq!(r.spawned_ids(), ["adv-1", "adv-2"]);
    // 파일을 새로 쓰면(줄어듦) 처음부터 다시 읽는다
    r.dir.write("guard.log", format!("{row}\n"));
    assert_eq!(r.snapshot(None).guard.len(), 1);
}

#[test]
fn a_skipped_handoff_keeps_only_its_name() {
    let mut r = Run::new(&[]);
    let t0 = r.iso();
    r.dispatch("h1", json!({ "team": "dev", "requested": [1], "live": [1], "endedAt": t0, "sessionOk": true }));
    r.dispatch("h2", json!({ "team": "sec", "requested": [2], "live": [2] }));
    let skip: HashSet<String> = ["h1".to_string()].into();
    let seen: Vec<Value> = r.snapshot(Some(&skip)).handoffs.iter().map(|h| json!([h["name"], h["skipped"] == true, h["team"]])).collect();
    assert_eq!(json!(seen), json!([["h2", false, "sec"], ["h1", true, null]]));
    r.reset();
    let done = r.f.done_handoffs().expect("기준점");
    assert!(done.contains("h1") && done.contains("h2"), "앱을 켤 때 끝난(돌지 않는) 하달이 기준점");
}

#[test]
fn windows_are_labelled_with_the_company_that_runs_them() {
    let mut r = Run::new(&[42, 43]);
    r.reset();
    r.line("하달해줘");
    r.guard(json!({ "tool_name": "Agent", "summary": "초안", "model": "opencode-go/kimi-k3" }));
    for (h, pid, model) in [("h1", 42, json!("meta/muse-spark-1.3")), ("h2", 43, Value::Null)] {
        r.dispatch(h, json!({ "team": "dev", "requested": [pid], "live": [pid] }));
        r.session(h, json!({ "pid": pid, "issues": [pid], "model": model }));
    }
    r.tick();
    let of = |id: &str| r.spawned().iter().find(|s| s["id"] == id).map(|s| s["model"].clone());
    assert_eq!((of("adv-1"), of("op-h1"), of("op-h2")), (Some(json!("opencode")), Some(json!("muse")), Some(json!("claude"))));
}
