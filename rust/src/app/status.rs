//! 실행 폴더의 handoffs/, advice-log.jsonl, guard.log와 지정 저장소의 이슈를 읽는다. 읽기만 한다.
use crate::jsx::{get, js_str, js_trim, utf16_prefix};
use crate::port::sys;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;

pub const STATE_LABELS: [&str; 12] = ["진행중", "리뷰대기", "미완료", "허용됨", "반영됨", "보류", "막힘", "대기", "거부목록", "취소", "결정대기", "결정필요"];
pub const TEAMS: [&str; 5] = ["dev", "design", "tester", "plan", "sec"];

/// Number.isSafeInteger
pub fn safe_int(v: Option<&Value>) -> Option<i64> {
    let f = v?.as_f64()?;
    (f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_991.0).then_some(f as i64)
}
pub fn is_handoff(name: &str) -> bool {
    name.strip_prefix('h').is_some_and(|n| !n.starts_with('0') && !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}
/// pid가 살아 있는가(양의 정수만).
pub fn pid_alive(pid: &Value) -> bool {
    match pid.as_f64() {
        Some(f) if f.fract() == 0.0 && f > 0.0 => f <= u32::MAX as f64 && crate::job::process_alive(f as u32),
        _ => false,
    }
}
pub type Alive<'a> = &'a dyn Fn(&Value) -> bool;

fn read_text(file: &str) -> Option<String> {
    std::fs::read(file).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l))
}
/// JSON.parse(파일). BOM이 있으면 원본처럼 실패한다.
fn read_json(file: &str) -> Option<Value> {
    serde_json::from_str(&read_text(file)?).ok()
}
fn truthy_value(v: &Value) -> bool {
    crate::jsx::truthy(Some(v))
}
fn read_json_lines(file: &str, max: usize) -> Vec<Value> {
    let Some(text) = read_text(file) else { return Vec::new() };
    let all: Vec<&str> = lines(&text).filter(|l| !l.is_empty()).collect();
    all[all.len().saturating_sub(max)..].iter().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(truthy_value).collect()
}

fn nums(v: Option<&Value>) -> Vec<Value> {
    v.and_then(Value::as_array).into_iter().flatten().filter(|n| safe_int(Some(n)).is_some_and(|i| i > 0)).cloned().collect()
}
fn string_or_null(v: Option<&Value>) -> Value {
    v.filter(|v| v.is_string()).cloned().unwrap_or(Value::Null)
}
fn read_dispatch(file: &str) -> Value {
    let Some(d) = read_json(file).filter(Value::is_object) else { return Value::Null };
    let team = get(&d, "team").and_then(Value::as_str).filter(|t| TEAMS.contains(t));
    let excluded: Vec<Value> = get(&d, "excluded")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|x| safe_int(get(x, "issue")).is_some())
        .map(|x| {
            let reason = get(x, "reason").filter(|r| !r.is_null()).map(|r| js_str(Some(r))).unwrap_or_default();
            json!({ "issue": x["issue"], "reason": utf16_prefix(&reason, 20) })
        })
        .collect();
    let base = get(&d, "base").and_then(Value::as_str).filter(|b| is_handoff(b));
    let live = match get(&d, "live").filter(|v| !v.is_null()) {
        Some(v) => Value::Array(nums(Some(v))),
        None => Value::Null,
    };
    json!({
        "team": team,
        "mode": if get(&d, "mode").and_then(Value::as_str) == Some("research") { "research" } else { "work" },
        "requested": nums(get(&d, "requested")),
        "live": live,
        "excluded": excluded,
        "base": base,
        "startedAt": string_or_null(get(&d, "startedAt")),
        "endedAt": string_or_null(get(&d, "endedAt")),
        "sessionOk": get(&d, "sessionOk").filter(|v| v.is_boolean()),
    })
}

