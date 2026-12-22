//! app/lib의 작은 순수 모듈: testgo(화면 미리보기·터미널 입력), limits(한도 창), prefs(사전 점검 기록), links(링크 검사).
use super::flow::{operator_label, team_name, TEAM_KEYS};
use crate::jsx::{get, js_str, js_trim, truthy, utf16_prefix};
use serde_json::{json, Map, Value};

// ---- testgo.mjs ----
pub const PREVIEW_COMMAND: &str = "/tpreview";
const COMMANDS: [&str; 2] = [PREVIEW_COMMAND, "/testgo"];
const MODELS: [&str; 5] = ["claude", "gemini", "muse", "opencode", "codex"];

/// 가짜 세션 이벤트의 시간표: [{ at, ev }] 시간 순.
/// 미리보기 길이(ms)에 맞춘 간격으로 시간표를 만든다. 짧게 돌릴 때는 간격도 함께 줄인다.
pub fn preview_timeline(run_id: &str, duration: f64) -> Vec<Value> {
    testgo_timeline(run_id, duration, 800f64.min(duration / 30.0), 6000f64.min(duration / 6.0), 3000f64.min(duration / 12.0))
}

pub fn testgo_timeline(run_id: &str, duration: f64, step: f64, jev_every: f64, jev_ms: f64) -> Vec<Value> {
    let mut out: Vec<(f64, Value)> = Vec::new();
    let mut at = |t: f64, ev: Value| {
        if t < duration {
            let mut e = Map::new();
            e.insert("runId".into(), json!(run_id));
            e.extend(ev.as_object().cloned().unwrap_or_default());
            out.push(((t + 0.5).floor(), Value::Object(e)));
        }
    };
    let log = |t: f64, text: String, tone: &str| (t, json!({ "type": "coordinator.log", "text": text, "tone": tone }));
    let session = |at: &mut dyn FnMut(f64, Value), t: f64, info: Value, status: &str, text: &str| {
        let id = info["id"].clone();
        at(t, json!({ "type": "session.spawned", "session": info }));
        at(t + 300.0, json!({ "type": "session.status", "id": id, "status": status }));
        if !text.is_empty() {
            at(t + 350.0, json!({ "type": "session.output", "id": id, "text": text }));
        }
    };
    let min = (duration / 60000.0 * 10.0 + 0.5).floor() / 10.0;
    at(0.0, json!({ "type": "run.started", "text": format!("{PREVIEW_COMMAND} 화면 미리보기") }));
    at(0.0, json!({ "type": "coordinator.status", "status": "DELEGATING" }));
    let (t, ev) = log(0.0, format!("❯ {PREVIEW_COMMAND} · 화면 미리보기, 실제 작업이 아닙니다({min}분 뒤 원래 화면, 코디네이터에는 보내지 않음)"), "user");
    at(t, ev);
    for k in 1..=3 {
        let info = json!({ "id": format!("adv-{k}"), "role": "advisor", "parentId": null, "label": format!("Advisor {k}"), "model": "claude", "task": format!("시험 조언 {k}") });
        session(&mut at, 400.0 * k as f64, info, "WORKING", "제안문 쓰는 중…");
    }
    let (t, ev) = log(400.0, "→ Advisor 3명 호출".into(), "advisor");
    at(t, ev);
    for (i, team) in TEAM_KEYS.iter().enumerate() {
        let t = 1500.0 + i as f64 * 300.0;
        let label = operator_label(Some(team), false);
        let info = json!({ "id": format!("op-{team}"), "role": "operator", "parentId": null, "label": label, "team": team, "handoff": format!("t{}", i + 1), "model": "claude", "task": format!("t{} 시험 하달", i + 1) });
        session(&mut at, t, info, "WORKING", "이슈를 살피는 중…");
        at(t, json!({ "type": "coordinator.log", "text": format!("→ {label} · t{} 시험 하달", i + 1), "tone": "operator" }));
    }
    let mut t = 1500.0 + TEAM_KEYS.len() as f64 * 300.0 + step;
    let (mut issue, mut total) = (100, 0usize);
    for (i, team) in TEAM_KEYS.iter().enumerate() {
        debug_assert!(team_name(team).is_some());
        for k in 1..=i + 1 {
            issue += 1;
            total += 1;
            let model = MODELS[(total - 1) % MODELS.len()];
            let info = json!({ "id": format!("wk-{team}-{issue}"), "role": "worker", "parentId": format!("op-{team}"), "label": format!("Worker #{issue}"), "model": model, "task": format!("이슈 #{issue}") });
            session(&mut at, t, info, "WORKING", "");
            at(t, json!({ "type": "session.output", "id": format!("op-{team}"), "text": format!("→ Worker {k}명 호출") }));
            at(t, json!({ "type": "coordinator.log", "text": format!("→ Worker #{issue} 호출 · {model} (워커 {total}명)"), "tone": "worker" }));
            t += step;
        }
    }
    let mut side = "adv";
    let mut j = jev_every;
    while j < duration {
        at(j, json!({ "type": "jev.active", "side": side, "on": true, "ms": jev_ms }));
        if side == "adv" {
            at(j, json!({ "type": "coordinator.log", "text": "← Jev 조언 판정(시험)", "tone": "advisor" }));
            for k in 1..=3 {
                at(j, json!({ "type": "session.status", "id": format!("adv-{k}"), "status": "REVIEWING" }));
                at(j + jev_ms, json!({ "type": "session.status", "id": format!("adv-{k}"), "status": "WORKING" }));
            }
        } else {
            at(j, json!({ "type": "coordinator.log", "text": "→ Jev 리뷰어 판정(시험)", "tone": "info" }));
        }
        side = if side == "adv" { "ops" } else { "adv" };
        j += jev_every;
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    let number = |f: f64| if f.fract() == 0.0 { json!(f as i64) } else { json!(f) };
    let mut list: Vec<Value> = out.into_iter().map(|(at, ev)| json!({ "at": number(at), "ev": ev })).collect();
    list.push(json!({ "at": number(duration), "ev": { "runId": run_id, "type": "test.end" } }));
    list
}

/// 터미널 입력의 조각: 제어 순서 또는 글자 하나.
enum Token<'a> {
    Seq(&'a str, bool),
    Char(char),
}
/// 원본의 정규식(TOKEN)과 같은 순서로 나눈다. xterm이 보내는 것: X10 마우스, CSI, OSC 등, SS3, Alt+키.
fn tokens(data: &str) -> Vec<Token<'_>> {
    let chars: Vec<(usize, char)> = data.char_indices().collect();
    let end_of = |i: usize| chars.get(i).map_or(data.len(), |c| c.0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        if c != '\x1b' || i + 1 >= chars.len() {
            out.push(Token::Char(c));
            i += 1;
            continue;
        }
        let at = |k: usize| chars.get(k).map(|c| c.1);
        let next = chars[i + 1].1;
        let mut len = 0;
        if next == '[' && at(i + 2) == Some('M') && i + 5 < chars.len() {
            len = 6; // X10 마우스
        }
        if len == 0 && next == '[' {
            let mut k = i + 2;
            while at(k).is_some_and(|c| ('\x30'..='\x3f').contains(&c)) {
                k += 1;
            }
            while at(k).is_some_and(|c| ('\x20'..='\x2f').contains(&c)) {
                k += 1;
            }
            if at(k).is_some_and(|c| ('\x40'..='\x7e').contains(&c)) {
                len = k + 1 - i;
            }
        }
        if len == 0 && matches!(next, ']' | 'P' | '^' | '_' | 'X') {
            let mut k = i + 2;
            while k < chars.len() {
                if chars[k].1 == '\x07' {
                    len = k + 1 - i;
                    break;
                }
                if chars[k].1 == '\x1b' && at(k + 1) == Some('\\') {
                    len = k + 2 - i;
                    break;
                }
                k += 1;
            }
        }
        if len == 0 && next == 'O' && i + 2 < chars.len() {
            len = 3;
        }
        if len == 0 {
            len = 2;
        }
        let seq = &data[chars[i].0..end_of(i + len)];
        out.push(Token::Seq(seq, !passive(seq)));
        i += len;
    }
    out
}
/// 입력 칸의 글자를 바꾸지 않는 순서: 마우스, 포커스, 붙여넣기 표시
fn passive(seq: &str) -> bool {
    let Some(rest) = seq.strip_prefix("\x1b[") else { return false };
    if rest.starts_with('M') && rest.chars().count() == 4 {
        return true;
    }
    if let Some(mouse) = rest.strip_prefix('<') {
        return mouse.len() > 0 && mouse.ends_with(['M', 'm']) && mouse[..mouse.len() - 1].chars().all(|c| c.is_ascii_digit() || c == ';');
    }
    matches!(rest, "I" | "O" | "200~" | "201~")
}
/// slice(-300): 뒤에서 UTF-16 300단위
fn tail300(s: &str) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    String::from_utf16_lossy(&units[units.len().saturating_sub(300)..])
}
fn drop_unit(s: &str) -> String {
    let mut units: Vec<u16> = s.encode_utf16().collect();
    units.pop();
    String::from_utf16_lossy(&units)
}

