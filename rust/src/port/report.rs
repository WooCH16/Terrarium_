//! operator/report.mjs: 보고 줄과 종료 코드. 인자는 JS처럼 아무 값이나 올 수 있어 Value로 받는다(None은 undefined).
use super::protocol::{NO_LABEL, STATES};
use crate::jsx::{get, js_str, utf16_prefix};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static BAD_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Cc}\x{2028}\x{2029}|]").expect("regex"));
const BLOCKING: [&str; 5] = ["막힘", "보류", "거부목록", "대기", "결정대기"];
const MAX_SAFE: f64 = 9_007_199_254_740_991.0;

/// 오류 메시지에 넣을 값: JSON.stringify(String(value)).slice(0, 40)
fn show(v: Option<&Value>) -> String {
    utf16_prefix(&serde_json::to_string(&js_str(v)).expect("string"), 40)
}

fn check_state(state: Option<&Value>) -> Result<(), String> {
    match state {
        Some(Value::String(s)) if s == NO_LABEL || STATES.contains(&s.as_str()) => Ok(()),
        other => Err(format!("알 수 없는 상태입니다: {}", show(other))),
    }
}

fn check_row(row: Option<&Value>) -> Result<(), String> {
    match row {
        Some(Value::Object(_)) | Some(Value::Array(_)) => Ok(()),
        other => Err(format!("행은 객체여야 합니다: {}", show(other))),
    }
}

/// "#번호 | 상태 | url"
pub fn format_line(row: Option<&Value>) -> Result<String, String> {
    check_row(row)?;
    let r = row.expect("checked");
    let (number, state, url) = (get(r, "number"), get(r, "state"), get(r, "url"));
    check_state(state)?;
    let n = number.and_then(Value::as_f64).filter(|f| f.fract() == 0.0 && f.abs() <= MAX_SAFE && *f > 0.0);
    let Some(n) = n else { return Err(format!("번호는 양의 정수여야 합니다: {}", show(number))) };
    let url_ok = matches!(url, Some(Value::String(u)) if !u.is_empty() && !BAD_URL.is_match(u));
    if !url_ok {
        return Err(format!("url은 제어 문자·줄바꿈·| 가 없는 비어 있지 않은 문자열이어야 합니다: {}", show(url)));
    }
    Ok(format!("#{} | {} | {}", n as i64, js_str(state), js_str(url)))
}

pub fn format_report(rows: Option<&Value>) -> Result<String, String> {
    let Some(Value::Array(a)) = rows else { return Err("rows는 배열이어야 합니다".into()) };
    let lines: Result<Vec<String>, String> = a.iter().map(|r| format_line(Some(r))).collect();
    Ok(lines?.join("\n"))
}

/// 우선순위: failure(2) > stopped(3) > 막힘·보류·거부목록·대기(1) > 0. flags None은 {}.
pub fn exit_code(rows: Option<&Value>, flags: Option<&Value>) -> Result<i64, String> {
    let flags = match flags {
        None => None,
        Some(Value::Object(o)) => Some(o),
        Some(_) => return Err("flags는 객체여야 합니다".into()),
    };
    if let Some(o) = flags {
        for key in ["failure", "stopped"] {
            if o.get(key).is_some_and(|v| !v.is_boolean()) {
                return Err(format!("flags.{key}는 boolean이어야 합니다"));
            }
        }
        if o.get("failure") == Some(&Value::Bool(true)) {
            return Ok(2);
        }
        if o.get("stopped") == Some(&Value::Bool(true)) {
            return Ok(3);
        }
    }
    let Some(Value::Array(list)) = rows else { return Err("rows는 배열이어야 합니다".into()) };
    for row in list {
        check_row(Some(row))?;
        check_state(get(row, "state"))?;
    }
    Ok(i64::from(list.iter().any(|r| matches!(get(r, "state"), Some(Value::String(s)) if BLOCKING.contains(&s.as_str())))))
}
