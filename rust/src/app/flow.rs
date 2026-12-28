//! 실행 폴더의 하네스 기록을 읽어 관제탑 화면 이벤트로 바꾼다. 읽기만 한다. 규칙 설명은 docs/app-screen.md에 있다.
use super::status::{read_handoffs, Alive};
use crate::jsx::{get, js_str, js_trim, truthy, utf16_prefix};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::sync::LazyLock;

pub const QUIET_MS: f64 = 20000.0;
pub const LINGER_MS: f64 = 5000.0;

// 원본의 \s·\d(자바스크립트)
static REVIEW_ISSUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"run-reviewer\.mjs[{0}]+--issue[{0}]+([0-9]+)", crate::port::ask::JS_WS)).expect("regex"));
static REVIEW_ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"run-reviewer\.mjs[{}]+--issue", crate::port::ask::JS_WS)).expect("regex"));
static OPERATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"run-operator\.mjs[{0}]+--issues[{0}]+([0-9,]+)", crate::port::ask::JS_WS)).expect("regex"));
static TRAIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"run-train\.mjs|merge-adapter").expect("regex"));
static CREATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"gh issue create|create-issue").expect("regex"));

pub fn team_name(team: &str) -> Option<&'static str> {
    Some(match team {
        "dev" => "개발",
        "design" => "디자인",
        "tester" => "테스터",
        "plan" => "기획",
        "sec" => "보안",
        _ => return None,
    })
}
pub const TEAM_KEYS: [&str; 5] = ["dev", "design", "tester", "plan", "sec"];

pub fn operator_label(team: Option<&str>, research: bool) -> String {
    match team.filter(|t| !t.is_empty()) {
        Some(t) => format!("{} Operator", team_name(t).unwrap_or(t)),
        None => if research { "조사 Operator".into() } else { "Operator".into() },
    }
}

#[derive(Default, Clone)]
pub struct Snapshot {
    pub guard: Vec<Value>,
    pub advice: Vec<Value>,
    pub handoffs: Vec<Value>,
}

// ---- 기록 읽기 ----
struct Cached {
    birth: Option<std::time::SystemTime>,
    offset: u64,
    lines: Vec<Value>,
}
/// 파일마다 읽은 곳을 기억해 새로 붙은 줄만 읽는다. 깨진 줄은 null로 자리를 센다.
#[derive(Default)]
pub struct LineCache(HashMap<String, Cached>);
fn parse_line(line: &str, out: &mut Vec<Value>) {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if js_trim(line).is_empty() {
        return;
    }
    out.push(serde_json::from_str(line).unwrap_or(Value::Null));
}
impl LineCache {
    pub fn read(&mut self, file: &str) -> Vec<Value> {
        let Ok(meta) = std::fs::metadata(file) else {
            self.0.remove(file);
            return Vec::new();
        };
        let birth = meta.created().ok();
        let size = meta.len();
        let c = self.0.entry(file.to_string()).or_insert(Cached { birth, offset: 0, lines: Vec::new() });
        if size < c.offset || c.birth != birth {
            *c = Cached { birth, offset: 0, lines: Vec::new() };
        }
        let mut tail = Vec::new();
        if size > c.offset {
            let mut buf = Vec::new();
            let read = std::fs::File::open(file).and_then(|mut f| {
                f.seek(SeekFrom::Start(c.offset))?;
                f.take(size - c.offset).read_to_end(&mut buf)
            });
            if read.is_err() {
                return c.lines.clone();
            }
            let end = buf.iter().rposition(|b| *b == b'\n');
            if let Some(end) = end {
                for line in String::from_utf8_lossy(&buf[..end]).split('\n') {
                    parse_line(line, &mut c.lines);
                }
                c.offset += end as u64 + 1;
            }
            tail = buf[end.map_or(0, |e| e + 1)..].to_vec();
        }
        let mut out = c.lines.clone();
        let tail = String::from_utf8_lossy(&tail);
        if !js_trim(&tail).is_empty() {
            if let Ok(v) = serde_json::from_str(&tail) {
                out.push(v);
            }
        }
        out
    }

