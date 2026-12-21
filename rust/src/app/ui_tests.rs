//! app/test의 한도 창·링크·화면 미리보기 시험(limits, links, testgo)을 옮긴 것.
use super::*;

/// 2026-12-06T00:00:00Z
const NOW: f64 = 1_796_515_200_000.0;
const H: f64 = 3_600_000.0;
const M: f64 = 60_000.0;
const D: f64 = 24.0 * H;

fn limits(input: Value) -> Vec<Value> {
    let at = |k: &str| input.get(k).cloned().unwrap_or(Value::Null);
    let (status, gh, keys, agy) = (at("status"), at("gh"), at("keys"), at("agy"));
    let now = input.get("now").and_then(Value::as_f64).unwrap_or(NOW);
    let utc = |sec: f64| {
        let iso = crate::port::sys::iso_from_ms((sec * 1000.0) as i64);
        let n = |a: usize| iso[a..a + 2].parse().unwrap_or(0);
        (n(5), n(8), n(11), n(14))
    };
    build_limits(&Limits { status: &status, gh: &gh, keys: &keys, agy: &agy, now }, &utc)
}
fn row(rows: &[Value], name: &str) -> Value {
    rows.iter().find(|r| r["name"] == name).cloned().unwrap_or_else(|| panic!("줄이 없다: {name}"))
}
fn meters(row: &Value) -> Vec<(String, i64)> {
    row["meters"].as_array().unwrap().iter().map(|m| (m["label"].as_str().unwrap().to_string(), m["pct"].as_f64().unwrap() as i64)).collect()
}
fn pairs(list: &[(&str, i64)]) -> Vec<(String, i64)> {
    list.iter().map(|(a, b)| (a.to_string(), *b)).collect()
}
fn in_sec(ms: f64) -> i64 {
    ((NOW + ms) / 1000.0).round() as i64
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

#[test]
fn readable_limits_are_bars_and_others_say_why() {
    let rows = limits(json!({
        "status": { "fiveHour": { "pct": 8, "resetsAt": 1_795_519_200u64 }, "sevenDay": { "pct": 53, "resetsAt": 1_795_651_200u64 }, "context": 8 },
        "gh": { "limit": 5000, "remaining": 4871, "reset": 1_795_504_880u64 },
        "keys": { "TYPESAFE_API_KEY": true, "GEMINI_API_KEY": false },
    }));
    let names: Vec<&str> = rows.iter().map(|r| text(&r["name"])).collect();
    assert_eq!(names, ["Claude", "GitHub", "Antigravity", "Jev(TypeSafe)"], "Pi는 한도를 알려 주지 않아 이 창에 없다");
    assert_eq!(meters(&row(&rows, "Claude")), pairs(&[("5시간 한도", 8), ("주간 한도", 53), ("코디네이터 컨텍스트", 8)]));
    assert_eq!(meters(&row(&rows, "GitHub")), pairs(&[("API 4871/5000 남음", 3)]));
    assert_eq!(row(&rows, "Antigravity")["state"], "키 없음");
    assert_eq!(row(&rows, "Jev(TypeSafe)")["state"], "키 있음");
    for r in &rows[2..] {
        assert!(meters(r).is_empty(), "지어낸 막대가 없다: {}", r["name"]);
    }
}

#[test]
fn nothing_readable_says_unknown_and_what_to_do() {
    let rows = limits(json!({}));
    let claude = row(&rows, "Claude");
    assert_eq!(claude["state"], "모름");
    assert!(text(&claude["note"]).contains("첫 답"));
    assert_eq!(row(&rows, "GitHub")["state"], "모름");
    let api = row(&limits(json!({ "status": { "context": 11 } })), "Claude");
    assert_eq!(meters(&api).len(), 1);
    assert!(text(&api["note"]).contains("구독"));
}

#[test]
fn an_agy_folder_shows_used_amounts_five_hour_then_weekly() {
    let gemini = |agy: Value| row(&limits(json!({ "agy": agy, "keys": { "GEMINI_API_KEY": true }, "now": 1_796_428_800_000u64 })), "Antigravity");
    let r = gemini(json!({ "rows": [{ "window": "Weekly", "remaining": 94, "resetsAt": "2026-12-08T13:19:19Z" }, { "window": "Five Hour", "remaining": 100, "resetsAt": null }] }));
    assert_eq!(r["role"], "Gemini 모델 (agy)");
    assert_eq!(r["state"], "연결됨");
    assert_eq!(meters(&r), pairs(&[("5시간 한도", 0), ("주간 한도", 6)]));
    let sub = text(&r["meters"][1]["sub"]);
    assert!(regex::Regex::new(r"^resets \d+/\d+ \d\d:\d\d$").unwrap().is_match(sub), "{sub}");
    assert_eq!(r["meters"][0]["sub"], "");
    assert_eq!(r["note"], "");
    let unread = gemini(json!({ "rows": null }));
    assert_eq!(unread["state"], "모름");
    assert!(meters(&unread).is_empty());
    assert!(text(&unread["note"]).contains("로그인"));
    let off = gemini(Value::Null);
    assert_eq!((&off["role"], &off["state"]), (&json!("Gemini API 키 (Pi)"), &json!("키 있음")));
}

#[test]
fn the_headline_percent_ignores_context_and_carries_its_remaining_time() {
    let c = row(&limits(json!({ "status": { "fiveHour": { "pct": 8, "resetsAt": in_sec(2.0 * H + 5.0 * M) }, "sevenDay": { "pct": 53, "resetsAt": in_sec(3.0 * D + 11.0 * H + 20.0 * M) }, "context": 90 } })), "Claude");
    assert_eq!(c["icon"], "claude");
    assert_eq!(c["chip"], true);
    assert_eq!(c["pct"].as_f64(), Some(53.0), "컨텍스트 90은 구독 한도가 아니다");
    assert_eq!(c["remain"], "3일 11시간");
    let context = c["meters"].as_array().unwrap().iter().find(|m| m["label"] == "코디네이터 컨텍스트").unwrap();
    assert_eq!(context["kind"], "context");
    assert_eq!(c["meters"][0]["remain"], "2시간 5분");
    assert_eq!(c["brief"], "");
}

#[test]
fn remaining_time_is_days_hours_minutes_or_empty() {
    let at = |ms: f64| text(&limits(json!({ "status": { "sevenDay": { "pct": 1, "resetsAt": in_sec(ms) } } }))[0]["meters"][0]["remain"]).to_string();
    assert_eq!(at(25.0 * D + 11.0 * H), "25일 11시간");
    assert_eq!(at(2.0 * D), "2일");
    assert_eq!(at(5.0 * H + 9.0 * M), "5시간 9분");
    assert_eq!(at(7.0 * M), "7분");
    assert_eq!(at(-5.0 * M), "");
    assert_eq!(limits(json!({ "status": { "sevenDay": { "pct": 1 } } }))[0]["meters"][0]["remain"], "");
}

#[test]
fn unread_accounts_have_no_percent_but_a_short_reason() {
    let none = limits(json!({}));
    assert_eq!(row(&none, "Claude")["pct"], Value::Null);
    assert_eq!(row(&none, "Claude")["brief"], "첫 답 뒤 표시");
    assert_eq!(row(&limits(json!({ "status": { "context": 11 } })), "Claude")["brief"], "구독 한도 없음");
    assert_eq!(row(&limits(json!({ "keys": { "TYPESAFE_API_KEY": true } })), "Jev(TypeSafe)")["brief"], "한도를 알려 주지 않음");
    let icons = ["GitHub", "Jev(TypeSafe)", "Antigravity"].map(|n| row(&none, n)["icon"].clone());
    assert_eq!(icons, [json!("github"), json!("jev"), json!("gemini")]);
}

#[test]
fn the_top_line_holds_claude_and_an_agy_antigravity_only() {
    let chips = |input: Value| limits(input).iter().filter(|r| r["chip"] == true).map(|r| text(&r["name"]).to_string()).collect::<Vec<_>>();
    assert_eq!(chips(json!({})), ["Claude"]);
    assert_eq!(chips(json!({ "keys": { "GEMINI_API_KEY": true } })), ["Claude"], "API 키 Gemini는 읽을 한도가 없다");
    let agy = json!({ "rows": [{ "window": "Weekly", "remaining": 94, "resetsAt": "2026-12-08T13:19:19Z" }, { "window": "Five Hour", "remaining": 99, "resetsAt": "2026-12-06T04:00:00Z" }] });
    assert_eq!(chips(json!({ "agy": agy })), ["Claude", "Antigravity"]);
    let g = row(&limits(json!({ "agy": agy })), "Antigravity");
    assert_eq!(g["pct"].as_f64(), Some(6.0), "쓴 양이 큰 주간 창이 대표");
    assert_eq!(g["remain"], "2일 13시간");
}

#[test]
fn a_past_reset_time_is_not_written() {
    let r = row(&limits(json!({ "agy": { "rows": [{ "window": "Weekly", "remaining": 100, "resetsAt": "1970-01-01T00:00:00Z" }] } })), "Antigravity");
    assert_eq!(r["meters"][0]["sub"], "");
}

#[test]
fn terminal_links_open_only_plain_http_and_https() {
    for (raw, want) in [("http://127.0.0.1:3000", "http://127.0.0.1:3000/"), ("http://localhost:5173/app?x=1", "http://localhost:5173/app?x=1"), ("https://github.com/WooCH16/Terrarium_", "https://github.com/WooCH16/Terrarium_")] {
        assert_eq!(safe_link(Some(raw)).as_deref(), Some(want));
    }
    let long = format!("https://e.com/{}", "a".repeat(3000));
    for bad in ["file:///C:/Windows/System32", "javascript:alert(1)", "ms-settings:privacy", "vscode://x", "about:blank", "http://user:pass@example.com", "\\\\server\\share", "", long.as_str(), " http://127.0.0.1:3000"] {
        assert_eq!(safe_link(Some(bad)), None, "{}", head(bad, 40));
    }
    assert_eq!(safe_link(None), None);
}

// ---- /testgo (/tpreview) ----
/// 껍데기가 /tpreview에 쓰는 1분짜리 시간표
fn timeline() -> Vec<Value> {
    preview_timeline("testgo", 60000.0)
}
fn at(x: &Value) -> f64 {
    x["at"].as_f64().unwrap()
}
const DEL: &str = "\u{7f}";

#[test]
fn preview_spawns_three_advisors_five_teams_and_workers_one_by_one() {
    let tl = timeline();
    let spawned: Vec<&Value> = tl.iter().filter(|x| x["ev"]["type"] == "session.spawned").collect();
    let labels = |role: &str| spawned.iter().filter(|x| x["ev"]["session"]["role"] == role).map(|x| text(&x["ev"]["session"]["label"]).to_string()).collect::<Vec<_>>();
    assert_eq!(labels("advisor"), ["Advisor 1", "Advisor 2", "Advisor 3"]);
    assert_eq!(labels("operator"), ["개발 Operator", "디자인 Operator", "테스터 Operator", "기획 Operator", "보안 Operator"]);
    let workers: Vec<&&Value> = spawned.iter().filter(|x| x["ev"]["session"]["role"] == "worker").collect();
    assert_eq!(workers.len(), 15);
    assert!(workers.windows(2).all(|w| at(w[1]) > at(w[0])), "워커는 한 번에 한 명씩 뜬다");
    let per = ["dev", "design", "tester", "plan", "sec"].map(|t| workers.iter().filter(|w| w["ev"]["session"]["parentId"] == format!("op-{t}")).count());
    assert_eq!(per, [1, 2, 3, 4, 5]);
    let shape = regex::Regex::new(r"^Worker #\d+$").unwrap();
    assert!(workers.iter().all(|w| shape.is_match(text(&w["ev"]["session"]["label"]))), "워커 이름은 진짜 흐름과 같은 모양");
    let last = tl.last().unwrap();
    assert_eq!((text(&last["ev"]["type"]), at(last)), ("test.end", 60000.0));
    assert!(at(workers.last().unwrap()) <= 20000.0, "화면을 빨리 보여 주는 것이 목적");
    assert!(tl.iter().all(|x| at(x) <= 60000.0));
    assert!(tl.windows(2).all(|w| at(&w[1]) >= at(&w[0])), "시간 순");
}

#[test]
fn preview_alternates_jev_between_advisors_and_operators() {
    let tl = timeline();
    let jev: Vec<&Value> = tl.iter().filter(|x| x["ev"]["type"] == "jev.active").collect();
    assert!(jev.len() >= 8, "{}", jev.len());
    assert_eq!(jev.iter().take(4).map(|x| text(&x["ev"]["side"])).collect::<Vec<_>>(), ["adv", "ops", "adv", "ops"]);
    assert!(jev.windows(2).all(|w| at(w[1]) - at(w[0]) == 6000.0));
    assert!(jev.iter().all(|x| x["ev"]["on"] == true && x["ev"]["ms"].as_f64() == Some(3000.0)));
}

/// (친 줄, 코디네이터에 보낼 것, 시작할지)
fn scan(line: &str, data: &str) -> (String, String, bool) {
    scan_testgo(line, data)
}

#[test]
fn the_preview_line_is_erased_and_other_lines_pass_through() {
    let typed = scan("", "/testgo");
    assert_eq!(typed.1, "/testgo");
    assert_eq!(scan(&typed.0, "\r"), (String::new(), DEL.repeat(7), true), "Enter 대신 지우기");
    let whole = scan("", "/testgo\r");
    assert_eq!((whole.1, whole.2), (format!("/testgo{}", DEL.repeat(7)), true));
    let other = scan("", "정렬 기능 하달해줘\r");
    assert_eq!((other.1.as_str(), other.2), ("정렬 기능 하달해줘\r", false));
    assert!(scan("/testgox", "\u{7f}\r").2, "지우고 고친 줄도 된다");
    assert_eq!(scan("/testgo", "\u{1b}[A"), (String::new(), "\u{1b}[A".to_string(), false), "화살표는 그대로 보내고 줄을 잊는다");
}

const MOUSE: &str = "\u{1b}[<35;74;15M\u{1b}[<35;77;16M\u{1b}[<0;10;5m";

#[test]
fn mouse_focus_and_paste_marks_are_not_typed_text() {
    let s = typed_lines("", &format!("정렬{MOUSE}\u{1b}[I 기능\u{1b}[O 하달해줘\r"));
    assert_eq!((s.0.as_str(), s.1), ("", vec!["정렬 기능 하달해줘".to_string()]));
    let moved = typed_lines("", &format!("{MOUSE}{MOUSE}"));
    assert_eq!((moved.0.as_str(), moved.1.len()), ("", 0), "마우스만 움직이면 아무것도 남지 않는다");
    assert_eq!(typed_lines("", "\u{1b}[200~붙여 넣은 글\u{1b}[201~\r").1, ["붙여 넣은 글"]);
    assert_eq!(typed_lines("", "\u{1b}[M #!").0, "", "옛 X10 마우스");
    assert_eq!(typed_lines("abc", "\u{1b}").0, "", "Esc 키 하나는 친 줄을 비운다");
    assert_eq!(typed_lines("ab", "\u{7f}c\r").1, ["ac"]);
}

#[test]
fn moving_the_mouse_while_typing_the_preview_command_still_counts() {
    let r = scan("", "/test");
    let moved = scan(&r.0, MOUSE);
    assert_eq!((moved.0.as_str(), moved.1.as_str()), ("/test", MOUSE));
    let r = scan(&moved.0, "go");
    let fired = scan(&r.0, &format!("{MOUSE}\r"));
    assert_eq!((fired.1, fired.2), (format!("{MOUSE}{}", DEL.repeat(7)), true));
}

#[test]
fn tpreview_is_the_user_command_and_testgo_still_works() {
    for command in ["/tpreview", "/testgo"] {
        let r = scan("", &format!("{command}\r"));
        assert_eq!((r.1, r.2), (format!("{command}{}", DEL.repeat(command.len())), true), "{command}");
    }
    assert!(!scan("", "/tpreviews\r").2);
    let tl = timeline();
    let first = tl.iter().find(|x| x["ev"]["type"] == "coordinator.log").map(|x| text(&x["ev"]["text"]).to_string()).unwrap();
    assert!(first.starts_with("❯ /tpreview ") && first.contains("실제 작업이 아닙니다"), "{first}");
}
