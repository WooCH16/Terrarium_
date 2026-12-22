//! operator/runners.mjs: 모델 선택, 난이도별 모델, 실행 명령.
use super::protocol::{DIFFICULTY, PUBLIC_OK};
use crate::jsx::{get, str_or_empty, truthy};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

/// 설정 오류인지, 공개 표시가 없어 그 이슈가 막힌 것인지 구분한다.
#[derive(Debug)]
pub enum RunnerError {
    Config(String),
    Blocked(String),
}
impl RunnerError {
    pub fn message(&self) -> &str {
        match self {
            RunnerError::Config(m) | RunnerError::Blocked(m) => m,
        }
    }
}
fn config<T>(m: String) -> Result<T, RunnerError> {
    Err(RunnerError::Config(m))
}

fn field(name: &str) -> String {
    format!(r"^[ \t]*(?:[-*][ \t]+)?{}[ \t]*:", regex::escape(name))
}
static PUBLIC_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&field(PUBLIC_OK)).expect("regex"));
static PUBLIC_YES: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("{}[ \\t]*`?예`?[ \\t]*$", field(PUBLIC_OK))).expect("regex"));
static DIFFICULTY_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("{}[ \\t]*(쉬움|어려움)", field(DIFFICULTY))).expect("regex"));

/// `공개 가능: 예` 줄이 정확히 하나이고 값이 `예`일 때만 참.
pub fn public_ok_of(body: &str) -> bool {
    let parts: Vec<&str> = body.split('\n').collect();
    let last = parts.len() - 1;
    let lines: Vec<&str> = parts.iter().enumerate().map(|(i, l)| if i < last { l.strip_suffix('\r').unwrap_or(l) } else { l }).filter(|l| PUBLIC_LINE.is_match(l)).collect();
    lines.len() == 1 && PUBLIC_YES.is_match(lines[0])
}

/// 본문의 `난이도: 쉬움|어려움`. 없거나 다른 값이면 None.
pub fn difficulty_of(body: &str) -> Option<&'static str> {
    body.split(['\n', '\r', '\u{2028}', '\u{2029}']).find_map(|line| {
        let c = DIFFICULTY_LINE.captures(line)?;
        let m = c.get(1)?;
        let next = line[m.end()..].chars().next();
        matches!(next, None | Some(' ' | '\t' | '(')).then_some(if m.as_str() == "쉬움" { "쉬움" } else { "어려움" })
    })
}

fn runners(cfg: &Value) -> Map<String, Value> {
    get(cfg, "runners").and_then(Value::as_object).cloned().unwrap_or_default()
}
fn allowed(cfg: &Value, model: &str) -> bool {
    get(cfg, "allowedModels").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(model)))
}
fn fallback_of<'a>(cfg: &'a Value, model: &str) -> Option<&'a str> {
    get(cfg, "fallback").and_then(Value::as_object).and_then(|f| f.get(model)).map(|v| v.as_str().unwrap_or(""))
}