    pub fn snapshot(&mut self, run: &str, alive: Alive, skip: Option<&HashSet<String>>) -> Snapshot {
        let guard = self.read(&format!("{run}/guard.log"));
        let advice = self.read(&format!("{run}/advice-log.jsonl"));
        let handoffs = if std::path::Path::new(&format!("{run}/handoffs")).exists() { read_handoffs(run, alive, skip) } else { Vec::new() };
        Snapshot { guard, advice, handoffs }
    }
}

// ---- 글 ----
fn base(p: &str) -> String {
    p.replace('\\', "/").split('/').filter(|s| !s.is_empty()).next_back().unwrap_or("").to_string()
}
fn units(s: &str) -> usize {
    s.encode_utf16().count()
}
fn cut(s: &str, n: usize) -> String {
    if units(s) > n { format!("{}…", utf16_prefix(s, n - 1)) } else { s.to_string() }
}
/// 값 ?? '' 를 글로
fn text_of(v: Option<&Value>) -> String {
    v.filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default()
}
/// 창의 이름표에 쓰는 회사. 모델이 적혀 있지 않으면 Claude다
fn company_of(model: Option<&Value>) -> &'static str {
    model.and_then(Value::as_str).and_then(crate::port::models::pi_upper_company).unwrap_or("claude")
}
fn number_of(name: &str) -> f64 {
    name.get(1..).and_then(|n| n.parse().ok()).unwrap_or(0.0)
}
fn advisor_activity(row: &Value) -> String {
    let s = text_of(get(row, "summary"));
    let tool = get(row, "tool_name").and_then(Value::as_str);
    if tool == Some("Bash") && s.contains("run-reviewer.mjs") && s.contains("--advice") {
        return "Jev 조언 판정 받는 중…".into();
    }
    match tool {
        Some("Write" | "Edit") => format!("제안문 쓰는 중 · {}", cut(&base(&s), 40)),
        Some("Read") => format!("읽는 중 · {}", cut(&base(&s), 40)),
        Some("Glob" | "Grep") => "찾는 중…".into(),
        _ => format!("{} 사용", js_str(get(row, "tool_name"))),
    }
}
fn coordinator_note(row: &Value) -> Option<(String, &'static str)> {
    let s = text_of(get(row, "summary"));
    if let Some(m) = REVIEW_ISSUE.captures(&s) {
        return Some((format!("→ Jev 리뷰어 판정 · 이슈 #{}", &m[1]), "info"));
    }
    if let Some(m) = OPERATOR.captures(&s) {
        let issues = m[1].split(',').map(|n| format!("#{n}")).collect::<Vec<_>>().join(", ");
        return Some((format!("→ 오퍼레이터 하달 · 이슈 {issues}"), "operator"));
    }
    if s.contains("run-research.mjs") {
        return Some(("→ 오퍼레이터 조사 하달".into(), "operator"));
    }
    if TRAIN.is_match(&s) {
        return Some(("→ 합치기(머지 트레인)".into(), "info"));
    }
    CREATE.is_match(&s).then(|| ("→ 이슈 만들기".into(), "info"))
}
/// 멈췄거나 프로세스가 없어진 하달. 이런 하달의 워커는 끝 줄을 남기지 못한다. 중단 표시는 프로세스를 끝내기 전에 쓰므로 running을 먼저 본다.
fn cut_short(h: &Value) -> Option<&'static str> {
    if truthy(get(h, "running")) {
        return None;
    }
    if truthy(get(h, "stopped")) {
        return Some("멈춤");
    }
    truthy(get(h, "orphaned")).then_some("끊김")
}
fn worker_status(w: &Value, h: &Value) -> &'static str {
    if !truthy(get(w, "done")) {
        return if cut_short(h).is_some() { "ERROR" } else { "WORKING" };
    }
    let operator_running = operator_status(h) == "WORKING";
    match get(w, "status").and_then(Value::as_str) {
        Some("결정필요") => if operator_running { "WORKING" } else { "ERROR" },
        Some("완료") => "DONE",
        _ => "ERROR",
    }
}
fn operator_status(h: &Value) -> &'static str {
    let dispatch = get(h, "dispatch");
    if truthy(get(h, "running")) {
        return "WORKING";
    }
    if truthy(get(h, "stopped")) || truthy(get(h, "orphaned")) {
        return "ERROR";
    }
    if truthy(get(h, "endedAt")) || truthy(dispatch.and_then(|d| get(d, "endedAt"))) {
        return if dispatch.and_then(|d| get(d, "sessionOk")) == Some(&Value::Bool(false)) { "ERROR" } else { "DONE" };
    }
    "SPAWNING"
}
fn is_active(status: &str) -> bool {
    matches!(status, "SPAWNING" | "WORKING" | "REVIEWING")
}

