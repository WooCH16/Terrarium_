//! operator/route-issue.mjs: 이슈 초안을 보고 Jev가 워커 모델·유형·난이도를 판단하고, 코드가 정한다.
use crate::jsx::{get, js_str, js_trim, to_fixed2, truthy};
use crate::policy::norm_path;
use crate::port::config::load_operator_config;
use crate::port::exec::Env;
use crate::port::github_flow::one_line;
use crate::port::host::Host;
use crate::port::jev::{find_jev_key, KEY_NAME};
use crate::port::launch::{fwd, real_path};
use crate::port::models::HARD;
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
const SIMPLE_ONLY: [&str; 2] = ["muse", "opencode"];

/// 어려운 일을 맡기지 않는 모델. 사용자가 어려운 일에 쓸 모델을 따로 고른 회사는 맡긴다.
fn simple_only(cfg: &Value, model: &str) -> bool {
    SIMPLE_ONLY.contains(&model) && cfg.pointer(&format!("/runners/{model}/tiers/{HARD}")).is_none()
}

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

struct Route {
    model: String,
    model_p: f64,
    model_note: String,
    kind: String,
    kind_p: f64,
    difficulty: &'static str,
    why: String,
}

fn decide_route(answers: &Value, cfg: &Value) -> Result<Route, String> {
    let jev = get(cfg, "jev").unwrap_or(&Value::Null);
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
        format!("보안 영향 {}", to_fixed2(security))
    } else if easy >= yes {
        format!("쉬움 {}", to_fixed2(easy))
    } else {
        format!("쉬움 {} < {}", to_fixed2(easy), js_str(get(jev, "yes")))
    };
    let mut model = js_str(get(m, "choice"));
    let mut note = String::new();
    let model_probs = probs(m).ok_or_else(unreadable)?;
    if difficulty == "어려움" && simple_only(cfg, &model) {
        let mut rest: Vec<(&String, f64)> = model_probs.iter().filter(|(k, _)| !simple_only(cfg, k)).map(|(k, v)| (k, v.as_f64().unwrap_or(0.0))).collect();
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
    let mut questions = routing_questions(&cfg, &models);
    // 고를 회사가 하나뿐이면 묻지 않는다
    let only = if let [one] = models.as_slice() { Some(one) } else { None };
    if let (Some(_), Some(q)) = (only, questions.as_object_mut()) {
        q.shift_remove("worker_model");
    }
    let mut res = super::ask_jev_through(host, &jev, &key, &state, &questions).map_err(|(is_jev, m)| (if is_jev { 6 } else { 2 }, m))?;
    if let (Some(one), Some(answers)) = (only, res.get_mut("answers").and_then(Value::as_object_mut)) {
        answers.insert("worker_model".into(), json!({ "choice": one, "probabilities": { one.as_str(): 1.0 } }));
    }
    let d = decide_route(get(&res, "answers").unwrap_or(&Value::Null), &cfg).map_err(fail)?;
    host.write(&format!("{WORKER_MODEL}: {} (Jev 라우팅, 확률 {}{}, {})", d.model, to_fixed2(d.model_p), d.model_note, js_str(get(&res, "model"))));
    host.write(&format!("{ISSUE_KIND}: {} (Jev 라우팅, 확률 {})", d.kind, to_fixed2(d.kind_p)));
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
    use super::*;
    use crate::app::testing::{repo, Temp};
    use crate::port::host::HostError;
    use crate::port::models::{COMPANIES, MODELS_FILE};

    /// Jev 대신 정해 둔 답을 주고, 물은 것을 남긴다.
    struct Fake {
        cfg: Value,
        issues: String,
        answers: Value,
        asked: Vec<Value>,
        said: Vec<String>,
    }
    impl Host for Fake {
        fn injected(&self, name: &str) -> bool {
            name == "askJev"
        }
        fn value(&self, name: &str) -> Option<Value> {
            match name {
                "harness" => Some(json!({ "issuesClone": self.issues })),
                "cfg" => Some(self.cfg.clone()),
                "jevKey" => Some(json!("k")),
                _ => None,
            }
        }
        fn call(&mut self, _: &str, args: Value) -> Result<Value, HostError> {
            self.asked.push(args[0]["questions"].clone());
            Ok(json!({ "model": "jev", "answers": self.answers }))
        }
        fn out(&mut self, line: &str) {
            self.said.push(line.into());
        }
        fn err(&mut self, line: &str) {
            self.said.push(line.into());
        }
    }
    /// 고른 모델 파일로 한 번 분배한다: (물은 회사, 워커 모델 줄)
    fn route(models: &str, pick: &str, simple: f64) -> (Option<Vec<String>>, String) {
        let run = Temp::new("route");
        run.write(MODELS_FILE, models);
        run.write("issues/.drafts/a.md", "초안\n- 공개 가능: 예\n");
        let cfg = load_operator_config(&format!("{}/harness/operator/operator.config.json", repo()), Some(&run.0)).unwrap();
        let probabilities: Map<String, Value> = COMPANIES.iter().map(|c| (c.to_string(), json!(if *c == pick { 0.7 } else { 0.1 }))).collect();
        let mut answers = json!({
            "worker_model": { "choice": pick, "probabilities": probabilities },
            "issue_type": { "choice": "change_to_project", "probabilities": { "change_to_project": 1.0 } },
            "difficulty": { "choice": "simple_change", "probabilities": { "simple_change": simple } },
            "touches_security": { "noul": 0.0 },
        });
        if pick.is_empty() {
            answers.as_object_mut().unwrap().shift_remove("worker_model");
        }
        let mut host = Fake { cfg, issues: run.path("issues"), answers, asked: Vec::new(), said: Vec::new() };
        let env: Env = [("HARNESS_RUN_DIR".to_string(), run.0.clone())].into();
        assert_eq!(main(&["--draft".into(), "a.md".into()], &env, &mut host).unwrap(), 0, "{:?}", host.said);
        let asked = host.asked[0].get("worker_model").map(|q| q["criteria"].as_object().unwrap().keys().cloned().collect());
        (asked, host.said[0].clone())
    }

    #[test]
    fn only_the_companies_that_are_on_are_offered() {
        let (asked, line) = route(r#"{"workers":{"claude":{"모두":"sonnet"},"opencode":{"모두":"opencode-go/deepseek-v4.1-flash"}}}"#, "opencode", 0.9);
        assert_eq!(asked.unwrap(), ["claude", "opencode"]);
        assert!(line.starts_with("워커 모델: opencode "), "{line}");
    }

    #[test]
    fn hard_work_goes_to_a_simple_only_company_only_with_a_model_for_hard_work() {
        let one = r#"{"workers":{"claude":{"모두":"sonnet"},"opencode":{"모두":"opencode-go/a"}}}"#;
        assert!(route(one, "opencode", 0.1).1.starts_with("워커 모델: claude "));
        let two = r#"{"workers":{"claude":{"모두":"sonnet"},"opencode":{"쉬움":"opencode-go/a","어려움":"opencode-go/b"}}}"#;
        assert!(route(two, "opencode", 0.1).1.starts_with("워커 모델: opencode "));
    }

    #[test]
    fn with_one_company_on_jev_is_not_asked_which() {
        let (asked, line) = route(r#"{"workers":{"muse":{"모두":"meta/muse-spark-1.3"}}}"#, "", 0.1);
        assert_eq!(asked, None);
        assert!(line.starts_with("워커 모델: muse "), "{line}");
    }
}
