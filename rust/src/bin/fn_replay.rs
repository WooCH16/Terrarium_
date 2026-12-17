//! 함수 코퍼스 재생(scripts/parity/replay-fn.mjs --cmd). 표준입력 한 줄 {module, fn, args} → 표준출력 {"result":…} 또는 {"error":…}.
//! 값 표시: {"$u":1}은 undefined, {"$n":"NaN"}은 유한하지 않은 숫자.
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};
use std::time::Duration;

#[path = "replay/app.rs"]
mod app_replay;
#[path = "replay/stage3.rs"]
mod stage3;
use terrarium_harness::jsx::{get, js_str, str_or_empty};
use terrarium_harness::port::{config, decision, env_file, github_flow, handoff, issue_body, protocol, report, worker_env, worker_slots};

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
        "ENV_PASS" => sorted(worker_env::ENV_PASS),
        "ENV_PASS_PREFIX" => sorted(&worker_env::ENV_PASS_PREFIX),
        "TEAM_NAMES" => Value::Object(issue_body::TEAM_NAMES.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()),
        "LABEL" => Value::Object(protocol::ensured_labels().into_iter().map(|s| (s.to_string(), json!(s))).collect()),
        _ => return None,
    };
    let _ = module;
    Some(v)
}

fn call(module: &str, f: &str, a: &[Option<Value>]) -> Result<Value, String> {
    let arg = |i: usize| a.get(i).and_then(|x| x.as_ref());
    if module == "app" {
        return app_replay::call(f, a);
    }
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
        "loadOperatorConfig" => config::load_operator_config(&str_or_empty(arg(0)), arg(1).and_then(|o| get(o, "run")).and_then(Value::as_str))?,
        "readSecret" => {
            let o = arg(1).cloned().unwrap_or(Value::Null);
            let env = get(&o, "env").and_then(Value::as_object).map(|e| e.iter().map(|(k, v)| (k.clone(), js_str(Some(v)))).collect()).unwrap_or_default();
            let text = |k: &str| get(&o, k).and_then(Value::as_str);
            env_file::read_secret(&str_or_empty(arg(0)), &env, text("run"), text("harnessDir"))?.map(|s| json!({ "value": s.value, "source": s.source })).unwrap_or(Value::Null)
        }
        "autoLimit" => {
            let o = arg(0).cloned().unwrap_or(Value::Null);
            let n = |v: &Value, k: &str| get(v, k).and_then(Value::as_f64).unwrap_or(0.0);
            let s = get(&o, "stats").cloned().unwrap_or(Value::Null);
            let stats = worker_slots::Stats { count: n(&s, "count") as usize, mem_bytes: n(&s, "memBytes"), cpu_pct: n(&s, "cpuPct") };
            json!(worker_slots::auto_limit(n(&o, "cores") as usize, n(&o, "totalMem"), n(&o, "freeMem"), n(&o, "running"), stats))
        }
        "learnedFile" => {
            let run = scratch("worker-resources.json", &str_or_empty(arg(0)));
            let s = worker_slots::learned(&run);
            json!({ "count": s.count, "memBytes": number(s.mem_bytes), "cpuPct": number(s.cpu_pct) })
        }
        "recordSampleFile" => {
            let run = scratch("worker-resources.json", &str_or_empty(arg(0)));
            let s = arg(1).cloned().unwrap_or(Value::Null);
            let n = |k: &str| get(&s, k).and_then(Value::as_f64).unwrap_or(0.0);
            let sample = worker_slots::Sample { mem_bytes: n("memBytes"), cpu_pct: n("cpuPct"), n: n("n") as u64 };
            worker_slots::record_sample(&run, &sample, arg(2).and_then(Value::as_i64).unwrap_or(0))?;
            json!(std::fs::read_to_string(worker_slots::stats_file(&run)).map_err(|e| e.to_string())?)
        }
        "readSettingFile" => {
            let run = scratch("worker-limit.json", &str_or_empty(arg(0)));
            worker_slots::read_setting(&run).map(Value::from).unwrap_or_else(|| json!("auto"))
        }
        "writeSettingFile" => {
            let run = scratch("worker-limit.json", "");
            let value = match arg(0) {
                Some(Value::String(s)) if s == "auto" => None,
                v => Some(v.and_then(Value::as_f64).filter(|f| f.fract() == 0.0).map(|f| f as i64).unwrap_or(-1)),
            };
            worker_slots::write_setting(&run, value)?;
            json!(std::fs::read_to_string(worker_slots::setting_file(&run)).map_err(|e| e.to_string())?)
        }
        "ONE_LINE" => json!(github_flow::one_line(&js_str(arg(0)))),
        "targetOf" => github_flow::target_of(arg(0).unwrap_or(&Value::Null)).map(|(repo, remote)| json!({ "repo": repo, "remote": remote })).unwrap_or(Value::Null),
        "ciWait" | "trainWait" => {
            let env = arg(0).and_then(Value::as_object).map(|e| e.iter().map(|(k, v)| (k.clone(), js_str(Some(v)))).collect()).unwrap_or_default();
            let (wait, poll) = if f == "ciWait" { github_flow::ci_wait(&env) } else { github_flow::train_wait(&env) };
            let ms = |d: std::time::Duration| number(d.as_nanos() as f64 / 1e6);
            json!({ "waitMs": ms(wait), "pollMs": ms(poll) })
        }
        "readChecks" => github_flow::checks_from(&str_or_empty(arg(0))),
        "findPrGh" | "readChecksGh" | "hasWorkflowGh" => gh_case(f, a),
        "remoteShaGit" => {
            let rgit = github_flow::RemoteGit::new(std::env::vars().collect(), Duration::from_secs(60));
            outcome(github_flow::remote_sha(&rgit, &str_or_empty(arg(0)), &str_or_empty(arg(1)), &str_or_empty(arg(2))).map(|s| json!(s)).map_err(|_| ()))
        }
        "readRunConfig" => {
            let run = scratch_dir("run");
            if let Some(Value::String(content)) = arg(0) {
                std::fs::write(format!("{run}/harness.json"), content).map_err(|e| e.to_string())?;
            }
            let env = [("HARNESS_RUN_DIR".to_string(), run)].into_iter().collect();
            outcome(github_flow::read_run(&env).map(|(_, config)| config).map_err(|_| ()))
        }
        "nextHandoffIn" => {
            let run = scratch_dir("handoff");
            for t in arg(0).and_then(Value::as_array).into_iter().flatten() {
                std::fs::create_dir_all(format!("{run}/handoffs/{}", js_str(Some(t)))).map_err(|e| e.to_string())?;
            }
            json!(handoff::next_handoff(&run).map_err(|e| e.to_string())?)
        }
        "acquireSlotIn" => acquire_case(a)?,
        other => return stage3::call(other, a).ok_or_else(|| format!("모르는 함수 {other}")),
    })
}

