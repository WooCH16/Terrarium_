//! module "app"의 재생: scripts/parity/fuzz-app.mjs가 만든 입력을 terrarium_harness::app에 넣는다.
use serde_json::{json, Value};
use std::collections::HashSet;
use terrarium_harness::app::flow::{FlowTracker, LineCache, Snapshot};
use terrarium_harness::app::{services as svc, status, ui};
use terrarium_harness::jsx::{get, js_str};

fn list(v: Option<&Value>) -> Vec<Value> {
    v.and_then(Value::as_array).cloned().unwrap_or_default()
}
fn text(v: Option<&Value>) -> String {
    v.filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default()
}
fn number(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}
fn utc(sec: f64) -> (u32, u32, u32, u32) {
    let iso = terrarium_harness::port::sys::iso_from_ms((sec * 1000.0).floor() as i64);
    let n = |a: usize, b: usize| iso.get(a..b).and_then(|s| s.parse().ok()).unwrap_or(0);
    (n(5, 7), n(8, 10), n(11, 13), n(14, 16))
}
fn snapshot(v: Option<&Value>) -> Snapshot {
    let v = v.cloned().unwrap_or(Value::Null);
    Snapshot { guard: list(get(&v, "guard")), advice: list(get(&v, "advice")), handoffs: list(get(&v, "handoffs")) }
}

fn flow(options: &Value, ops: &[Value]) -> Value {
    let ms = |k: &str| get(options, k).and_then(Value::as_f64);
    let mut flow = FlowTracker::new(ms("quietMs"), ms("lingerMs"));
    let trace: Vec<Value> = ops
        .iter()
        .map(|o| {
            flow.set_now(number(get(o, "now")));
            match text(get(o, "op")).as_str() {
                "userLine" => flow.user_line(&text(get(o, "text"))),
                "replay" => flow.replay(),
                "reset" => flow.reset(snapshot(get(o, "snapshot"))),
                _ => flow.update(snapshot(get(o, "snapshot"))),
            }
            let mut done: Vec<String> = flow.done_handoffs().into_iter().flatten().cloned().collect();
            done.sort();
            json!({ "status": flow.status(), "busy": flow.busy_count(), "done": done, "events": flow.take() })
        })
        .collect();
    Value::Array(trace)
}

