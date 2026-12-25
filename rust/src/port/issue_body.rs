//! operator/issue-body.mjs: 이슈 본문(신뢰하지 않는 글) 파싱.
use crate::jsx::{js_trim, JS_WS_CLASS};
use regex::Regex;
use std::sync::LazyLock;

macro_rules! re {
    ($name:ident, $p:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new(&$p).expect("regex"));
    };
}
re!(FENCE, r"^ {0,3}(`{3,}|~{3,})".to_string());
re!(QUOTE, format!("^[{JS_WS_CLASS}]*>"));
re!(TEAM, format!("^[{JS_WS_CLASS}]*[-*]?[{JS_WS_CLASS}]*담당 팀[{JS_WS_CLASS}]*:[{JS_WS_CLASS}]*([A-Za-z]+)"));
re!(TEAM_KEY, format!("^[{JS_WS_CLASS}]*[-*]?[{JS_WS_CLASS}]*담당 팀[{JS_WS_CLASS}]*:"));
re!(KIND, format!("^[{JS_WS_CLASS}]*[-*]?[{JS_WS_CLASS}]*유형[{JS_WS_CLASS}]*:[{JS_WS_CLASS}]*(작업|조사)"));
re!(LETTER, r"^\p{L}".to_string());
re!(DEPENDS_HEAD, r"^## 의존하는 이슈[ \t]*$".to_string());
re!(HEADING, r"^#{1,6}[ \t]".to_string());
const ITEM: &str = r"#[1-9][0-9]{0,8}(?:[ \t]*\([^()#\r\n]{0,80}\))?";
re!(NUMS, format!(r"^{ITEM}(?:(?:[ \t]*,[ \t]*|[ \t]+){ITEM})*$"));
re!(NUM_IN, r"#([1-9][0-9]{0,8})".to_string());

pub const TEAMS: [&str; 5] = ["dev", "design", "tester", "plan", "sec"];
pub const TEAM_NAMES: [(&str, &str); 5] = [("dev", "개발팀"), ("design", "디자인"), ("tester", "테스터"), ("plan", "기획"), ("sec", "보안팀")];

/// 코드 블록(``` / ~~~)과 인용(>) 줄을 뺀 줄 목록. 열린 채 끝난 코드 블록은 끝까지 뺀다.
pub fn plain_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fence: Option<char> = None;
    // split(/\r?\n/): "\n"에서 나누고 그 앞의 "\r" 하나를 뗀다
    let parts: Vec<&str> = text.split('\n').collect();
    let last = parts.len() - 1;
    for (i, raw) in parts.iter().enumerate() {
        let line = if i < last { raw.strip_suffix('\r').unwrap_or(raw) } else { raw };
        let m = FENCE.captures(line).map(|c| c[1].chars().next().unwrap());
        if fence.is_none() {
            if let Some(f) = m {
                fence = Some(f);
                continue;
            }
        }
        if let Some(open) = fence {
            if m == Some(open) {
                fence = None;
            }
            continue;
        }
        if QUOTE.is_match(line) {
            continue;
        }
        out.push(line.to_string());
    }
    out
}

/// `- 담당 팀: <값>` 한 줄. 없거나 둘 이상이거나 모르는 값이면 None.
pub fn parse_team(body: &str) -> Option<&'static str> {
    let mut found: Vec<Option<String>> = Vec::new();
    for l in plain_lines(body) {
        let ok = TEAM.captures(&l).and_then(|c| {
            let m = c.get(1)?;
            // 뒤에 [A-Za-z0-9_-]가 붙으면 그 줄은 모양이 아니다
            let next = l[m.end()..].chars().next();
            (!next.is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')).then(|| m.as_str().to_lowercase())
        });
        match ok {
            Some(v) => found.push(Some(v)),
            None if TEAM_KEY.is_match(&l) => found.push(None),
            None => {}
        }
    }
    if found.len() != 1 {
        return None;
    }
    let v = found.pop()??;
    TEAMS.iter().copied().find(|t| *t == v)
}

/// `- 유형: <작업|조사>` 한 줄. 없거나 둘 이상이면 None.
pub fn parse_kind(body: &str) -> Option<&'static str> {
    let found: Vec<&'static str> = plain_lines(body)
        .iter()
        .filter_map(|l| {
            let c = KIND.captures(l)?;
            let m = c.get(1)?;
            (!LETTER.is_match(&l[m.end()..])).then_some(if m.as_str() == "작업" { "작업" } else { "조사" })
        })
        .collect();
    (found.len() == 1).then(|| found[0])
}

/// `## 의존하는 이슈` 칸이 있는데 읽지 못하는가. 칸이 아예 없는 이슈는 의존이 없는 것으로 둔다.
pub fn depends_unreadable(body: &str) -> bool {
    parse_depends_on(body).is_none() && plain_lines(body).iter().any(|l| DEPENDS_HEAD.is_match(l))
}
/// `## 의존하는 이슈` 절만 읽는다. 절이 없거나 둘 이상이거나 모양이 다르면 None.
pub fn parse_depends_on(body: &str) -> Option<Vec<u64>> {
    let lines = plain_lines(body);
    let heads: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| DEPENDS_HEAD.is_match(l)).map(|(i, _)| i).collect();
    if heads.len() != 1 {
        return None;
    }
    let mut content = Vec::new();
    for line in &lines[heads[0] + 1..] {
        if HEADING.is_match(line) {
            break;
        }
        content.push(js_trim(line).to_string());
    }
    let joined = content.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    let text = js_trim(&joined);
    if text == "없음" {
        return Some(Vec::new());
    }
    if !NUMS.is_match(text) {
        return None;
    }
    let mut out: Vec<u64> = Vec::new();
    for c in NUM_IN.captures_iter(text) {
        let n: u64 = c[1].parse().expect("최대 9자리");
        if !out.contains(&n) {
            out.push(n);
        }
    }
    Some(out)
}