/// workers.jsonl을 이슈마다 하나로 모은다. 파일이 없으면 null(모름).
fn read_workers(file: &str) -> Value {
    let Some(text) = read_text(file) else { return Value::Null };
    let mut list: Vec<(i64, Value)> = Vec::new();
    for line in lines(&text) {
        if js_trim(line).is_empty() {
            continue;
        }
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        let event = get(&e, "event").and_then(Value::as_str);
        let Some(issue) = safe_int(get(&e, "issue")).filter(|_| matches!(event, Some("start" | "end"))) else { continue };
        let at = match list.iter().position(|(n, _)| *n == issue) {
            Some(at) => at,
            None => {
                list.push((issue, json!({ "issue": e["issue"], "started": false, "done": false, "model": null, "attempts": null, "status": null })));
                list.len() - 1
            }
        };
        let w = &mut list[at].1;
        let model = get(&e, "model").filter(|m| m.is_string());
        if event == Some("start") {
            w["started"] = json!(true);
            w["done"] = json!(false);
            if let Some(m) = model {
                w["model"] = m.clone();
            }
        } else {
            w["done"] = json!(true);
            w["status"] = string_or_null(get(&e, "status"));
            w["attempts"] = get(&e, "attempts").filter(|a| safe_int(Some(a)).is_some()).cloned().unwrap_or(Value::Null);
            if let Some(m) = model {
                w["model"] = m.clone();
            }
            if let Some(m) = get(&e, "actualModel").filter(|m| m.is_string()) {
                w["actualModel"] = m.clone();
            }
        }
    }
    Value::Array(list.into_iter().map(|x| x.1).filter(|w| w["started"] == json!(true)).collect())
}

fn mtime_iso(dir: &str) -> String {
    let ms = std::fs::metadata(dir).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
    sys::iso_from_ms(ms)
}

/// skip: 다시 읽지 않을 하달(관제탑 흐름이 이미 끝난 것으로 본 것).
pub fn read_handoffs(run: &str, alive: Alive, skip: Option<&HashSet<String>>) -> Vec<Value> {
    let dir = format!("{run}/handoffs");
    let mut names: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| is_handoff(n)).collect();
    names.sort();
    // 번호가 큰 것부터
    names.sort_by(|a, b| b[1..].parse::<f64>().unwrap_or(0.0).total_cmp(&a[1..].parse::<f64>().unwrap_or(0.0)));
    names
        .into_iter()
        // 원격 하달은 폴더가 먼저 생기고 팀·이슈는 잠시 뒤 그쪽에서 온다. 화면은 칸을 만들 때의 값으로 이름을 정하므로 그때까지 보이지 않게 한다
        .filter(|name| {
            let has = |f: &str| Path::new(&format!("{dir}/{name}/{f}")).exists();
            !has("remote.json") || ["dispatch.json", "session.json", "stopped.json"].iter().any(|f| has(f))
        })
        .map(|name| {
            if skip.is_some_and(|s| s.contains(&name)) {
                return json!({ "name": name, "running": false, "skipped": true });
            }
            let d = format!("{dir}/{name}");
            let session = read_json(&format!("{d}/session.json")).filter(|v| crate::jsx::truthy(Some(v)));
            let dispatch = read_dispatch(&format!("{d}/dispatch.json"));
            let s = session.clone().unwrap_or(Value::Null);
            let field = |v: &Value, k: &str| get(v, k).filter(|x| !x.is_null()).cloned();
            let mut recorded: Vec<Value> = ["pid", "driverPid"].iter().filter_map(|k| field(&s, k)).collect();
            recorded.extend(get(&s, "pids").and_then(Value::as_array).into_iter().flatten().filter(|p| !p.is_null()).cloned());
            let open = session.is_some() && !get(&s, "endedAt").is_some_and(truthy_value);
            let stopped = Path::new(&format!("{d}/stopped.json")).exists();
            let running = open && recorded.iter().any(alive);
            // Pi로 띄운 오퍼레이터는 모델이 적혀 있다
            let model = field(&s, "model");
            let mut out = json!({
                "name": name,
                "issues": field(&s, "issues").or_else(|| field(&dispatch, "live")).unwrap_or_else(|| json!([])),
                "mode": field(&s, "mode").or_else(|| field(&dispatch, "mode")),
                "team": field(&dispatch, "team"),
                "dispatch": dispatch,
                "workers": read_workers(&format!("{d}/workers.jsonl")),
                "startedAt": field(&s, "startedAt").or_else(|| field(&dispatch, "startedAt")),
                "endedAt": field(&s, "endedAt").or_else(|| field(&dispatch, "endedAt")),
                "stoppedAt": field(&s, "stoppedAt"),
                "stopped": stopped,
                "running": running,
                "orphaned": open && !stopped && !recorded.is_empty() && !running,
                "modified": mtime_iso(&d),
            });
            if let Some(m) = model {
                out["model"] = m;
            }
            out
        })
        .collect()
}