/// 코디네이터에 보낸 줄을 화면 기록용으로 따라간다: (지금 치는 줄, Enter로 보낸 줄들)
pub fn typed_lines(typed: &str, data: &str) -> (String, Vec<String>) {
    let mut typed = typed.to_string();
    let mut lines = Vec::new();
    for t in tokens(data) {
        let Token::Char(c) = t else { continue };
        match c {
            '\r' => lines.push(std::mem::take(&mut typed)),
            '\x7f' | '\x08' => typed = drop_unit(&typed),
            '\x03' | '\x15' | '\x1b' => typed.clear(),
            c if c >= ' ' => typed = tail300(&format!("{typed}{c}")),
            _ => {}
        }
    }
    (typed, lines)
}

/// 터미널 입력 한 덩어리에서 /testgo 줄을 찾는다: (친 줄, 코디네이터에 보낼 것, /testgo를 쳤는지)
pub fn scan_testgo(line: &str, data: &str) -> (String, String, bool) {
    let mut line = line.to_string();
    let mut forward = String::new();
    let mut fire = false;
    for t in tokens(data) {
        match t {
            Token::Seq(seq, edit) => {
                forward.push_str(seq);
                if edit {
                    line.clear();
                }
            }
            Token::Char(c) => {
                if c == '\r' && COMMANDS.contains(&js_trim(&line)) {
                    forward.push_str(&"\x7f".repeat(line.encode_utf16().count()));
                    line.clear();
                    fire = true;
                    continue;
                }
                match c {
                    '\r' | '\x03' | '\x15' | '\x1b' => line.clear(),
                    '\x7f' | '\x08' => line = drop_unit(&line),
                    c if c >= ' ' => line = tail300(&format!("{line}{c}")),
                    _ => {}
                }
                forward.push(c);
            }
        }
    }
    (line, forward, fire)
}