fn run_dir() -> String {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("fn-replay-app-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("임시 폴더");
    dir.to_string_lossy().replace('\\', "/")
}

pub fn call(f: &str, a: &[Option<Value>]) -> Result<Value, String> {
    let arg = |i: usize| a.get(i).and_then(|x| x.as_ref());
    let whole = arg(0).cloned().unwrap_or(Value::Null);
    Ok(match f {
        "app:typedLines" => {
            let (typed, lines) = ui::typed_lines(&text(arg(0)), &text(arg(1)));
            json!({ "typed": typed, "lines": lines })
        }
        "app:scanTestgo" => {
            let (line, forward, fire) = ui::scan_testgo(&text(arg(0)), &text(arg(1)));
            json!({ "line": line, "forward": forward, "fire": fire })
        }
        "app:safeLink" => json!(ui::safe_link(arg(0).and_then(Value::as_str))),
        // 원본의 답(arg 1)과 같거나 거르면 원본의 답을 돌려준다(같음으로 센다). 원본이 거른 것을 열면 그 주소가 나와 다름이 된다.
        "app:safeLinkStrict" => match ui::safe_link(arg(0).and_then(Value::as_str)) {
            None => arg(1).cloned().unwrap_or(Value::Null),
            Some(url) => json!(url),
        },
        "app:timeline" => Value::Array(ui::testgo_timeline(&text(get(&whole, "runId")), number(get(&whole, "durationMs")), number(get(&whole, "stepMs")), number(get(&whole, "jevEveryMs")), number(get(&whole, "jevMs")))),
        "app:preflightState" => json!(ui::preflight_state(&whole, &text(arg(1)))),
        "app:buildLimits" => {
            let at = |k: &str| get(&whole, k).cloned().unwrap_or(Value::Null);
            let (status, gh, keys, agy) = (at("status"), at("gh"), at("keys"), at("agy"));
            Value::Array(ui::build_limits(&ui::Limits { status: &status, gh: &gh, keys: &keys, agy: &agy, now: number(get(&whole, "now")) }, &|s| utc(s)))
        }
        "app:checkInstall" => json!(svc::check_install_input(&whole)),
        // 바깥 명령은 표(arg 1)의 답을 쓰고, 부른 명령줄까지 원본과 맞댄다
        "app:install" | "app:originRepo" => {
            let calls = std::cell::RefCell::new(Vec::new());
            let exec = |c: svc::Call| {
                calls.borrow_mut().push(std::iter::once(c.bin.to_string()).chain(c.args.iter().cloned()).collect::<Vec<_>>());
                let out = arg(1).and_then(|t| get(t, c.bin)).cloned().unwrap_or(Value::Null);
                svc::Out {
                    status: get(&out, "status").and_then(Value::as_i64),
                    stdout: text(get(&out, "stdout")),
                    stderr: text(get(&out, "stderr")),
                    error: get(&out, "error").and_then(Value::as_str).map(str::to_string),
                    timed_out: get(&out, "timedOut") == Some(&Value::Bool(true)),
                }
            };
            let result = if f == "app:originRepo" {
                json!(svc::origin_repo(arg(0).and_then(Value::as_str), &exec))
            } else {
                let (harness, runs) = (text(get(&whole, "harnessDir")), text(get(&whole, "runsDir")));
                let on = |k: &str| get(&whole, k) == Some(&Value::Bool(true));
                let install = svc::Install { harness_dir: &harness, runs_dir: &runs, input: &whole, create_repo: on("createRepo"), target_repo: get(&whole, "targetRepo").and_then(Value::as_str), add_workflows: on("addWorkflows") };
                svc::install(&install, &exec)
            };
            json!({ "result": result, "calls": calls.into_inner() })
        }
        "app:githubRepo" => json!(svc::github_repo_from_url(&text(arg(0)))),
        "app:workerLimitText" => json!(svc::worker_limit_text(&whole)),
        "app:appDetail" => json!(ui::app_detail(arg(0))),
        "app:flow" => flow(&whole, &list(arg(1))),
        "app:readRun" => {
            let dir = run_dir();
            for (path, content) in whole.as_object().into_iter().flatten() {
                let file = std::path::PathBuf::from(&dir).join(path);
                std::fs::create_dir_all(file.parent().expect("부모")).map_err(|e| e.to_string())?;
                std::fs::write(file, content.as_str().unwrap_or("")).map_err(|e| e.to_string())?;
            }
            let skip: HashSet<String> = list(arg(1)).iter().map(|v| text(Some(v))).collect();
            let alive = |p: &Value| p.as_f64().is_some_and(|f| f.fract() == 0.0 && f > 0.0 && (f as i64) % 2 == 0);
            let handoffs: Vec<Value> = status::read_handoffs(&dir, &alive, Some(&skip))
                .into_iter()
                .map(|mut h| {
                    if let Some(o) = h.as_object_mut() {
                        o.remove("modified");
                    }
                    h
                })
                .collect();
            let out = json!({ "handoffs": handoffs, "advice": status::read_advice(&dir, 10), "guard": status::read_guard(&dir, 200) });
            let _ = std::fs::remove_dir_all(&dir);
            out
        }
        "app:lines" => {
            let dir = run_dir();
            let mut cache = LineCache::default();
            let seen: Vec<Value> = list(arg(0))
                .iter()
                .map(|s| {
                    use std::io::Write;
                    let append = get(s, "write") != Some(&Value::Bool(true));
                    let file = std::fs::OpenOptions::new().create(true).write(true).append(append).truncate(!append).open(format!("{dir}/guard.log"));
                    let _ = file.and_then(|mut f| f.write_all(text(get(s, "text")).as_bytes()));
                    Value::Array(cache.read(&format!("{dir}/guard.log")))
                })
                .collect();
            let _ = std::fs::remove_dir_all(&dir);
            Value::Array(seen)
        }
        other => return Err(format!("모르는 함수 {other}")),
    })
}
