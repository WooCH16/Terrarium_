//! operator/decision.mjs: 사용자 결정 흐름(결정 8-44).
use super::protocol::{DECISION_LINKS_HEAD, ORIGIN_ISSUE, OWNER_DECISION_HEAD, VERDICT_HEAD, VERDICT_REJECT};
use crate::jsx::{get, js_str, js_trim, truthy, JS_WS_CLASS};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

// JS의 multiline ^ $는 \n \r U+2028 U+2029에서 끊는다. 그 글자로 줄을 나눈 뒤 줄마다 본다.
static OWNER_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^- \[사용자 결정\][ \t]+(.+?)[ \t]*$").expect("regex"));
static LINK_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("^- #([1-9][0-9]{{0,8}})[{JS_WS_CLASS}]*$")).expect("regex"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("[{JS_WS_CLASS}]+")).expect("regex"));

fn js_lines(s: &str) -> impl Iterator<Item = &str> {
    s.split(['\n', '\r', '\u{2028}', '\u{2029}'])
}
fn body(c: &Value) -> Option<&str> {
    get(c, "body").and_then(Value::as_str)
}
fn starts(c: &Value, head: &str) -> bool {
    body(c).is_some_and(|b| b.starts_with(head))
}

/// comments: 시간 순서의 이슈 댓글.
pub fn decision_plan(comments: Option<&Value>) -> Value {
    let empty = Vec::new();
    let list = comments.and_then(Value::as_array).unwrap_or(&empty);
    let at = list.iter().rposition(|c| starts(c, VERDICT_HEAD));
    let Some(at) = at.filter(|&i| starts(&list[i], VERDICT_REJECT)) else { return json!({ "action": "none" }) };
    let items: Vec<&str> = js_lines(body(&list[at]).unwrap_or("")).filter_map(|l| OWNER_LINE.captures(l).map(|c| c.get(1).expect("1").as_str())).collect();
    if items.is_empty() {
        return json!({ "action": "none" });
    }
    let after = &list[at + 1..];
    if after.iter().any(|c| starts(c, OWNER_DECISION_HEAD)) {
        return json!({ "action": "none" });
    }
    if let Some(link) = after.iter().rev().find(|c| starts(c, DECISION_LINKS_HEAD)) {
        let links: Vec<u64> = js_lines(body(link).unwrap_or("")).filter_map(|l| LINK_LINE.captures(l).and_then(|c| c[1].parse().ok())).collect();
        return json!({ "action": "wait", "links": links });
    }
    let url = get(&list[at], "url").filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null);
    json!({ "action": "create", "items": items, "verdictUrl": url })
}

pub fn decision_issue_title(arg: &Value) -> String {
    // `count > 1`: JS는 문자열·불리언·null을 숫자로 바꿔 비교한다
    let count = match get(arg, "count") {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => Some(js_trim(s)).map(|t| if t.is_empty() { 0.0 } else { t.parse().unwrap_or(f64::NAN) }),
        Some(Value::Bool(b)) => Some(f64::from(u8::from(*b))),
        _ => None,
    };
    let count_gt_1 = count.is_some_and(|c| c > 1.0);
    let title = match get(arg, "title") {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    let suffix = if count_gt_1 { format!(" ({}/{})", js_str(get(arg, "index")), js_str(get(arg, "count"))) } else { String::new() };
    let s = format!("[결정 필요] #{} {title}{suffix}", js_str(get(arg, "origin")));
    js_trim(&SPACES.replace_all(&s, " ")).to_string()
}

pub fn decision_issue_body(arg: &Value) -> String {
    let origin = js_str(get(arg, "origin"));
    let title = get(arg, "title");
    let url = get(arg, "verdictUrl");
    let t = if truthy(title) { format!("({})", js_str(title)) } else { String::new() };
    let v = if truthy(url) { format!(" 판정: {}", js_str(url)) } else { String::new() };
    [
        format!("- {ORIGIN_ISSUE}: #{origin}"),
        String::new(),
        "## 제안".into(),
        format!("이슈 #{origin}{t}의 리뷰어 판정에서 사용자 결정이 필요한 문제가 나왔습니다. 어떻게 할지 정해 주세요."),
        String::new(),
        format!("> {}", js_str(get(arg, "item"))),
        String::new(),
        "## 이유".into(),
        format!("리뷰어가 이 문제를 이슈의 목표·완료 기준 안에서 워커가 고칠 수 없다고 보았습니다(기준을 바꾸거나 넓히기, 이슈가 정하지 않은 갈림길).{v}"),
        String::new(),
        "## 예상 결과".into(),
        format!("이 이슈에 댓글로 결정을 달면, 코디네이터 loop가 그 댓글을 이슈 #{origin}에 옮기고 다시 하달합니다. 그때까지 #{origin}은 `결정대기`입니다."),
        String::new(),
    ]
    .join("\n")
}

pub fn decision_links_comment(numbers: &Value) -> String {
    let empty = Vec::new();
    let lines = numbers.as_array().unwrap_or(&empty).iter().map(|n| format!("- #{}", js_str(Some(n)))).collect::<Vec<_>>().join("\n");
    format!("{DECISION_LINKS_HEAD}\n{lines}\n")
}
