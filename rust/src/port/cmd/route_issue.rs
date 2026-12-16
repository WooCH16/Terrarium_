//! operator/route-issue.mjs: 이슈 초안을 보고 Jev가 워커 모델·유형·난이도를 판단하고, 코드가 정한다.
use crate::jsx::{get, js_str, js_trim, truthy};
use crate::policy::norm_path;
use crate::port::config::load_operator_config;
use crate::port::exec::Env;
use crate::port::github_flow::one_line;
use crate::port::host::Host;
use crate::port::jev::{ask_jev_with_retry, find_jev_key, https, HttpFail, HttpReply, HttpRequest, KEY_NAME, RETRIES};
use crate::port::launch::{fwd, real_path};
use crate::port::protocol::{DIFFICULTY, ISSUE_KIND, WORKER_MODEL};
use crate::port::runners::public_ok_of;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::LazyLock;

static DRAFT_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$").expect("regex"));
const MAX_DRAFT_CHARS: usize = 16000;
const TYPE_OPTIONS: [(&str, &str); 2] = [("change_to_project", "작업"), ("answer_or_recommendation", "조사")];
const DIFFICULTY_OPTIONS: [(&str, &str); 2] = [("simple_change", "쉬움"), ("complex_change", "어려움")];
const SIMPLE_ONLY: [&str; 1] = ["muse"];

fn routing_questions(cfg: &Value, models: &[String]) -> Value {
    let routing = |k: &str| get(cfg, "jev").and_then(|j| get(j, "routing")).and_then(|r| get(r, k)).cloned().unwrap_or(Value::Null);
    let pick = |from: &Value, options: &[(&str, &str)]| Value::Object(options.iter().map(|(opt, ko)| (opt.to_string(), get(from, ko).cloned().unwrap_or(Value::Null))).collect());
    let workers = routing("workerModels");
    json!({
        "issue_type": { "type": "choice", "instructions": "What does `draft` ask the worker to deliver?", "criteria": pick(&routing("types"), &TYPE_OPTIONS) },
        "difficulty": { "type": "choice", "instructions": "How hard is the change that `draft` asks for?", "criteria": pick(&routing("difficulty"), &DIFFICULTY_OPTIONS) },
        "touches_security": {
            "type": "noul",
            "instructions": "Does `draft` change a security boundary: secrets, permissions, which files or paths may be read or written, authentication, or how input from outside the program is trusted?",
            "criteria": {
                "true": "The change decides who or what may read, write, or run something, or how credentials are stored or passed, such as refusing paths outside a folder or restricting file permissions.",
                "false": "The change alters an ordinary feature, message, test, or document. Rejecting an empty or malformed value for a normal feature, such as an empty memo title, is not a security boundary.",
            },
        },
        "worker_model": { "type": "choice", "instructions": "Which kind of work does `draft` describe?", "criteria": Value::Object(models.iter().map(|m| (m.clone(), get(&workers, m).cloned().unwrap_or(Value::Null))).collect::<Map<_, _>>()) },
    })
}

