//! operator/jev-review.mjs 중 표와 완료 기준 읽기.
use crate::jsx::{js_trim, JS_WS_CLASS};
use regex::Regex;
use std::sync::LazyLock;

static SEPARATOR: LazyLock<Regex> = LazyLock::new(|| {
    let s = format!("[{JS_WS_CLASS}]*");
    Regex::new(&format!(r"^{s}\|?{s}:?-{{3,}}:?{s}(\|{s}:?-{{3,}}:?{s})*\|?{s}$")).expect("regex")
});
static CRITERIA_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^##[ \t]+완료 기준[ \t]*$").expect("regex"));
static SECTION_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^##[ \t]").expect("regex"));

fn crlf_lines(text: &str) -> Vec<&str> {
    let parts: Vec<&str> = text.split('\n').collect();
    let last = parts.len() - 1;
    parts.into_iter().enumerate().map(|(i, l)| if i < last { l.strip_suffix('\r').unwrap_or(l) } else { l }).collect()
}
/// 표 한 줄의 칸들
pub fn cells(line: &str) -> Vec<String> {
    let t = js_trim(line);
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').map(|c| js_trim(c).to_string()).collect()
}

/// 머리 줄의 칸 이름이 header와 같은 첫 표의 본문 줄들.
pub fn read_table(text: &str, header: &[&str]) -> Option<Vec<Vec<String>>> {
    let lines = crlf_lines(text);
    for i in 0..lines.len().saturating_sub(1) {
        if !lines[i].contains('|') {
            continue;
        }
        let head = cells(lines[i]);
        if header.iter().enumerate().any(|(k, h)| head.get(k).map(String::as_str) != Some(*h)) || !SEPARATOR.is_match(lines[i + 1]) {
            continue;
        }
        return Some(lines[i + 2..].iter().take_while(|l| l.contains('|') && !js_trim(l).is_empty()).map(|l| cells(l)).collect());
    }
    None
}

/// JS의 multiline `^…$`가 보는 줄과 그 시작·끝 위치
fn line_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut from = 0;
    for (i, c) in text.char_indices() {
        if matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
            spans.push((from, i));
            from = i + c.len_utf8();
        }
    }
    spans.push((from, text.len()));
    spans
}

/// 이슈 본문의 `## 완료 기준` 아래 `| 기준 | 확인 방법 |` 표의 기준 문장들.
pub fn issue_criteria(body: &str) -> Option<Vec<String>> {
    let spans = line_spans(body);
    let at = spans.iter().position(|&(a, z)| CRITERIA_HEAD.is_match(&body[a..z]))?;
    let start = spans[at].1;
    let end = spans[at + 1..].iter().find(|&&(a, z)| SECTION_HEAD.is_match(&body[a..z])).map(|&(a, _)| a).unwrap_or(body.len());
    let rows = read_table(&body[start..end], &["기준", "확인 방법"])?;
    Some(rows.into_iter().filter_map(|r| r.into_iter().next()).filter(|c| !c.is_empty()).collect())
}