// ---- links.mjs ----
/// 터미널 링크를 기본 브라우저로 열어도 되면 그 주소(WHATWG 규칙으로 다시 쓴 것).
pub fn safe_link(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    if raw.is_empty() || raw.encode_utf16().count() > 2048 || raw != js_trim(raw) {
        return None;
    }
    let u = url::Url::parse(raw).ok()?;
    if !matches!(u.scheme(), "http" | "https") || !u.username().is_empty() || u.password().is_some_and(|p| !p.is_empty()) {
        return None;
    }
    Some(u.to_string())
}

// ---- prefs.mjs ----
/// 'passed' | 'stale' | 'needed'
pub fn preflight_state(prefs: &Value, app_version: &str) -> &'static str {
    if get(prefs, "preflightOk") != Some(&Value::Bool(true)) {
        return "needed";
    }
    if get(prefs, "preflightApp").and_then(Value::as_str) == Some(app_version) { "passed" } else { "stale" }
}

// ---- limits.mjs ----
const NO_LIMIT: &str = "제공사가 남은 한도를 알려 주지 않습니다";

/// 지역 시각 (월, 일, 시, 분)
pub type LocalTime<'a> = &'a dyn Fn(f64) -> (u32, u32, u32, u32);
fn hm(at: LocalTime, sec: f64) -> String {
    let (_, _, h, m) = at(sec);
    format!("{h:02}:{m:02}")
}
fn md(at: LocalTime, sec: f64) -> String {
    let (month, day, h, m) = at(sec);
    format!("{month}/{day} {h:02}:{m:02}")
}
/// 초기화까지 남은 시간. 지났거나 모르면 ''.
pub fn remain_text(at_ms: Option<f64>, now: f64) -> String {
    let Some(at) = at_ms.filter(|a| a.is_finite()) else { return String::new() };
    let left = at - now;
    if left <= 0.0 {
        return String::new();
    }
    let d = (left / 86400000.0).floor() as i64;
    let h = ((left % 86400000.0) / 3600000.0).floor() as i64;
    let m = ((left % 3600000.0) / 60000.0).floor() as i64;
    if d > 0 {
        return if h > 0 { format!("{d}일 {h}시간") } else { format!("{d}일") };
    }
    if h > 0 {
        return format!("{h}시간 {m}분");
    }
    if m > 0 { format!("{m}분") } else { String::new() }
}
fn num(f: f64) -> Value {
    if f.fract() == 0.0 && f.abs() < 9e15 { json!(f as i64) } else { json!(f) }
}
fn meter(label: &str, pct: Value, sub: String, color: &str, at: Option<f64>, now: f64) -> Value {
    let mut m = Map::new();
    m.insert("label".into(), json!(label));
    if !pct.is_null() {
        m.insert("pct".into(), pct);
    }
    m.insert("sub".into(), json!(sub));
    m.insert("color".into(), json!(color));
    m.insert("at".into(), at.map(num).unwrap_or(Value::Null));
    m.insert("remain".into(), json!(remain_text(at, now)));
    Value::Object(m)
}
fn summarize(name: &str, role: &str, state: &str, meters: Vec<Value>, note: String, icon: &str, chip: bool, brief: &str) -> Value {
    let mut primary: Option<&Value> = None;
    for m in meters.iter().filter(|m| get(m, "kind").and_then(Value::as_str) != Some("context")) {
        let pct = |v: &Value| v["pct"].as_f64().unwrap_or(f64::NAN);
        if primary.is_none_or(|p| pct(m) > pct(p)) {
            primary = Some(m);
        }
    }
    let (pct, remain) = match primary {
        Some(p) => (p.get("pct").cloned().unwrap_or(Value::Null), js_str(p.get("remain"))),
        None => (Value::Null, String::new()),
    };
    let brief = if primary.is_some() { "" } else { brief };
    json!({ "name": name, "role": role, "state": state, "meters": meters, "note": note, "icon": icon, "chip": chip, "pct": pct, "remain": remain, "brief": brief })
}
fn quiet(state: &str) -> &str {
    if state == "연결됨" || state == "키 있음" { "한도를 알려 주지 않음" } else { state }
}