struct Session {
    id: String,
    role: &'static str,
    status: &'static str,
    out: String,
    parent: Option<String>,
    done_at: f64,
    info: Value,
}

struct Mark {
    guard: usize,
    advice: usize,
    done: HashSet<String>,
}

pub struct FlowTracker {
    quiet_ms: f64,
    linger_ms: f64,
    /// 지금 시각(ms). 부르기 전에 넣는다.
    now: f64,
    /// 쌓인 화면 이벤트. take()로 꺼낸다.
    events: Vec<Value>,
    seq: u64,
    run_id: Option<String>,
    text: Option<String>,
    mark: Option<Mark>,
    sessions: Vec<Session>,
    gone: HashSet<String>,
    spawned: usize,
    turn_ids: HashSet<String>,
    jev_adv: bool,
    jev_ops: bool,
    advisors: Vec<String>,
    pending: Vec<String>,
    advisor_seen: bool,
    last_coordinator_at: f64,
    status: &'static str,
    finished: bool,
    snapshot: Option<Snapshot>,
}

impl FlowTracker {
    pub fn new(quiet_ms: Option<f64>, linger_ms: Option<f64>) -> FlowTracker {
        FlowTracker {
            quiet_ms: quiet_ms.unwrap_or(QUIET_MS),
            linger_ms: linger_ms.unwrap_or(LINGER_MS),
            now: 0.0,
            events: Vec::new(),
            seq: 0,
            run_id: None,
            text: None,
            mark: None,
            sessions: Vec::new(),
            gone: HashSet::new(),
            spawned: 0,
            turn_ids: HashSet::new(),
            jev_adv: false,
            jev_ops: false,
            advisors: Vec::new(),
            pending: Vec::new(),
            advisor_seen: false,
            last_coordinator_at: 0.0,
            status: "READY",
            finished: false,
            snapshot: None,
        }
    }
    pub fn set_now(&mut self, now: f64) {
        self.now = now;
    }
    pub fn take(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.events)
    }
    pub fn status(&self) -> &'static str {
        self.status
    }
    /// 이미 끝나 다시 읽지 않아도 되는 하달
    pub fn done_handoffs(&self) -> Option<&HashSet<String>> {
        self.mark.as_ref().map(|m| &m.done)
    }

    fn mark_of(snapshot: &Snapshot) -> Mark {
        let done = snapshot.handoffs.iter().filter(|h| !truthy(get(h, "running"))).map(|h| js_str(get(h, "name"))).collect();
        Mark { guard: snapshot.guard.len(), advice: snapshot.advice.len(), done }
    }
    pub fn reset(&mut self, snapshot: Snapshot) {
        self.mark = Some(Self::mark_of(&snapshot));
        self.snapshot = Some(snapshot);
        self.run_id = None;
        self.clear_run();
        self.set_status("READY");
    }
    fn clear_run(&mut self) {
        self.sessions.clear();
        self.gone.clear();
        self.spawned = 0;
        self.turn_ids.clear();
        self.jev_adv = false;
        self.jev_ops = false;
        self.advisors.clear();
        self.pending.clear();
        self.advisor_seen = false;
        self.finished = false;
    }

    fn send(&mut self, kind: &str, payload: Value) {
        let mut ev = Map::new();
        ev.insert("type".into(), json!(kind));
        ev.insert("runId".into(), json!(self.run_id));
        if let Value::Object(p) = payload {
            ev.extend(p);
        }
        self.events.push(Value::Object(ev));
    }
    fn jev_on(&mut self, side: &str, ms: Option<u64>) {
        self.ensure_run();
        if let Some(ms) = ms {
            return self.send("jev.active", json!({ "side": side, "on": true, "ms": ms }));
        }
        let flag = if side == "adv" { &mut self.jev_adv } else { &mut self.jev_ops };
        if *flag {
            return;
        }
        *flag = true;
        self.send("jev.active", json!({ "side": side, "on": true }));
    }
    fn jev_off(&mut self, side: &str) {
        let flag = if side == "adv" { &mut self.jev_adv } else { &mut self.jev_ops };
        if !*flag {
            return;
        }
        *flag = false;
        self.send("jev.active", json!({ "side": side, "on": false }));
    }
    fn log(&mut self, text: &str, tone: &str) {
        self.send("coordinator.log", json!({ "text": text, "tone": tone }));
    }
    fn set_status(&mut self, status: &'static str) {
        if self.status == status {
            return;
        }
        self.status = status;
        if self.run_id.is_some() {
            self.send("coordinator.status", json!({ "status": status }));
        }
    }
    fn active(&self) -> bool {
        self.sessions.iter().any(|s| is_active(s.status))
    }
    /// 진행 중인 세션 수(창을 닫을 때 경고에 쓴다)
    pub fn busy_count(&self) -> usize {
        let subs = self.sessions.iter().filter(|s| is_active(s.status)).count();
        subs + usize::from(self.run_id.is_some() && matches!(self.status, "THINKING" | "DELEGATING"))
    }
    fn start_run(&mut self, text: &str) {
        self.seq += 1;
        self.run_id = Some(format!("run-{}", self.seq));
        self.text = Some(text.to_string());
        self.clear_run();
        self.status = "READY";
        self.send("run.started", json!({ "text": text }));
        if !text.is_empty() {
            self.log(&format!("❯ {text}"), "user");
        }
        self.set_status("THINKING");
    }
    /// 사용자가 코디네이터에 한 줄을 보냈다.
    pub fn user_line(&mut self, text: &str) {
        let t = cut(js_trim(text), 120);
        if t.is_empty() {
            return;
        }
        if self.run_id.is_some() {
            self.text = Some(t.clone());
            self.log(&format!("❯ {t}"), "user");
            self.new_turn();
            if !self.active() {
                self.set_status("THINKING");
            }
            return;
        }
        if let Some(s) = &self.snapshot {
            self.mark = Some(Self::mark_of(s));
        }
        self.start_run(&t);
        self.last_coordinator_at = self.now;
    }
    fn new_turn(&mut self) {
        self.spawned = 0;
        self.turn_ids.clear();
        self.finished = false;
        self.last_coordinator_at = self.now;
    }
    fn ensure_run(&mut self) {
        if self.run_id.is_none() {
            self.start_run("");
        }
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.sessions.iter().position(|s| s.id == id)
    }
    fn spawn(&mut self, id: String, role: &'static str, parent: Option<String>, info: Value, status: Option<&'static str>) {
        self.ensure_run();
        let entry = Session { id: id.clone(), role, status: "SPAWNING", out: String::new(), parent, done_at: 0.0, info: info.clone() };
        match self.find(&id) {
            Some(at) => self.sessions[at] = entry,
            None => self.sessions.push(entry),
        }
        self.spawned += 1;
        self.turn_ids.insert(id.clone());
        self.send("session.spawned", json!({ "session": info }));
        if let Some(status) = status.filter(|s| *s != "SPAWNING") {
            self.set_session(&id, status);
        }
    }
    fn set_session(&mut self, id: &str, status: &'static str) {
        let Some(at) = self.find(id) else { return };
        if self.sessions[at].status == status {
            return;
        }
        let s = &mut self.sessions[at];
        s.status = status;
        s.out.clear();
        s.done_at = if status == "DONE" { self.now } else { 0.0 };
        if status == "DONE" || status == "ERROR" {
            self.last_coordinator_at = self.last_coordinator_at.max(self.now);
        }
        self.send("session.status", json!({ "id": id, "status": status }));
    }
    fn output(&mut self, id: &str, text: &str) {
        let Some(at) = self.find(id) else { return };
        if self.sessions[at].out == text {
            return;
        }
        self.sessions[at].out = text.to_string();
        self.send("session.output", json!({ "id": id, "text": text }));
    }

    /// 새 기록을 읽을 때마다 부른다.
    pub fn update(&mut self, snapshot: Snapshot) {
        if self.mark.is_none() {
            return self.reset(snapshot);
        }
        self.snapshot = Some(snapshot.clone());
        let rows: Vec<Value> = {
            let mark = self.mark.as_mut().expect("기준점");
            if snapshot.guard.len() < mark.guard {
                mark.guard = 0;
            }
            if snapshot.advice.len() < mark.advice {
                mark.advice = 0;
            }
            let rows = snapshot.guard[mark.guard..].to_vec();
            mark.guard = snapshot.guard.len();
            rows
        };
        // ---- guard.log: 코디네이터·어드바이저의 도구 사용 ----
        for row in &rows {
            if !row.is_object() && !row.is_array() {
                continue;
            }
            let t = crate::port::gh_deps::date_parse(get(row, "time")).filter(|t| *t != 0).map(|t| t as f64).unwrap_or(self.now);
            let agent = get(row, "agent_type");
            if agent.and_then(Value::as_str) == Some("advisor") {
                self.advisor_seen = true;
                let activity = advisor_activity(row);
                let reviewing = activity.contains("Jev 조언 판정");
                if reviewing {
                    self.jev_on("adv", None);
                }
                for id in self.pending.clone() {
                    self.set_session(&id, if reviewing { "REVIEWING" } else { "WORKING" });
                    self.output(&id, &activity);
                }
                continue;
            }
            if truthy(agent) {
                continue;
            }
            self.last_coordinator_at = self.last_coordinator_at.max(t);
            self.jev_off("ops");
            let tool = get(row, "tool_name").and_then(Value::as_str);
            let refused = get(row, "allow") == Some(&Value::Bool(false));
            if tool == Some("Agent") || tool == Some("Task") {
                if self.advisor_seen {
                    self.finish_advisors();
                }
                if refused {
                    continue;
                }
                let k = self.advisors.len() + 1;
                let id = format!("adv-{k}");
                let what = js_trim(&text_of(get(row, "summary"))).to_string();
                let task = if what.is_empty() { "조언·제안문 작성".to_string() } else { cut(&what, 90) };
                let info = json!({ "id": id, "role": "advisor", "parentId": null, "label": format!("Advisor {k}"), "model": company_of(get(row, "model")), "task": task });
                self.spawn(id.clone(), "advisor", None, info, None);
                if k == 1 || self.pending.is_empty() {
                    let tail = if what.is_empty() { String::new() } else { format!(" · {}", cut(&what, 50)) };
                    self.log(&format!("→ Advisor 호출{tail}"), "advisor");
                }
                self.advisors.push(id.clone());
                self.pending.push(id);
                self.advisor_seen = false;
                continue;
            }
            if !self.pending.is_empty() {
                self.finish_advisors();
            }
            if let Some((text, tone)) = (!refused).then(|| coordinator_note(row)).flatten() {
                self.ensure_run();
                self.log(&text, tone);
            }
            if !refused && REVIEW_ANY.is_match(&text_of(get(row, "summary"))) {
                self.jev_on("ops", None);
            }
        }

        // ---- advice-log.jsonl: Jev의 조언 판정 ----
        let verdicts: Vec<Value> = {
            let mark = self.mark.as_mut().expect("기준점");
            let v = snapshot.advice[mark.advice.min(snapshot.advice.len())..].to_vec();
            mark.advice = snapshot.advice.len();
            v
        };
        for v in &verdicts {
            if !v.is_object() && !v.is_array() {
                continue;
            }
            self.ensure_run();
            let verdict = get(v, "verdict").filter(|x| !x.is_null()).map(|x| js_str(Some(x))).unwrap_or_else(|| "?".into());
            let ok = get(v, "verdict").and_then(Value::as_str) == Some("허용");
            self.jev_on("adv", None);
            let line = format!("{} Jev 조언 판정: {verdict} · {}", if ok { "←" } else { "✗" }, cut(&text_of(get(v, "adviceId")), 30));
            self.log(&line, if ok { "advisor" } else { "error" });
            self.jev_off("adv");
            let id = self.pending.last().or_else(|| self.advisors.last()).cloned();
            if let Some(id) = id.filter(|id| self.find(id).is_some()) {
                self.output(&id, &format!("Jev 판정: {verdict}"));
                if ok {
                    self.set_session(&id, "DONE");
                    self.output(&id, "✓ 조언 통과 · 코디네이터에 넘김");
                    self.pending.retain(|x| *x != id);
                }
            }
        }

        // ---- handoffs: 오퍼레이터와 워커 ----
        let mut hs: Vec<&Value> = {
            let done = &self.mark.as_ref().expect("기준점").done;
            snapshot.handoffs.iter().filter(|h| !done.contains(&js_str(get(h, "name")))).collect()
        };
        hs.sort_by(|a, b| number_of(&js_str(get(a, "name"))).total_cmp(&number_of(&js_str(get(b, "name")))));
        for h in hs {
            self.handoff(h);
        }

        self.sweep();

        // ---- 코디네이터 상태 ----
        if self.run_id.is_none() {
            return;
        }
        if self.active() {
            self.finished = false;
            return self.set_status("DELEGATING");
        }
        let quiet = self.now - self.last_coordinator_at > self.quiet_ms;
        if self.spawned == 0 {
            self.set_status(if quiet { "READY" } else { "THINKING" });
        } else if quiet {
            self.set_status("DONE");
            if !self.finished {
                self.finished = true;
                let errors = self.sessions.iter().filter(|s| self.turn_ids.contains(&s.id) && s.status == "ERROR").count();
                if errors > 0 {
                    self.log(&format!("✗ 하위 세션 {errors}개가 오류로 끝남"), "error");
                } else {
                    self.log("✓ 모든 하위 세션 완료", "success");
                }
                self.jev_off("adv");
                self.jev_off("ops");
                self.send("run.finished", json!({ "ok": true }));
            }
        } else {
            self.set_status("THINKING");
        }
    }

    fn handoff(&mut self, h: &Value) {
        let name = js_str(get(h, "name"));
        let op = format!("op-{name}");
        if self.gone.contains(&op) {
            return;
        }
        let dispatch = get(h, "dispatch").filter(|d| !d.is_null());
        let pick = |a: Option<&Value>, b: Option<&Value>| a.filter(|v| !v.is_null()).or(b.filter(|v| !v.is_null())).cloned().unwrap_or(Value::Null);
        let team = pick(get(h, "team"), dispatch.and_then(|d| get(d, "team")));
        let research = pick(get(h, "mode"), dispatch.and_then(|d| get(d, "mode"))).as_str() == Some("research");
        let requested = dispatch.and_then(|d| get(d, "requested")).filter(|r| r.as_array().is_some_and(|a| !a.is_empty()));
        let issues = pick(dispatch.and_then(|d| get(d, "live")), requested.or_else(|| get(h, "issues")));
        let mut parts: Vec<String> = issues.as_array().into_iter().flatten().map(|n| format!("#{}", js_str(Some(n)))).collect();
        parts.extend(dispatch.and_then(|d| get(d, "excluded")).and_then(Value::as_array).into_iter().flatten().map(|x| format!("#{} 빠짐({})", js_str(get(x, "issue")), js_str(get(x, "reason")))));
        let list = if parts.is_empty() { "없음".to_string() } else { parts.join(", ") };
        if self.find(&op).is_none() {
            let team_text = team.as_str();
            let label = operator_label(team_text, research);
            let info = json!({ "id": op, "role": "operator", "parentId": null, "label": label, "team": team, "handoff": name, "model": company_of(get(h, "model")), "task": format!("{name} {} 하달 · 이슈 {list}", if research { "조사" } else { "작업" }) });
            self.spawn(op.clone(), "operator", None, info, None);
            self.log(&format!("→ {label} · {name} 하달 · 이슈 {list}"), "operator");
        }
        let empty = Vec::new();
        let workers = get(h, "workers").and_then(Value::as_array).unwrap_or(&empty);
        for w in workers {
            let issue = js_str(get(w, "issue"));
            let wid = format!("wk-{name}-{issue}");
            if self.gone.contains(&wid) {
                continue;
            }
            let model = get(w, "model").filter(|m| !m.is_null());
            if self.find(&wid).is_none() {
                self.jev_on("ops", Some(2500));
                let info = json!({ "id": wid, "role": "worker", "parentId": op, "label": format!("Worker #{issue}"), "model": model.cloned().unwrap_or_else(|| json!("claude")), "task": format!("이슈 #{issue}") });
                self.spawn(wid.clone(), "worker", Some(op.clone()), info, Some("WORKING"));
                self.log(&format!("→ Worker #{issue} 호출 · {}", model.map(|m| js_str(Some(m))).unwrap_or_else(|| "모델 모름".into())), "worker");
            }
            let ws = worker_status(w, h);
            let before = self.find(&wid).map(|at| self.sessions[at].status);
            self.set_session(&wid, ws);
            if before != Some(ws) && ws != "WORKING" {
                let status = get(w, "status").filter(|s| !s.is_null()).map(|s| js_str(Some(s))).unwrap_or_else(|| if truthy(get(w, "done")) { "" } else { cut_short(h).unwrap_or("") }.to_string());
                let attempts = get(w, "attempts").filter(|a| truthy(Some(a))).map(|a| format!(" · {}회", js_str(Some(a)))).unwrap_or_default();
                let done = ws == "DONE";
                self.log(&format!("{} Worker #{issue} {status}{attempts}", if done { "←" } else { "✗" }), if done { "worker" } else { "error" });
            }
        }
        let os = operator_status(h);
        let before = self.find(&op).map(|at| self.sessions[at].status);
        self.set_session(&op, os);
        let n = workers.len();
        let done = workers.iter().filter(|w| truthy(get(w, "done"))).count();
        match os {
            "WORKING" => {
                let text = if n > 0 { format!("→ Worker {n}명 호출 · {done}명 끝남") } else { "이슈를 살피는 중…".into() };
                self.output(&op, &text);
            }
            "DONE" => {
                let text = if n > 0 { format!("✓ 완료 · Worker {n}명 결과 보고") } else { "✓ 완료 · 워커 없이 끝남".into() };
                self.output(&op, &text);
            }
            "ERROR" => {
                let text = if truthy(get(h, "stopped")) { "✗ 멈춤(stop-operator)" } else if truthy(get(h, "orphaned")) { "✗ 끊김(프로세스 없음)" } else { "✗ 세션 실패" };
                self.output(&op, text);
            }
            _ => {}
        }
        if before != Some(os) && (os == "DONE" || os == "ERROR") {
            let ok = os == "DONE";
            self.log(&format!("{} {name} 하달 끝 · 워커 {n}명", if ok { "←" } else { "✗" }), if ok { "operator" } else { "error" });
        }
    }

    fn sweep(&mut self) {
        let ripe = |s: &Session, now: f64, linger: f64| s.status == "DONE" && now - s.done_at >= linger;
        let remove: Vec<String> = self.sessions.iter().filter(|s| s.role != "operator" && ripe(s, self.now, self.linger_ms)).map(|s| s.id.clone()).collect();
        for id in remove {
            self.remove(&id);
        }
        let operators: Vec<String> = self.sessions.iter().filter(|s| s.role == "operator" && ripe(s, self.now, self.linger_ms)).map(|s| s.id.clone()).collect();
        for id in operators {
            if !self.sessions.iter().any(|c| c.parent.as_deref() == Some(id.as_str())) {
                self.remove(&id);
            }
        }
    }
    fn remove(&mut self, id: &str) {
        self.sessions.retain(|s| s.id != id);
        self.gone.insert(id.to_string());
        self.send("session.removed", json!({ "id": id }));
    }
    fn finish_advisors(&mut self) {
        for id in self.pending.clone() {
            self.set_session(&id, "DONE");
        }
        if !self.pending.is_empty() {
            let n = self.pending.len();
            self.log(&format!("← Advisor {n}개 끝 · 코디네이터가 이어 감"), "advisor");
        }
        self.pending.clear();
        self.advisor_seen = false;
    }

    /// 화면을 새로 읽었을 때: 지금 실행의 세션과 상태를 다시 보낸다.
    pub fn replay(&mut self) {
        if self.run_id.is_none() {
            return;
        }
        let text = self.text.clone().unwrap_or_default();
        self.send("run.started", json!({ "text": text }));
        self.send("coordinator.status", json!({ "status": self.status }));
        let again: Vec<(String, Value, &'static str, String)> = self.sessions.iter().map(|s| (s.id.clone(), s.info.clone(), s.status, s.out.clone())).collect();
        for (id, info, status, out) in again {
            self.send("session.spawned", json!({ "session": info }));
            if status != "SPAWNING" {
                self.send("session.status", json!({ "id": id, "status": status }));
            }
            if !out.is_empty() {
                self.send("session.output", json!({ "id": id, "text": out }));
            }
        }
        for (side, on) in [("adv", self.jev_adv), ("ops", self.jev_ops)] {
            if on {
                self.send("jev.active", json!({ "side": side, "on": true }));
            }
        }
    }
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod app_tests;