/// 없는 칸(undefined)은 빼고 담는다.
fn picked(v: &Value, fields: &[(&str, &str)]) -> Value {
    let mut out = serde_json::Map::new();
    for (name, from) in fields {
        if let Some(x) = get(v, from) {
            out.insert((*name).into(), x.clone());
        }
    }
    Value::Object(out)
}

pub fn read_advice(run: &str, max: usize) -> Vec<Value> {
    let mut out: Vec<Value> = read_json_lines(&format!("{run}/advice-log.jsonl"), max)
        .iter()
        .map(|a| {
            let mut o = picked(a, &[("time", "time"), ("adviceId", "adviceId"), ("verdict", "verdict")]);
            let sha = get(a, "sha256").filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default();
            o["sha"] = json!(utf16_prefix(&sha, 8));
            if let Some(x) = get(a, "attempt") {
                o["attempt"] = x.clone();
            }
            o
        })
        .collect();
    out.reverse();
    out
}

pub fn read_guard(run: &str, max: usize) -> Value {
    let rows = read_json_lines(&format!("{run}/guard.log"), max);
    let refused: Vec<&Value> = rows.iter().filter(|r| get(r, "allow") == Some(&Value::Bool(false))).collect();
    let mut denied: Vec<Value> = refused[refused.len().saturating_sub(10)..]
        .iter()
        .map(|r| {
            let mut o = picked(r, &[("time", "time")]);
            o["who"] = get(r, "agent_type").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| json!("coordinator"));
            if let Some(t) = get(r, "tool_name") {
                o["tool"] = t.clone();
            }
            let reason = get(r, "reason").filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default();
            o["reason"] = json!(utf16_prefix(&reason, 200));
            o
        })
        .collect();
    denied.reverse();
    json!({ "total": rows.len(), "denied": denied })
}

pub type Gh<'a> = &'a dyn Fn(&[String]) -> Result<String, String>;

fn read_issues(repo: &str, gh: Gh) -> Result<Vec<Value>, String> {
    let args: Vec<String> = ["issue", "list", "--repo", repo, "--state", "all", "--limit", "50", "--json", "number,title,state,labels,updatedAt,url"].iter().map(|a| a.to_string()).collect();
    let list: Value = serde_json::from_str(&gh(&args)?).map_err(|e| e.to_string())?;
    let mut out: Vec<Value> = list
        .as_array()
        .ok_or("list.map is not a function")?
        .iter()
        .map(|i| {
            let label = get(i, "labels").and_then(Value::as_array).into_iter().flatten().filter_map(|l| get(l, "name").and_then(Value::as_str)).find(|n| STATE_LABELS.contains(n)).unwrap_or("라벨 없음");
            let mut o = picked(i, &[("number", "number"), ("title", "title")]);
            o["open"] = json!(get(i, "state").and_then(Value::as_str) == Some("OPEN"));
            for k in ["url", "updatedAt"] {
                if let Some(x) = get(i, k) {
                    o[k] = x.clone();
                }
            }
            o["label"] = json!(label);
            o
        })
        .collect();
    out.sort_by(|a, b| b["number"].as_f64().unwrap_or(0.0).total_cmp(&a["number"].as_f64().unwrap_or(0.0)));
    Ok(out)
}

pub fn read_status(run: &str, gh: Gh, alive: Alive) -> Result<Value, String> {
    let file = format!("{run}/harness.json");
    if !Path::new(&file).exists() {
        return Err(format!("실행 폴더가 아닙니다(harness.json 없음): {run}"));
    }
    let cfg: Value = serde_json::from_str(&read_text(&file).unwrap_or_default()).map_err(|e| e.to_string())?;
    let repo = js_str(get(&cfg, "designatedRepo"));
    let (issues, error) = match read_issues(&repo, gh) {
        Ok(list) => (list, None),
        Err(e) => (Vec::new(), Some(utf16_prefix(&e, 300))),
    };
    let mut out = picked(&cfg, &[("repo", "designatedRepo")]);
    out["project"] = get(&cfg, "projectName").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| json!("memo"));
    out["issues"] = Value::Array(issues);
    out["issuesError"] = json!(error);
    out["handoffs"] = Value::Array(read_handoffs(run, alive, None));
    out["advice"] = Value::Array(read_advice(run, 10));
    out["guard"] = read_guard(run, 200);
    Ok(out)
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod app_tests;
