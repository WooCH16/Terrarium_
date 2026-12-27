//! 모든 프로젝트 화면(app/tower/projects.js)이 쓰는 실행 폴더 하나의 상태. 하네스 기록만 읽는다. GitHub는 고른 프로젝트의 이슈 제목에만 부른다.
use super::flow::team_name;
use super::services::is_repo_name;
use super::status::{is_handoff, read_handoffs, safe_int, Alive, Gh};
use crate::jsx::{get, truthy};
use crate::port::remote;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

/// 최근 하달만 읽는다. 동시에 도는 하달은 많아야 4개다(ADR 0019).
const RECENT: usize = 8;
/// 하달 폴더가 생기고 세션 기록이 아직 없을 때 시작하는 중으로 보는 시간
const STARTING_MS: i64 = 120_000;

fn config(run: &str) -> Value {
    std::fs::read(format!("{run}/harness.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}
fn number(name: &str) -> u64 {
    name[1..].parse().unwrap_or(0)
}
/// 최근 것이 아닌 하달의 이름(다시 읽지 않는다)
fn older(run: &str) -> HashSet<String> {
    let mut names: Vec<String> = std::fs::read_dir(format!("{run}/handoffs")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| is_handoff(n)).collect();
    names.sort_by_key(|n| std::cmp::Reverse(number(n)));
    names.split_off(names.len().min(RECENT)).into_iter().collect()
}
fn just_made(run: &str, name: &str, now: i64) -> bool {
    let made = std::fs::metadata(format!("{run}/handoffs/{name}")).and_then(|m| m.modified()).ok();
    made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|t| now - (t.as_millis() as i64) < STARTING_MS)
}

/// 하달 하나: 상태(run·ask·stop·done), 멈춘 까닭, 워커, 이슈마다의 상태. taken(뒤의 하달이 다시 맡은 이슈)은 뺀다.
fn view(run: &str, h: &Value, now: i64, taken: &BTreeMap<i64, &'static str>) -> (Value, BTreeMap<i64, &'static str>) {
    let on = |k: &str| truthy(get(h, k));
    let dispatch = &h["dispatch"];
    let research = h["mode"] == "research";
    let recorded: Vec<&Value> = h["workers"].as_array().into_iter().flatten().filter(|w| safe_int(w.get("issue")).is_none_or(|n| !taken.contains_key(&n))).collect();
    let over = on("endedAt") || on("stopped") || on("orphaned");
    let name = h["name"].as_str().unwrap_or("");
    let running = on("running") || (!over && just_made(run, name, now));
    let worker = |w: &Value| match (w["done"] == true, w["status"].as_str()) {
        (false, _) => if running { "doing" } else { "hold" },
        (true, Some("완료")) => "done",
        (true, Some("결정필요")) => if running { "doing" } else { "ask" },
        _ => "stuck",
    };
    let any = |state: &str| recorded.iter().any(|w| worker(w) == state);
    let (state, trouble) = if running {
        ("run", None)
    } else if on("stopped") {
        ("stop", Some("stopped"))
    } else if !over || on("orphaned") {
        // 다른 컴퓨터에서 도는 하달은 이 PC의 연결만 끊겼을 수 있다(문제 기록 82)
        ("stop", Some(if remote::unreceived(run, name) { "unreceived" } else { "died" }))
    } else if any("ask") {
        ("ask", None)
    } else if dispatch["sessionOk"] == false {
        ("stop", Some("failed"))
    } else if any("stuck") {
        ("stop", Some("worker"))
    } else {
        ("done", None)
    };
    let left_out: HashSet<i64> = dispatch["excluded"].as_array().into_iter().flatten().filter_map(|x| safe_int(x.get("issue"))).collect();
    let rest = match state {
        "run" => "next",
        "done" if research => "done",
        "done" => "none", // 끝났는데 워커 기록이 없다: 한 척하지 않는다
        _ => "hold",
    };
    let mut issues: BTreeMap<i64, &'static str> = BTreeMap::new();
    for list in [&dispatch["requested"], &h["issues"]] {
        issues.extend(list.as_array().into_iter().flatten().filter_map(|n| safe_int(Some(n))).filter(|n| !left_out.contains(n) && !taken.contains_key(n)).map(|n| (n, rest)));
    }
    issues.extend(recorded.iter().filter_map(|w| Some((safe_int(w.get("issue"))?, worker(w)))));
    let workers: Vec<Value> = recorded.iter().map(|w| json!({ "issue": w["issue"], "model": w.get("actualModel").unwrap_or(&w["model"]), "state": worker(w) })).collect();
    let team = match h["team"].as_str() {
        Some(t) => json!(team_name(t).unwrap_or(t)),
        None => if research { json!("조사") } else { Value::Null },
    };
    (json!({ "name": name, "team": team, "state": state, "trouble": trouble, "startedAt": h["startedAt"], "workers": workers }), issues)
}

/// 마지막 하달과, 더 앞의 하달이 아직 돌면 거기까지 본다. 그보다 앞의 것은 끝내지 못한 이슈를 뒤의 하달이 다시 맡지 않았을 때만 남긴다
/// (하달 여러 개가 동시에 돌면 막힌 것이 뒤의 하달에 가려진다).
pub fn read_project(run: &str, alive: Alive, now: i64) -> Value {
    let all: Vec<Value> = read_handoffs(run, alive, Some(&older(run))).into_iter().filter(|h| h.get("skipped").is_none()).collect();
    let last = all.iter().rposition(|h| view(run, h, now, &BTreeMap::new()).0["state"] == "run").unwrap_or(0);
    let mut handoffs = Vec::new();
    let mut taken: BTreeMap<i64, &'static str> = BTreeMap::new();
    let mut issues: BTreeMap<i64, &'static str> = BTreeMap::new();
    for (at, record) in all.iter().enumerate() {
        let (h, own) = view(run, record, now, &taken);
        if at <= last || (h["state"] != "done" && !own.is_empty()) {
            issues.extend(own.clone());
            handoffs.push(h);
        }
        taken.extend(own);
    }
    let state = ["ask", "stop", "run"].into_iter().find(|s| handoffs.iter().any(|h| h["state"] == *s)).unwrap_or("wait");
    json!({
        "path": run,
        "project": config(run).get("projectName").filter(|v| v.is_string()),
        "state": state,
        "handoffs": handoffs,
        "issues": issues.into_iter().map(|(number, state)| json!({ "number": number, "state": state })).collect::<Vec<_>>(),
    })
}

/// 보이는 이슈의 제목. 최근 목록에 없는 옛 이슈도 있어 번호로 묻는다. GitHub를 한 번만 부른다.
pub fn read_titles(run: &str, numbers: &[Value], gh: Gh) -> Result<Value, String> {
    let numbers: Vec<i64> = numbers.iter().filter_map(|n| safe_int(Some(n))).filter(|n| *n > 0).take(100).collect();
    if numbers.is_empty() {
        return Ok(json!([]));
    }
    let config = config(run);
    let repo = config["designatedRepo"].as_str().filter(|r| is_repo_name(r)).ok_or("지정 저장소를 읽지 못했습니다.")?;
    let (owner, name) = repo.split_once('/').unwrap_or_default();
    let asks: String = numbers.iter().map(|n| format!("i{n}: issueOrPullRequest(number: {n}) {{ ... on Issue {{ title }} ... on PullRequest {{ title }} }} ")).collect();
    let query = format!("query=query {{ repository(owner: \"{owner}\", name: \"{name}\") {{ {asks}}} }}");
    let out: Value = serde_json::from_str(&gh(&["api", "graphql", "-f", &query].map(String::from))?).map_err(|e| e.to_string())?;
    let found = &out["data"]["repository"];
    Ok(numbers.iter().filter_map(|n| Some(json!({ "number": n, "title": found[format!("i{n}")]["title"].as_str()? }))).collect())
}

#[cfg(test)]
#[path = "projects_tests.rs"]
mod app_tests;