/// JS의 toFixed(2): 정확히 절반이면 올린다(Rust의 {:.2}는 짝수로 간다).
fn fixed2(v: f64) -> String {
    let exact = format!("{:.40}", v.abs());
    let dot = exact.find('.').expect("소수점");
    let mut digits: Vec<u8> = exact[..dot].bytes().chain(exact[dot + 1..dot + 3].bytes()).collect();
    if exact.as_bytes()[dot + 3] >= b'5' {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let text = String::from_utf8(digits).expect("숫자");
    let (whole, frac) = text.split_at(text.len() - 2);
    format!("{}{whole}.{frac}", if v < 0.0 { "-" } else { "" })
}

struct Route {
    model: String,
    model_p: f64,
    model_note: String,
    kind: String,
    kind_p: f64,
    difficulty: &'static str,
    why: String,
}

fn decide_route(answers: &Value, jev: &Value) -> Result<Route, String> {
    let yes = get(jev, "yes").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let unreadable = || "Cannot read properties of undefined".to_string();
    let m = get(answers, "worker_model").ok_or_else(unreadable)?;
    let t = get(answers, "issue_type").ok_or_else(unreadable)?;
    let k = get(answers, "difficulty").ok_or_else(unreadable)?;
    let probs = |a: &Value| get(a, "probabilities").and_then(Value::as_object).cloned();
    let easy = probs(k).ok_or_else(unreadable)?.get("simple_change").and_then(Value::as_f64).unwrap_or(0.0);
    let security = get(answers, "touches_security").and_then(|s| get(s, "noul")).and_then(Value::as_f64).unwrap_or(0.0);
    let difficulty = if security >= yes { "어려움" } else if easy >= yes { "쉬움" } else { "어려움" };
    let why = if security >= yes {
        format!("보안 영향 {}", fixed2(security))
    } else if easy >= yes {
        format!("쉬움 {}", fixed2(easy))
    } else {
        format!("쉬움 {} < {}", fixed2(easy), js_str(get(jev, "yes")))
    };
    let mut model = js_str(get(m, "choice"));
    let mut note = String::new();
    let model_probs = probs(m).ok_or_else(unreadable)?;
    if difficulty == "어려움" && SIMPLE_ONLY.contains(&model.as_str()) {
        let mut rest: Vec<(&String, f64)> = model_probs.iter().filter(|(k, _)| !SIMPLE_ONLY.contains(&k.as_str())).map(|(k, v)| (k, v.as_f64().unwrap_or(0.0))).collect();
        rest.sort_by(|a, b| b.1.total_cmp(&a.1));
        if let Some((first, _)) = rest.first() {
            note = format!(", 어려운 일이라 {model} 대신");
            model = (*first).clone();
        }
    }
    let choice = js_str(get(t, "choice"));
    let kind = TYPE_OPTIONS.iter().find(|(o, _)| *o == choice).map(|(_, ko)| ko.to_string()).unwrap_or_else(|| "undefined".into());
    let model_p = model_probs.get(&model).and_then(Value::as_f64).ok_or_else(unreadable)?;
    let kind_p = probs(t).ok_or_else(unreadable)?.get(&choice).and_then(Value::as_f64).ok_or_else(unreadable)?;
    Ok(Route { model, model_p, model_note: note, kind, kind_p, difficulty, why })
}

fn run(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<(), (i32, String)> {
    let fail = |m: String| (2, m);
    let draft = match argv {
        [flag, name] if flag == "--draft" => {
            if !DRAFT_NAME.is_match(name) {
                return Err(fail("인자 오류: --draft는 .drafts/ 안의 파일 이름이어야 합니다(영문·숫자·점·밑줄·붙임표, 경로 불가).".into()));
            }
            name
        }
        _ => return Err(fail("인자 오류: 사용법: --draft <초안 파일 이름>".into())),
    };
    let dir = super::run_dir(env);
    let run = fwd(&std::path::absolute(&dir).map_err(|e| fail(e.to_string()))?.to_string_lossy());
    let hj_file = format!("{run}/harness.json");
    let hj = match host.value("harness") {
        Some(h) => h,
        None if Path::new(&hj_file).exists() => super::read_json(&hj_file).map_err(fail)?,
        None => Value::Null,
    };
    let Some(clone) = get(&hj, "issuesClone").and_then(Value::as_str) else { return Err(fail(format!("실행 폴더의 harness.json에 issuesClone이 없습니다: {run}"))) };
    let drafts = format!("{}/.drafts", fwd(clone));
    let file = format!("{drafts}/{draft}");
    let Ok(real) = real_path(&file).map(|r| fwd(&r)) else { return Err(fail(format!("초안 파일이 없습니다: {file}"))) };
    let parent = real.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    if norm_path(parent) != norm_path(&fwd(&real_path(&drafts).map_err(|e| fail(e.to_string()))?)) {
        return Err(fail(format!("초안 파일의 실제 경로가 .drafts/ 밖입니다: {real}")));
    }
    let text = String::from_utf8_lossy(&std::fs::read(&real).map_err(|e| fail(e.to_string()))?).into_owned();
    if js_trim(&text).is_empty() {
        return Err(fail(format!("초안이 비어 있습니다: {file}")));
    }
    let length = text.encode_utf16().count();
    if length > MAX_DRAFT_CHARS {
        return Err(fail(format!("초안이 너무 깁니다({length}자, 한도 {MAX_DRAFT_CHARS}자).")));
    }

    let harness = host.harness_dir();
    let cfg = match host.value("cfg") {
        Some(c) => c,
        None => load_operator_config(&format!("{harness}/operator/operator.config.json"), Some(&run)).map_err(|m| fail(format!("설정 오류: {m}")))?,
    };
    let public_ok = public_ok_of(&text);
    let listed = |k: &str| get(&cfg, k).cloned().unwrap_or(Value::Null);
    let worker_models = get(&listed("jev"), "routing").and_then(|r| get(r, "workerModels")).cloned().unwrap_or(Value::Null);
    let models: Vec<String> = listed("allowedModels")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|m| get(&worker_models, m).is_some() && (get(&listed("runners"), m).and_then(|r| get(r, "publicOnly")) != Some(&Value::Bool(true)) || public_ok))
        .map(str::to_string)
        .collect();
    if models.is_empty() {
        return Err(fail("고를 수 있는 워커 모델이 없습니다.".into()));
    }
    let key = match host.value("jevKey") {
        Some(k) => truthy(Some(&k)).then(|| js_str(Some(&k))),
        None => {
            let mut all: Env = std::env::vars().collect();
            all.extend(env.clone());
            find_jev_key(&all, Some(&run), Some(&harness)).map_err(fail)?.map(|(k, _)| k)
        }
    };
    let Some(key) = key else { return Err(fail(format!("{KEY_NAME}가 없습니다. 환경 변수나 실행 폴더의 .env에 넣으세요(값은 출력하지 않습니다)."))) };

    let jev = listed("jev");
    let state = json!({ "draft": text });
    let questions = routing_questions(&cfg, &models);
    let res: Value = if host.injected("askJev") {
        host.call("askJev", json!([{ "jev": jev, "key": key, "state": state, "questions": questions }, {}])).map_err(|e| (if e.name == "JevError" { 6 } else { 2 }, e.message))?
    } else {
        let host = std::cell::RefCell::new(&mut *host);
        let sleep = |ms: u64| {
            let mut h = host.borrow_mut();
            if h.injected("sleep") {
                let _ = h.call("sleep", json!([ms]));
            } else {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
        };
        // 시험의 가짜 fetch: [url, { method, headers, body }] → { status, retryAfter, text }
        let transport = |request: &HttpRequest| -> Result<HttpReply, HttpFail> {
            let mut h = host.borrow_mut();
            if !h.injected("fetch") {
                drop(h);
                return https(request);
            }
            let headers: Map<String, Value> = request.headers.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
            let reply = h.call("fetch", json!([request.url, { "method": "POST", "headers": headers, "body": request.body }])).map_err(|e| HttpFail::Failed(e.message))?;
            Ok(HttpReply {
                status: get(&reply, "status").and_then(Value::as_u64).unwrap_or(0) as u16,
                retry_after: get(&reply, "retryAfter").filter(|v| !v.is_null()).map(|v| js_str(Some(v))),
                text: crate::jsx::str_or_empty(get(&reply, "text")),
            })
        };
        ask_jev_with_retry(&jev, Some(&key), &state, &questions, &sleep, RETRIES, &transport).map(|(body, _)| body).map_err(|e| (6, e.message))?
    };
    let d = decide_route(get(&res, "answers").unwrap_or(&Value::Null), &jev).map_err(fail)?;
    host.write(&format!("{WORKER_MODEL}: {} (Jev 라우팅, 확률 {}{}, {})", d.model, fixed2(d.model_p), d.model_note, js_str(get(&res, "model"))));
    host.write(&format!("{ISSUE_KIND}: {} (Jev 라우팅, 확률 {})", d.kind, fixed2(d.kind_p)));
    host.write(&format!("{DIFFICULTY}: {} (Jev 라우팅, {})", d.difficulty, d.why));
    Ok(())
}

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    Ok(match run(argv, env, host) {
        Ok(()) => 0,
        Err((code, reason)) => {
            host.write_err(&format!("오류: {}", one_line(&reason)));
            code
        }
    })
}

#[cfg(test)]
mod tests {
    use super::fixed2;
    #[test]
    fn fixed2_matches_javascript() {
        for (v, want) in [(0.125, "0.13"), (0.375, "0.38"), (0.005, "0.01"), (1.005, "1.00"), (0.995, "0.99"), (0.0, "0.00"), (1.0, "1.00"), (9.995, "9.99"), (0.7, "0.70")] {
            assert_eq!(fixed2(v), want, "{v}");
        }
    }
}