/// 지정 모델을 쓸 수 없으면 fallback 표를 따라간다.
/// why는 CLI가 아닌 까닭(비밀값 없음)을 아는 경우 그 글을 준다. 모르면 "CLI 없음"으로 적는다.
pub fn resolve_model(requested: Option<&Value>, cfg: &Value, available: &dyn Fn(&str) -> bool, public_ok: bool, why: &dyn Fn(&str) -> Option<String>) -> Result<Value, RunnerError> {
    let Some(requested_name) = requested.and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return config(format!("모델 이름은 비어 있지 않은 문자열이어야 합니다: {}", requested.map(Value::to_string).unwrap_or_else(|| "undefined".into())));
    };
    let runners = runners(cfg);
    if !runners.contains_key(requested_name) {
        let why = if requested_name == "codex" { " (codex는 ADR 0004로 허용 목록에서 뺐습니다)" } else { "" };
        return config(format!("알 수 없는 모델입니다: {requested_name}{why}"));
    }
    let is_allowed = allowed(cfg, requested_name);
    if is_allowed && available(requested_name) {
        return Ok(json!({ "model": requested_name }));
    }
    let reason = if is_allowed { format!("{requested_name} {}", why(requested_name).unwrap_or_else(|| "CLI 없음".into())) } else { format!("{requested_name}는 허용 목록 밖입니다") };
    if fallback_of(cfg, requested_name).is_none() {
        return config(format!("{reason}, 대체 모델(fallback)도 없습니다."));
    }
    let mut tried: Vec<(String, Option<String>)> = Vec::new();
    let labels = |tried: &[(String, Option<String>)]| tried.iter().map(|(m, cause)| format!("{m}({})", cause.as_deref().unwrap_or("쓸 수 없음"))).collect::<Vec<_>>();
    let mut skipped: Vec<String> = Vec::new();
    let mut seen = vec![requested_name.to_string()];
    let mut cur = requested_name.to_string();
    while let Some(next) = fallback_of(cfg, &cur).map(str::to_string) {
        if seen.contains(&next) {
            if tried.is_empty() {
                tried.push((next, None));
            }
            break;
        }
        seen.push(next.clone());
        cur.clone_from(&next);
        if !allowed(cfg, &next) || !runners.contains_key(&next) {
            tried.push((next, None));
            continue;
        }
        if !available(&next) {
            let cause = why(&next);
            tried.push((next, cause));
            continue;
        }
        if runners[&next].get("publicOnly") == Some(&Value::Bool(true)) && !public_ok {
            skipped.push(format!("{next}({PUBLIC_OK} 표시 없음)"));
            continue;
        }
        let mut out = json!({ "model": next, "replacedFrom": requested_name, "reason": reason });
        if !tried.is_empty() || !skipped.is_empty() {
            out["skipped"] = json!(labels(&tried).into_iter().chain(skipped.iter().cloned()).collect::<Vec<_>>());
        }
        return Ok(out);
    }
    if !skipped.is_empty() {
        let all: Vec<String> = labels(&tried).into_iter().chain(skipped).collect();
        return Err(RunnerError::Blocked(format!("{reason}, 대체할 수 있는 모델이 없습니다(건너뜀: {}).", all.join(", "))));
    }
    let guess = if tried.iter().all(|(_, cause)| cause.is_some()) { "" } else { "(허용 목록 밖이거나 CLI 없음)" };
    let names: Vec<String> = tried.iter().map(|(m, cause)| cause.as_ref().map(|c| format!("{m}({c})")).unwrap_or_else(|| m.clone())).collect();
    config(format!("{reason}, 대체 모델 {}도 쓸 수 없습니다{guess}.", names.join(", ")))
}

/// 난이도별 모델(tiers)이 있으면 그 ID, 아니면 기본 modelId.
pub fn model_id_for(cfg: &Value, model: &str, difficulty: Option<&str>) -> Option<Value> {
    let r = runners(cfg).remove(model)?;
    let tier = difficulty.filter(|d| !d.is_empty()).and_then(|d| r.get("tiers").and_then(|t| t.get(d))).filter(|v| truthy(Some(v)));
    tier.or_else(|| r.get("modelId").filter(|v| truthy(Some(v)))).cloned()
}

pub struct RunnerCommand {
    pub bin: String,
    /// None은 값이 정해지지 않은 자리(원본의 undefined)
    pub args: Vec<Option<String>>,
    pub model_id: Option<Value>,
}
pub fn runner_command(model: &str, worktree: Option<&str>, prompt_file: Option<&str>, log_file: Option<&str>, difficulty: Option<&str>, cfg: &Value) -> Result<RunnerCommand, RunnerError> {
    let runners = runners(cfg);
    let Some(r) = runners.get(model) else { return config(format!("알 수 없는 모델입니다: {model}")) };
    if !allowed(cfg, model) {
        return config(format!("허용 목록 밖의 모델은 실행할 수 없습니다: {model}"));
    }
    let command: Vec<String> = get(r, "command").and_then(Value::as_array).map(|a| a.iter().map(|x| str_or_empty(Some(x))).collect()).unwrap_or_default();
    let Some((bin, rest)) = command.split_first() else { return config(format!("runners.{model}.command가 비어 있습니다.")) };
    let id = model_id_for(cfg, model, difficulty);
    let has_tiers = truthy(get(r, "tiers"));
    let args = rest
        .iter()
        .map(|t| match t.as_str() {
            "{worktree}" => worktree.map(str::to_string),
            "{promptFile}" => prompt_file.map(str::to_string),
            "{logFile}" if log_file.is_some() => log_file.map(str::to_string),
            _ if has_tiers && get(r, "modelId").and_then(Value::as_str) == Some(t) => id.as_ref().map(|v| str_or_empty(Some(v))),
            _ => Some(t.clone()),
        })
        .collect();
    Ok(RunnerCommand { bin: bin.clone(), args, model_id: id })
}