pub struct Limits<'a> {
    /// coordinator-status.json 또는 null
    pub status: &'a Value,
    /// { limit, remaining, reset } 또는 null
    pub gh: &'a Value,
    /// 키 이름 → 있음
    pub keys: &'a Value,
    /// null(agy를 쓰지 않음) 또는 { rows: [...] | null }
    pub agy: &'a Value,
    pub now: f64,
}

pub fn build_limits(input: &Limits, local: LocalTime) -> Vec<Value> {
    let now = input.now;
    let status = input.status;
    let has_status = truthy(Some(status));
    let mut rows = Vec::new();
    let mut cm = Vec::new();
    for (key, label, color, weekly) in [("fiveHour", "5시간 한도", "#f07a73", false), ("sevenDay", "주간 한도", "#f4d58d", true)] {
        let Some(w) = get(status, key).filter(|w| truthy(Some(w))) else { continue };
        let resets = get(w, "resetsAt").filter(|r| truthy(Some(r))).and_then(Value::as_f64);
        let sub = resets.map(|r| format!("resets {}", if weekly { md(local, r) } else { hm(local, r) })).unwrap_or_default();
        cm.push(meter(label, w.get("pct").cloned().unwrap_or(Value::Null), sub, color, resets.map(|r| r * 1000.0), now));
    }
    if let Some(context) = get(status, "context").filter(|c| c.is_number()) {
        let mut m = meter("코디네이터 컨텍스트", context.clone(), "/compact로 줄임".into(), "#6cb6ff", None, now);
        m["kind"] = json!("context");
        cm.push(m);
    }
    let note = if cm.is_empty() {
        "코디네이터가 첫 답을 하면 보입니다".to_string()
    } else if truthy(get(status, "fiveHour")) || truthy(get(status, "sevenDay")) {
        String::new()
    } else {
        "한도 막대는 claude.ai Pro·Max 구독 로그인에서만 옵니다".to_string()
    };
    rows.push(summarize("Claude", "코디네이터·오퍼레이터", if has_status { "연결됨" } else { "모름" }, cm, note, "claude", true, if has_status { "구독 한도 없음" } else { "첫 답 뒤 표시" }));

    let limit = get(input.gh, "limit").and_then(Value::as_f64).filter(|l| l.is_finite() && *l > 0.0);
    match limit {
        Some(limit) => {
            let remaining = get(input.gh, "remaining").and_then(Value::as_f64).unwrap_or(f64::NAN);
            let used = (((limit - remaining) / limit) * 100.0 + 0.5).floor().clamp(0.0, 100.0);
            let reset = get(input.gh, "reset").and_then(Value::as_f64).filter(|r| *r != 0.0);
            let label = format!("API {}/{} 남음", js_str(get(input.gh, "remaining")), js_str(get(input.gh, "limit")));
            let m = meter(&label, num(used), reset.map(|r| format!("resets {}", hm(local, r))).unwrap_or_default(), "#a8a59c", reset.map(|r| r * 1000.0), now);
            rows.push(summarize("GitHub", "이슈·PR(gh)", "연결됨", vec![m], String::new(), "github", false, "연결됨"));
        }
        None => rows.push(summarize("GitHub", "이슈·PR(gh)", "모름", Vec::new(), "gh 로그인을 확인하지 못했습니다(설정 → 계정)".into(), "github", false, "모름")),
    }

    if truthy(Some(input.agy)) {
        let mut meters = Vec::new();
        for (window, label, color, weekly) in [("Five Hour", "5시간 한도", "#f07a73", false), ("Weekly", "주간 한도", "#f4d58d", true)] {
            let row = get(input.agy, "rows").and_then(Value::as_array).into_iter().flatten().find(|x| get(x, "window").and_then(Value::as_str) == Some(window));
            let Some(row) = row else { continue };
            let at = crate::port::gh_deps::date_parse(get(row, "resetsAt")).map(|t| t as f64);
            let future = at.filter(|a| *a > now);
            let used = (100.0 - get(row, "remaining").and_then(Value::as_f64).unwrap_or(f64::NAN)).clamp(0.0, 100.0);
            let sub = future.map(|a| format!("resets {}", if weekly { md(local, a / 1000.0) } else { hm(local, a / 1000.0) })).unwrap_or_default();
            meters.push(meter(label, num(used), sub, color, future, now));
        }
        let state = if meters.is_empty() { "모름" } else { "연결됨" };
        let note = if meters.is_empty() { "agy 한도를 읽지 못했습니다. agy를 한 번 열어 로그인하세요".into() } else { String::new() };
        rows.push(summarize("Antigravity", "Gemini 모델 (agy)", state, meters, note, "gemini", true, quiet(state)));
    } else {
        let has = truthy(get(input.keys, "GEMINI_API_KEY"));
        let state = if has { "키 있음" } else { "키 없음" };
        rows.push(summarize("Antigravity", "Gemini API 키 (Pi)", state, Vec::new(), if has { NO_LIMIT.into() } else { "설정 → 계정에서 키를 넣습니다".into() }, "gemini", false, quiet(state)));
    }
    let has = truthy(get(input.keys, "TYPESAFE_API_KEY"));
    let jev = if has { "키 있음" } else { "키 없음" };
    let note = if has { format!("{NO_LIMIT}(넘으면 429로 알림)") } else { "설정 → 계정에서 키를 넣습니다".into() };
    rows.push(summarize("Jev(TypeSafe)", "리뷰어·라우팅", jev, Vec::new(), note, "jev", false, quiet(jev)));
    rows
}

/// 사전 점검 결과의 agy 줄: 터미널 명령 안내를 앱의 단추 안내로 바꾼다.
pub fn app_detail(detail: Option<&Value>) -> String {
    let text = detail.filter(|d| !d.is_null()).map(|d| js_str(Some(d))).unwrap_or_default();
    text.replacen("node harness/agy-verify.mjs --run <실행 폴더>를 돌려", "아래 [agy 확인하기]를 눌러", 1)
}

/// 글의 앞 n단위(오류 문구를 자를 때)
pub fn head(s: &str, n: usize) -> String {
    utf16_prefix(s, n)
}

#[cfg(test)]
#[path = "ui_tests.rs"]
mod app_tests;
