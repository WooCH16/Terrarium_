//! 함수 코퍼스 재생(scripts/parity/replay-fn.mjs --cmd). 표준입력 한 줄 {module, fn, args} → 표준출력 {"result":…} 또는 {"error":…}.
//! 값 표시: {"$u":1}은 undefined, {"$n":"NaN"}은 유한하지 않은 숫자.
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};
use terrarium_harness::jsx::{get, js_str, str_or_empty};
use terrarium_harness::port::{decision, handoff, issue_body, protocol, report, worker_env};

/// undefined 표시는 "없음"으로, 객체 안의 undefined 값은 키를 뺀다(JS에서 읽으면 둘 다 undefined).
fn decode(v: &Value) -> Option<Value> {
    match v {
        Value::Object(o) if o.contains_key("$u") => None,
        Value::Object(o) if o.contains_key("$n") => Some(Value::Null),
        Value::Object(o) => Some(Value::Object(o.iter().filter_map(|(k, x)| decode(x).map(|d| (k.clone(), d))).collect())),
        Value::Array(a) => Some(Value::Array(a.iter().map(|x| decode(x).unwrap_or(Value::Null)).collect())),
        other => Some(other.clone()),
    }
}
fn opt(v: Option<&str>) -> Value {
    v.map(Value::from).unwrap_or(Value::Null)
}

fn constant(module: &str, name: &str) -> Option<Value> {
    let v = match name {
        "STATES" => json!(protocol::STATES),
        "CANCEL_LABEL" => json!(protocol::CANCEL_LABEL),
        "DECISION_LABEL" => json!(protocol::DECISION_LABEL),
        "FIX_SELF" => json!(protocol::FIX_SELF),
        "FIX_OWNER" => json!(protocol::FIX_OWNER),
        "DECISION_LINKS_HEAD" => json!(protocol::DECISION_LINKS_HEAD),
        "OWNER_DECISION_HEAD" => json!(protocol::OWNER_DECISION_HEAD),
        "ORIGIN_ISSUE" => json!(protocol::ORIGIN_ISSUE),
        "NO_LABEL" => json!(protocol::NO_LABEL),
        "REPORT_HEAD" => json!(protocol::REPORT_HEAD),
        "REPORT_SECTIONS" => json!(protocol::REPORT_SECTIONS),
        "REPORT_TABLE" => json!(protocol::REPORT_TABLE),
        "VERDICT_HEAD" => json!(protocol::VERDICT_HEAD),
        "VERDICT_ALLOW" => json!(protocol::VERDICT_ALLOW),
        "VERDICT_REJECT" => json!(protocol::VERDICT_REJECT),
        "ALLOWED_COMMIT" => json!(protocol::ALLOWED_COMMIT),
        "REVIEWER_MODEL" => json!(protocol::REVIEWER_MODEL),
        "CHECK_HEAD" => json!(protocol::CHECK_HEAD),
        "CI_HEAD" => json!(protocol::CI_HEAD),
        "REBUILD_HEAD" => json!(protocol::REBUILD_HEAD),
        "TRAIN_RESULT_MARK" => json!(protocol::TRAIN_RESULT_MARK),
        "WORKER_MODEL" => json!(protocol::WORKER_MODEL),
        "ACTUAL_WORKER_MODEL" => json!(protocol::ACTUAL_WORKER_MODEL),
        "ISSUE_KIND" => json!(protocol::ISSUE_KIND),
        "DIFFICULTY" => json!(protocol::DIFFICULTY),
        "PUBLIC_OK" => json!(protocol::PUBLIC_OK),
        "RESULT_FIELDS" => json!(protocol::RESULT_FIELDS),
        "ENSURED_LABELS" => json!(protocol::ensured_labels()),
        "TEAMS" => json!(issue_body::TEAMS),
        "TEAM_NAMES" => Value::Object(issue_body::TEAM_NAMES.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()),
        "LABEL" => Value::Object(protocol::ensured_labels().into_iter().map(|s| (s.to_string(), json!(s))).collect()),
        _ => return None,
    };
    let _ = module;
    Some(v)
}

fn call(module: &str, f: &str, a: &[Option<Value>]) -> Result<Value, String> {
    let arg = |i: usize| a.get(i).and_then(|x| x.as_ref());
    if let Some(name) = f.strip_prefix("const:") {
        return constant(module, name).ok_or_else(|| format!("모르는 상수 {name}"));
    }
    Ok(match f {
        "plainLines" => json!(issue_body::plain_lines(&str_or_empty(arg(0)))),
        "parseTeam" => opt(issue_body::parse_team(&str_or_empty(arg(0)))),
        "parseKind" => opt(issue_body::parse_kind(&str_or_empty(arg(0)))),
        "parseDependsOn" => issue_body::parse_depends_on(&str_or_empty(arg(0))).map(|v| json!(v)).unwrap_or(Value::Null),
        "formatLine" => json!(report::format_line(arg(0))?),
        "formatReport" => json!(report::format_report(arg(0))?),
        "exitCode" => json!(report::exit_code(arg(0), arg(1))?),
        "decisionPlan" => decision::decision_plan(arg(0)),
        "decisionIssueTitle" => json!(decision::decision_issue_title(arg(0).unwrap_or(&Value::Null))),
        "decisionIssueBody" => json!(decision::decision_issue_body(arg(0).unwrap_or(&Value::Null))),
        "decisionLinksComment" => json!(decision::decision_links_comment(arg(0).unwrap_or(&Value::Null))),
        "handoffNames" => handoff::handoff_names(arg(0), arg(1), arg(2))?,
        "ownsPath" => json!(handoff::owns_path(arg(0), arg(1), arg(2))?),
        "workerEnv" => Value::Object(worker_env::worker_env(arg(0).and_then(Value::as_object).unwrap_or(&Map::new()))),
        other => return Err(format!("모르는 함수 {other}")),
    })
}

fn main() {
    let stdin = std::io::stdin();
    let out = std::io::stdout();
    let mut out = out.lock();
    for line in stdin.lock().lines() {
        let line = line.expect("stdin");
        if line.trim().is_empty() {
            continue;
        }
        let row: Value = serde_json::from_str(&line).expect("json");
        let module = js_str(get(&row, "module"));
        let f = js_str(get(&row, "fn"));
        let args: Vec<Option<Value>> = get(&row, "args").and_then(Value::as_array).map(|a| a.iter().map(decode).collect()).unwrap_or_default();
        let reply = match call(&module, &f, &args) {
            Ok(v) => json!({ "result": v }),
            Err(e) => json!({ "error": e }),
        };
        writeln!(out, "{reply}").expect("stdout");
    }
}