/// 정수면 정수로(JSON.stringify와 같은 모양).
fn number(f: f64) -> Value {
    if f.fract() == 0.0 { json!(f as i64) } else { json!(f) }
}
fn sorted(list: &[&str]) -> Value {
    let mut v = list.to_vec();
    v.sort_unstable();
    json!(v)
}
fn outcome(r: Result<Value, ()>) -> Value {
    match r {
        Ok(v) => json!({ "value": v }),
        Err(()) => json!({ "threw": true }),
    }
}
/// 이 실행에서만 쓰는 임시 폴더의 뿌리(끝날 때 지운다).
fn scratch_root() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("fn-replay-{}", std::process::id()))
}
/// 부를 때마다 새 빈 폴더.
fn scratch_dir(tag: &str) -> String {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = scratch_root().join(format!("{tag}-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).expect("임시 폴더");
    dir.to_string_lossy().replace('\\', "/")
}

/// 가짜 gh를 거치는 호출: [응답, 가짜 gh 경로, [base, head, sha, state, number]]. 결과에 받은 인자도 싣는다.
fn gh_case(f: &str, a: &[Option<Value>]) -> Value {
    let at = |i: usize| a.get(i).and_then(|x| x.as_ref());
    let log = format!("{}/gh.log", scratch_dir("gh"));
    let mut env: github_flow::Env = std::env::vars().collect();
    env.insert("HARNESS_GH_BIN".into(), str_or_empty(at(1)));
    env.insert("STUB_SPEC".into(), at(0).map(Value::to_string).unwrap_or_default());
    env.insert("STUB_LOG".into(), log.clone());
    let gh = github_flow::Gh::new(env, Duration::from_secs(60));
    let call = at(2).and_then(Value::as_array).cloned().unwrap_or_default();
    let text = |i: usize| call.get(i).and_then(Value::as_str);
    let got = match f {
        "findPrGh" => github_flow::find_pr(&gh, "o/r", text(1).unwrap_or(""), text(0).unwrap_or(""), text(2), text(3).unwrap_or("all")).map(|v| v.unwrap_or(Value::Null)).map_err(|_| ()),
        "readChecksGh" => github_flow::read_checks(&gh, "o/r", call.get(4).and_then(Value::as_u64).unwrap_or(0)).map_err(|_| ()),
        _ => Ok(json!(github_flow::has_workflow(&gh, "o/r", github_flow::WORKFLOW_TRAIN))),
    };
    let mut out = outcome(got);
    out["argv"] = std::fs::read_to_string(&log).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
    out
}

/// 자리 표 [{at, n, kind}]를 놓고 받는다: 내 순번(못 받으면 null), 남은 표 수.
fn acquire_case(a: &[Option<Value>]) -> Result<Value, String> {
    let run = scratch_dir("slot");
    let dir = worker_slots::slots_dir(&run);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for c in a.first().and_then(|x| x.as_ref()).and_then(Value::as_array).into_iter().flatten() {
        let kind = js_str(get(c, "kind"));
        let at = get(c, "at").and_then(Value::as_u64).unwrap_or(0);
        let stamp = if kind == "later" { "999999999999999".to_string() } else { format!("{at:015}") };
        let file = format!("{dir}/{stamp}-{:08}-x.json", get(c, "n").and_then(Value::as_u64).unwrap_or(0));
        let pid = if kind == "dead" { 999_999_999 } else { std::process::id() };
        let content = if kind == "broken" { "{".to_string() } else { json!({ "pid": pid }).to_string() };
        std::fs::write(&file, content).map_err(|e| e.to_string())?;
        if kind == "stale" {
            let old = std::time::SystemTime::now() - Duration::from_secs(13 * 3600);
            std::fs::File::options().write(true).open(&file).and_then(|f| f.set_modified(old)).map_err(|e| e.to_string())?;
        }
    }
    let limit = a.get(1).and_then(|x| x.as_ref()).and_then(Value::as_i64).unwrap_or(0);
    let count = || std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
    let slot = worker_slots::acquire_slot(worker_slots::Acquire { run: &run, limit: &|_| limit, pid: std::process::id(), poll: Duration::from_millis(1), is_stopped: &|| true, on_wait: &mut |_, _| {} }).map_err(|e| e.to_string())?;
    let rank = slot.as_ref().map(|s| s.running);
    let held = count();
    if let Some(s) = &slot {
        s.release();
    }
    Ok(json!({ "rank": rank, "held": held, "left": count() }))
}

/// 파일 하나만 든 임시 실행 폴더.
fn scratch(name: &str, content: &str) -> String {
    let dir = scratch_root();
    std::fs::create_dir_all(&dir).expect("임시 폴더");
    std::fs::write(dir.join(name), content).expect("임시 파일");
    dir.to_string_lossy().replace('\\', "/")
}

fn main() {
    // 부르는 쪽의 출력 핸들이 자식을 거쳐 분리 실행에 넘어가지 않게 한다
    terrarium_harness::port::exec::block_handle_inheritance();
    let stdin = std::io::stdin();
    let out = std::io::stdout();
    let mut out = out.lock();
    for line in stdin.lock().lines() {
        let line = line.expect("stdin");
        if line.trim().is_empty() {
            continue;
        }
        let row: Value = terrarium_harness::port::observer::parse_line(&line).expect("json");
        let module = js_str(get(&row, "module"));
        let f = js_str(get(&row, "fn"));
        let args: Vec<Option<Value>> = get(&row, "args").and_then(Value::as_array).map(|a| a.iter().map(decode).collect()).unwrap_or_default();
        let reply = match call(&module, &f, &args) {
            Ok(v) => json!({ "result": v }),
            Err(e) => json!({ "error": e }),
        };
        writeln!(out, "{reply}").expect("stdout");
    }
    let _ = std::fs::remove_dir_all(scratch_root());
}
