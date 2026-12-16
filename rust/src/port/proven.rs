//! operator/merge-adapter.mjs 중 하달 준비가 쓰는 부분: main에 반영된 이슈와 REST 댓글 읽기.
use crate::jsx::{get, is_js_ws};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::LazyLock;

static FULL_SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{40}$").expect("regex"));
static HANDOFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h[1-9][0-9]{0,8}$").expect("regex"));
static MERGE_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^병합: 이슈 #([1-9][0-9]{0,8})$").expect("regex"));
static ALLOWED_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^허용된 커밋: ([0-9a-f]{40})[ \t]*$").expect("regex"));

/// (저장소, git 인자) → 앞뒤 공백을 뗀 stdout. 실패는 (종료 코드, 메시지).
pub type Git<'a> = &'a mut dyn FnMut(&str, &[&str]) -> Result<String, GitFail>;
#[derive(Debug)]
pub struct GitFail {
    pub status: Option<i64>,
    pub message: String,
}

/// a가 b의 조상인가. 종료 코드 1만 "아니오"이고 그 밖의 실패는 오류.
fn is_ancestor(git: Git, memo: &str, a: &str, b: &str) -> Result<bool, String> {
    match git(memo, &["merge-base", "--is-ancestor", a, b]) {
        Ok(_) => Ok(true),
        Err(e) if e.status == Some(1) => Ok(false),
        Err(e) => Err(e.message),
    }
}

/// main의 첫 부모 사슬의 병합 커밋(부모 둘, `병합: 이슈 #N`, `허용된 커밋:`)과 머지 트레인 기록(train.json)의 이슈 번호들.
pub fn proven_issues_on_main(git: Git, memo: &str, run: &str) -> Result<BTreeSet<u64>, String> {
    let out = git(memo, &["log", "--first-parent", "--format=%H%x00%P%x00%B", "-z", "refs/heads/main"]).map_err(|e| e.message)?;
    let tokens: Vec<&str> = out.split('\0').collect();
    let mut proven = BTreeSet::new();
    let mut i = 0;
    while i + 2 < tokens.len() {
        let parents: Vec<&str> = tokens[i + 1].split(' ').filter(|p| !p.is_empty()).collect();
        if parents.len() == 2 {
            let lines: Vec<&str> = tokens[i + 2].split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
            let head = MERGE_HEAD.captures(lines[0]);
            let hash = lines.iter().find_map(|l| ALLOWED_LINE.captures(l));
            if let (Some(m), Some(h)) = (head, hash) {
                if parents[1] == &h[1] {
                    proven.insert(m[1].parse().expect("최대 9자리"));
                }
            }
        }
        i += 3;
    }
    let names: Vec<String> = std::fs::read_dir(format!("{run}/handoffs"))
        .map(|d| d.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| HANDOFF.is_match(n)).collect())
        .unwrap_or_default();
    for h in names {
        let Some(d) = std::fs::read(format!("{run}/handoffs/{h}/train.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue };
        for it in get(&d, "issues").and_then(Value::as_array).into_iter().flatten() {
            let issue = get(it, "issue").and_then(Value::as_f64).filter(|n| n.fract() == 0.0 && *n > 0.0 && *n <= 9_007_199_254_740_991.0);
            let sha = get(it, "sha").and_then(Value::as_str).filter(|s| FULL_SHA.is_match(s));
            let (Some(issue), Some(sha)) = (issue, sha) else { continue };
            if is_ancestor(git, memo, sha, "refs/heads/main")? {
                proven.insert(issue as u64);
            }
        }
    }
    Ok(proven)
}

/// gh api --paginate가 페이지마다 이어 붙인 JSON 배열들을 하나로.
pub fn parse_paginated(text: &str) -> Result<Vec<Value>, String> {
    let bad = || "gh api 응답이 올바른 JSON 배열이 아닙니다.".to_string();
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < text.len() {
        let c = text[i..].chars().next().expect("글자");
        if is_js_ws(c) {
            i += c.len_utf8();
            continue;
        }
        if c != '[' {
            return Err(bad());
        }
        let (mut depth, mut in_string, mut escaped) = (0i64, false, false);
        let mut k = i;
        while k < b.len() {
            let ch = b[k];
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == b'\\' {
                    escaped = true;
                } else if ch == b'"' {
                    in_string = false;
                }
            } else if ch == b'"' {
                in_string = true;
            } else if ch == b'[' {
                depth += 1;
            } else if ch == b']' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            k += 1;
        }
        if depth != 0 {
            return Err(bad());
        }
        match crate::port::observer::parse_line(&text[i..k + 1]) {
            Some(Value::Array(part)) => out.extend(part),
            _ => return Err(bad()),
        }
        i = k + 1;
    }
    Ok(out)
}

/// REST 댓글 → 내부 모양.
pub fn normalize_rest_comments(raw: &[Value]) -> Vec<Value> {
    raw.iter()
        .filter(|c| c.is_object() || c.is_array())
        .map(|c| json!({ "id": c.get("id"), "author": { "login": c.get("user").and_then(|u| u.get("login")) }, "body": c.get("body"), "url": c.get("html_url"), "createdAt": c.get("created_at"), "updatedAt": c.get("updated_at") }))
        .collect()
}
