//! operator/jev-review.mjs: "판단은 Jev, 결정은 코드". 표·완료 기준 읽기, 코드 검사, 질문, 결정.
use super::jev::read_noul;
use super::protocol::{FIX_OWNER, FIX_SELF, REPORT_HEAD, REPORT_SECTIONS, REPORT_TABLE};
use crate::jsx::{js_trim, to_fixed2, JS_WS_CLASS};
use regex::Regex;
use serde_json::{json, Map, Value};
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

// ---- 판정(리뷰어) ----

pub const UNIT_SECTIONS: [&str; 4] = ["목표", "완료 기준", "먼저 끝나야 할 것", "전제·위험"];
const QUESTION_NAMES: [&str; 5] = ["met", "evidence", "scope", "decidable", "checkable"];

static CODE_SPAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"`([^`{JS_WS_CLASS}]+)`")).expect("regex"));
static LINE_TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r":[0-9]+(?:[-:][0-9]+)?$").expect("regex"));
static EXTENSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.[A-Za-z0-9]{1,8}$").expect("regex"));
static PATH_CHARS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}_.\-/]+$").expect("regex"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("[{JS_WS_CLASS}]+")).expect("regex"));
static UNIT_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^##[ \t]+작업 단위").expect("regex"));
static HASHES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^##[ \t]+").expect("regex"));
static QUESTIONS_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^## Jev 질문[{JS_WS_CLASS}]*$")).expect("regex"));
static QUESTION_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^### ([^{JS_WS_CLASS}]+)[{JS_WS_CLASS}]*$")).expect("regex"));
static QUESTION_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^- (묻는 말|예|아니오): ([^\n\r\x{2028}\x{2029}]+)$").expect("regex"));
static TRAILING_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"_([0-9]+)$").expect("regex"));
static REPORT_QUESTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(met|evidence|scope)_([0-9]+)$").expect("regex"));
static UNIT_QUESTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(decidable|checkable)_([0-9]+)_([0-9]+)$").expect("regex"));

pub struct Question {
    ask: String,
    yes: String,
    no: String,
}
pub type Questions = std::collections::HashMap<String, Question>;

/// `## Jev 질문` 절의 질문 문구. 하나라도 없으면 오류.
pub fn parse_questions(text: &str) -> Result<Questions, String> {
    let lines = crlf_lines(text);
    let start = lines.iter().position(|l| QUESTIONS_HEAD.is_match(l)).ok_or("리뷰어 문서에 `## Jev 질문` 절이 없습니다.")?;
    let mut found: std::collections::HashMap<String, [Option<String>; 3]> = Default::default();
    let mut current: Option<String> = None;
    for l in &lines[start + 1..] {
        if l.starts_with("## ") {
            break;
        }
        if let Some(h) = QUESTION_HEAD.captures(l) {
            current = Some(h[1].to_string());
            found.insert(h[1].to_string(), Default::default());
            continue;
        }
        if let (Some(m), Some(name)) = (QUESTION_LINE.captures(l), &current) {
            let slot = match &m[1] {
                "묻는 말" => 0,
                "예" => 1,
                _ => 2,
            };
            found.get_mut(name).expect("방금 넣음")[slot] = Some(js_trim(&m[2]).to_string());
        }
    }
    let mut out = Questions::new();
    for name in QUESTION_NAMES {
        match found.remove(name) {
            Some([Some(ask), Some(yes), Some(no)]) if !ask.is_empty() && !yes.is_empty() && !no.is_empty() => {
                out.insert(name.to_string(), Question { ask, yes, no });
            }
            _ => return Err(format!("리뷰어 문서의 질문 {name}에 묻는 말·예·아니오 줄이 모두 있어야 합니다.")),
        }
    }
    Ok(out)
}

fn question(doc: &Questions, name: &str, var: &str, value: &str) -> Value {
    let q = &doc[name];
    let fill = |s: &str| s.split(&format!("{{{var}}}")).collect::<Vec<_>>().join(value);
    json!({ "type": "noul", "instructions": fill(&q.ask), "criteria": { "true": fill(&q.yes), "false": fill(&q.no) } })
}

/// 근거 위치 칸의 백틱 안에서 파일 경로로 보이는 것.
pub fn evidence_paths(report: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in read_table(report, &REPORT_TABLE).unwrap_or_default() {
        for m in CODE_SPAN.captures_iter(r.get(2).map(String::as_str).unwrap_or("")) {
            let p = LINE_TAIL.replace(&m[1], "").into_owned();
            if p.ends_with('/') || (!p.is_ascii() && !EXTENSION.is_match(&p)) {
                continue;
            }
            if PATH_CHARS.is_match(&p) && !p.starts_with('/') && !p.contains("..") && (p.contains('/') || EXTENSION.is_match(&p)) && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// 보고서 커밋의 파일을 확인한다. exists: 경로가 있는가. by_name: 그 이름의 파일이 있는가.
pub trait FileCheck {
    fn exists(&mut self, path: &str) -> bool;
    fn by_name(&mut self, name: &str) -> bool;
}

/// 보고서의 코드 검사.
pub fn report_problems(report: &str, hash: Option<&str>, criteria: Option<&[String]>, files: Option<&mut dyn FileCheck>) -> Vec<String> {
    let mut problems = Vec::new();
    if !crlf_lines(report)[0].starts_with(REPORT_HEAD) {
        problems.push(format!("보고서 첫 줄이 `{REPORT_HEAD}`가 아닙니다."));
    }
    if hash.is_none() {
        problems.push("`커밋 해시: <40자리 소문자 16진수>` 줄이 정확히 한 줄이 아닙니다.".into());
    }
    for s in REPORT_SECTIONS {
        if !report.contains(s) {
            problems.push(format!("보고서에 `{s}` 칸이 없습니다."));
        }
    }
    if criteria.is_none_or(<[String]>::is_empty) {
        problems.push("이슈 본문에서 `## 완료 기준`의 `| 기준 | 확인 방법 |` 표를 읽지 못했습니다.".into());
    }
    match (read_table(report, &REPORT_TABLE), criteria) {
        (None, _) => problems.push("보고서에 `| 기준 | 충족 | 근거 위치 |` 표가 없습니다.".into()),
        (Some(rows), Some(criteria)) => {
            let norm = |t: &str| js_trim(&SPACES.replace_all(&t.replace('`', ""), " ")).to_string();
            let listed: std::collections::HashSet<String> = rows.iter().map(|r| norm(r.first().map(String::as_str).unwrap_or("undefined"))).collect();
            problems.extend(criteria.iter().filter(|c| !listed.contains(&norm(c))).map(|c| format!("보고서 표에 이슈의 기준이 그대로 없습니다: {c}")));
        }
        _ => {}
    }
    if let Some(files) = files {
        // 빗금이 있는 경로만 없음이 될 수 있다. 빗금 없는 이름은 못 찾으면 넘긴다(결정 8-30).
        for p in evidence_paths(report) {
            if p.contains('/') {
                if !files.exists(&p) {
                    problems.push(format!("근거 위치의 파일 `{p}`가 보고서 커밋에 없습니다."));
                }
            } else {
                files.by_name(&p);
            }
        }
    }
    problems
}

pub fn report_questions(doc: &Questions, criteria: &[String]) -> Value {
    let mut q = Map::new();
    for (i, c) in criteria.iter().enumerate() {
        for name in ["met", "evidence", "scope"] {
            q.insert(format!("{name}_{}", i + 1), question(doc, name, "기준", c));
        }
    }
    Value::Object(q)
}

pub struct Unit {
    pub title: String,
    pub missing: Vec<&'static str>,
    pub rows: Option<Vec<Vec<String>>>,
}

/// 제안문의 작업 단위. 원본처럼 `^(?=## 작업 단위)`로 나눈 뒤 첫 조각을 버린다
/// (글이 제목으로 바로 시작하면 첫 단위가 빠진다: 원본의 동작, 문제 기록 46).
pub fn proposal_units(text: &str) -> Vec<Unit> {
    let cuts: Vec<usize> = line_spans(text).into_iter().filter(|&(a, z)| a > 0 && UNIT_HEAD.is_match(&text[a..z])).map(|(a, _)| a).collect();
    cuts.iter()
        .enumerate()
        .map(|(i, &from)| {
            let part = &text[from..cuts.get(i + 1).copied().unwrap_or(text.len())];
            let title = js_trim(&HASHES.replace(crlf_lines(part)[0], "")).to_string();
            let has = |s: &str| {
                let re = Regex::new(&format!(r"^###[ \t]+{}[ \t]*$", regex::escape(s))).expect("regex");
                line_spans(part).into_iter().any(|(a, z)| re.is_match(&part[a..z]))
            };
            Unit { title, missing: UNIT_SECTIONS.into_iter().filter(|s| !has(s)).collect(), rows: read_table(part, &["기준", "확인 방법"]) }
        })
        .collect()
}

pub fn proposal_problems(text: &str) -> (Vec<Unit>, Vec<String>) {
    let units = proposal_units(text);
    if units.is_empty() {
        return (units, vec!["제안문에 `## 작업 단위` 절이 없습니다.".into()]);
    }
    let mut problems = Vec::new();
    for u in &units {
        problems.extend(u.missing.iter().map(|s| format!("{}: `### {s}` 칸이 없습니다.", u.title)));
        match u.rows.as_deref().filter(|r| !r.is_empty()) {
            None => problems.push(format!("{}: 완료 기준 표(`| 기준 | 확인 방법 |`)가 없거나 비어 있습니다.", u.title)),
            Some(rows) => {
                for (i, r) in rows.iter().enumerate() {
                    if r.first().is_none_or(String::is_empty) || r.get(1).is_none_or(String::is_empty) {
                        problems.push(format!("{}: 완료 기준 {}번째 줄의 기준이나 확인 방법이 비어 있습니다.", u.title, i + 1));
                    }
                }
            }
        }
    }
    (units, problems)
}

fn cell(row: &[String], i: usize) -> &str {
    row.get(i).map(String::as_str).unwrap_or("undefined")
}

pub fn proposal_questions(doc: &Questions, units: &[Unit]) -> Value {
    let mut q = Map::new();
    for (ui, u) in units.iter().enumerate() {
        for (i, r) in u.rows.iter().flatten().enumerate() {
            let id = format!("{}_{}", ui + 1, i + 1);
            q.insert(format!("decidable_{id}"), question(doc, "decidable", "기준", cell(r, 0)));
            q.insert(format!("checkable_{id}"), question(doc, "checkable", "확인 방법", cell(r, 1)));
        }
    }
    Value::Object(q)
}

/// 거부 이유와 표에 쓰는 문맥: 보고서 판정은 기준, 조언 판정은 작업 단위.
pub enum Context<'a> {
    Report(&'a [String]),
    Advice(&'a [Unit]),
}

fn describe(name: &str, ctx: &Context) -> String {
    let index = |s: &str| s.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    match ctx {
        Context::Report(criteria) => {
            if let Some(m) = REPORT_QUESTION.captures(name) {
                let what = match &m[1] {
                    "met" => "충족으로 적혔는가",
                    "evidence" => "근거 위치가 구체적인가",
                    _ => "이슈 범위 안에서 고칠 수 있는가",
                };
                let c = index(&m[2]).and_then(|i| criteria.get(i)).map(String::as_str).unwrap_or("undefined");
                return format!("{what} — 기준 {}: {c}", &m[2]);
            }
        }
        Context::Advice(units) => {
            if let Some(m) = UNIT_QUESTION.captures(name) {
                let u = index(&m[2]).and_then(|i| units.get(i));
                let empty = Vec::new();
                let r = u.and_then(|u| u.rows.as_ref()).and_then(|rows| index(&m[3]).and_then(|i| rows.get(i))).unwrap_or(&empty);
                let title = u.map(|u| u.title.as_str()).unwrap_or("undefined");
                return if &m[1] == "decidable" {
                    format!("충족을 가릴 수 있는 기준인가 — {title}: {}", cell(r, 0))
                } else {
                    format!("확인 방법을 실행할 수 있는가 — {title}: {}", cell(r, 1))
                };
            }
        }
    }
    name.to_string()
}

pub struct Decision {
    pub allow: bool,
    pub reasons: Vec<String>,
    /// 확률 표의 줄
    pub table: Vec<String>,
}

/// 모든 Noul이 예면 허용. scope 질문은 거부 이유의 표시에만 쓴다.
pub fn decide(answers: &Value, questions: &Value, jev: &Value, ctx: &Context) -> Result<Decision, String> {
    let number = |k: &str| jev.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN);
    let (yes, no) = (number("yes"), number("no"));
    let empty = Map::new();
    let mut rows = Vec::new();
    for name in questions.as_object().unwrap_or(&empty).keys() {
        let p = answers.get(name).and_then(|a| a.get("noul")).and_then(Value::as_f64).ok_or("Cannot read properties of undefined (reading 'noul')")?;
        rows.push((name.as_str(), p, read_noul(p, yes, no)));
    }
    let mut reasons = Vec::new();
    for &(name, p, read) in &rows {
        if read == "예" || name.starts_with("scope_") {
            continue;
        }
        let tag = match ctx {
            Context::Advice(_) => String::new(),
            Context::Report(_) => {
                let scope = TRAILING_NUMBER.captures(name).map(|c| format!("scope_{}", &c[1]));
                let out_of_scope = (name.starts_with("met_") || name.starts_with("evidence_")) && rows.iter().any(|r| Some(r.0) == scope.as_deref() && r.2 == "아니오");
                format!("{} ", if out_of_scope { FIX_OWNER } else { FIX_SELF })
            }
        };
        let word = if read == "애매" { "판단이 서지 않음" } else { "아니오" };
        reasons.push(format!("- {tag}{word} ({}): {}", to_fixed2(p), describe(name, ctx)));
    }
    let mut table = vec!["| 질문 | 확률 | 읽기 |".to_string(), "|---|---|---|".to_string()];
    table.extend(rows.iter().map(|&(name, p, read)| format!("| {} | {} | {read} |", describe(name, ctx).replace('|', "\\|"), to_fixed2(p))));
    Ok(Decision { allow: reasons.is_empty(), reasons, table })
}
