//! 실행 폴더에서 역할마다 고른 모델(models.local.json, docs/plans/plan-multi-model.md "설정에서 역할별 모델 고르기").
//! 파일이 없으면 아무것도 바꾸지 않는다. 있는데 틀리면 기본값으로 넘어가지 않고 이유를 적고 멈춘다.
//! operator.local.json에 넣지 않는다: 0.3.15는 그 파일에서 모르는 키를 보면 하달을 모두 멈춘다.
use regex::Regex;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::LazyLock;

pub const MODELS_FILE: &str = "models.local.json";
/// 회사 순서. 대체도 이 순서로 돈다(꺼진 회사는 건너뛴다).
pub const COMPANIES: [&str; 4] = ["claude", "gemini", "muse", "opencode"];
/// 칸이 하나면 모든 일, 둘이면 난이도로 나눈다.
pub const ALL: &str = "모두";
pub const EASY: &str = "쉬움";
pub const HARD: &str = "어려움";
/// opencode는 기본 설정의 분배 설명에 없다(이슈에 적은 때만 쓴다). 사용자가 직접 켜면 이 설명으로 분배에 넣는다.
const OPENCODE_WORK: &str = "A small mechanical change whose files and exact edits the issue already spells out, such as renaming, changing a constant or a message, or repeating an existing pattern in one more place";

static CLAUDE_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:fable|opus|sonnet|haiku|claude-[a-z0-9][a-z0-9.-]{0,60}(?:\[1m\])?)$").expect("regex"));
static OTHER_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:(?:google|meta|opencode-go)/[A-Za-z0-9]|gemini-)[A-Za-z0-9._:-]{0,80}$").expect("regex"));

type R<T> = Result<T, String>;

pub fn is_claude_id(id: &str) -> bool {
    CLAUDE_ID.is_match(id)
}
/// 그 회사를 부르는 길(cli)에서 쓸 수 있는 ID 모양인가. gemini만 길이 둘이다.
pub fn fits(company: &str, cli: &str, id: &str) -> bool {
    let prefix = match (company, cli) {
        ("claude", _) => return is_claude_id(id),
        ("gemini", "agy") => "gemini-",
        ("gemini", _) => "google/",
        ("muse", _) => "meta/",
        ("opencode", _) => "opencode-go/",
        _ => return false,
    };
    OTHER_ID.is_match(id) && id.starts_with(prefix)
}

/// Pi로 부르는 회사 가운데 윗 역할(코디네이터, 오퍼레이터)에 쓸 수 있는 것. gemini는 뺀다: 소유자는 윗 역할의 Gemini를 agy로 쓰기로 했고(결정 8-58),
/// agy는 훅이 고장 났을 때 닫히지 않는다(T9).
pub const UPPER_VIA_PI: [&str; 2] = ["muse", "opencode"];
/// 이 역할을 agy로 띄우는 모델인가. 코디네이터만 열었다(ADR 0025)
pub fn via_agy(role: &str, id: &str) -> bool {
    role == "coordinator" && fits("gemini", "agy", id)
}
/// 코디네이터를 띄우는 도구
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Claude,
    Pi,
    Agy,
}
pub fn coordinator_tool(id: Option<&str>) -> Tool {
    match id {
        Some(id) if via_agy("coordinator", id) => Tool::Agy,
        Some(id) if !is_claude_id(id) => Tool::Pi,
        _ => Tool::Claude,
    }
}
/// 윗 역할의 이름표에 쓰는 회사. Claude면 없음
pub fn upper_company(id: &str) -> Option<&'static str> {
    pi_upper_company(id).or_else(|| fits("gemini", "agy", id).then_some("gemini"))
}
/// 윗 역할을 Pi로 띄워야 하는 모델이면 그 회사
pub fn pi_upper_company(id: &str) -> Option<&'static str> {
    UPPER_VIA_PI.into_iter().find(|c| fits(c, "pi", id))
}

pub fn check(v: &Value) -> R<()> {
    let top = v.as_object().ok_or("최상위는 객체여야 합니다")?;
    for (key, value) in top {
        match key.as_str() {
            "coordinator" | "operator" => {
                if !value.as_str().is_some_and(|id| is_claude_id(id) || pi_upper_company(id).is_some() || via_agy(key, id)) {
                    let also = if key == "coordinator" { ", Antigravity(agy)" } else { "" };
                    return Err(format!("{key}는 Claude, Meta, OpenCode{also}의 모델 이름이어야 합니다: {value}"));
                }
            }
            "workers" => check_workers(value)?,
            _ => return Err(format!("알 수 없는 키 {key}가 있습니다")),
        }
    }
    Ok(())
}
fn check_workers(v: &Value) -> R<()> {
    let workers = v.as_object().filter(|w| !w.is_empty()).ok_or("workers에는 켤 회사가 하나 이상 있어야 합니다")?;
    for (company, slots) in workers {
        if !COMPANIES.contains(&company.as_str()) {
            return Err(format!("workers에 모르는 회사 {company}가 있습니다"));
        }
        let slots = slots.as_object().ok_or_else(|| format!("workers.{company}는 객체여야 합니다"))?;
        let shape = (slots.len(), slots.contains_key(ALL), slots.contains_key(EASY) && slots.contains_key(HARD));
        if !matches!(shape, (1, true, _) | (2, _, true)) {
            return Err(format!("workers.{company}에는 {ALL} 하나, 또는 {EASY}과 {HARD} 둘이 있어야 합니다"));
        }
        for (slot, id) in slots {
            if !id.as_str().is_some_and(|id| fits(company, "pi", id) || fits(company, "agy", id)) {
                return Err(format!("workers.{company}.{slot}의 모델 이름이 올바르지 않습니다: {id}"));
            }
        }
    }
    Ok(())
}

pub fn file_of(run: &str) -> String {
    format!("{}/{MODELS_FILE}", run.replace('\\', "/").trim_end_matches('/'))
}
/// 검사를 통과한 내용. 파일이 없으면 None.
pub fn read(run: &str) -> R<Option<Value>> {
    let file = file_of(run);
    if !Path::new(&file).exists() {
        return Ok(None);
    }
    let bad = |e: String| format!("모델 설정 {file}을 쓸 수 없습니다: {e}. 앱 [설정]의 모델 탭에서 다시 고르거나 파일을 지우세요.");
    let bytes = std::fs::read(&file).map_err(|e| bad(e.to_string()))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| bad(e.to_string()))?;
    check(&v).map_err(bad)?;
    Ok(Some(v))
}
/// 코디네이터·오퍼레이터에 고른 모델
pub fn role_model(run: &str, role: &str) -> R<Option<String>> {
    Ok(read(run)?.and_then(|v| v.get(role).and_then(Value::as_str).map(str::to_string)))
}

/// 워커 선택을 오퍼레이터 설정에 얹는다. workers가 없으면 그대로다.
pub fn apply(cfg: &mut Value, models: &Value) {
    let Some(workers) = models.get("workers").and_then(Value::as_object) else { return };
    let on: Vec<&str> = COMPANIES.into_iter().filter(|c| workers.contains_key(*c) && cfg["runners"].get(*c).is_some()).collect();
    for company in &on {
        set_runner(&mut cfg["runners"][*company], company, &workers[*company]);
    }
    cfg["allowedModels"] = json!(on);
    // 대체: 켠 회사끼리만 순서대로 돈다. 꺼진 회사를 부른 이슈도 다음 켠 회사로 간다
    let mut fallback = Map::new();
    for (i, from) in COMPANIES.iter().enumerate() {
        if let Some(to) = (1..COMPANIES.len()).map(|n| COMPANIES[(i + n) % COMPANIES.len()]).find(|c| on.contains(c)) {
            fallback.insert(from.to_string(), json!(to));
        }
    }
    cfg["fallback"] = Value::Object(fallback);
    if let Some(described) = cfg.pointer_mut("/jev/routing/workerModels").and_then(Value::as_object_mut) {
        described.retain(|k, _| on.contains(&k.as_str()));
        if on.contains(&"opencode") {
            described.entry("opencode").or_insert_with(|| json!(OPENCODE_WORK));
        }
    }
}
fn set_runner(runner: &mut Value, company: &str, slots: &Value) {
    let cli = runner.get("cli").and_then(Value::as_str).unwrap_or("pi").to_string();
    let slots: Vec<(&String, &str)> = slots.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k, v.as_str()?))).collect();
    // 다른 길에서 고른 이름이다(gemini를 Pi와 agy 사이에서 바꿨거나 다른 컴퓨터로 보냄): 이 길의 기본 모델로 돈다
    if slots.iter().any(|(_, id)| !fits(company, &cli, id)) {
        return;
    }
    let Some((_, main)) = slots.iter().find(|(k, _)| *k == ALL || *k == HARD) else { return };
    let old = runner.get("modelId").cloned().unwrap_or(Value::Null);
    for part in runner.get_mut("command").and_then(Value::as_array_mut).into_iter().flatten().filter(|p| **p == old) {
        *part = json!(main);
    }
    runner["modelId"] = json!(main);
    if let Some(r) = runner.as_object_mut() {
        r.shift_remove("tiers");
        if slots.len() == 2 {
            r.insert("tiers".into(), slots.iter().map(|(k, id)| (k.to_string(), json!(id))).collect::<Map<_, _>>().into());
        }
    }
}
pub fn apply_run(cfg: &mut Value, run: &str) -> R<()> {
    if let Some(models) = read(run)? {
        apply(cfg, &models);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{repo, Temp};
    use crate::port::config::load_operator_config;
    use crate::port::runners::{resolve_model, runner_command};

    fn harness() -> String {
        format!("{}/harness/operator/operator.config.json", repo())
    }
    fn with(models: &str) -> Result<Value, String> {
        let run = Temp::new("models");
        run.write(MODELS_FILE, models);
        load_operator_config(&harness(), Some(&run.0))
    }
    fn args(cfg: &Value, model: &str, difficulty: Option<&str>) -> Vec<String> {
        runner_command(model, None, None, None, difficulty, cfg).unwrap_or_else(|e| panic!("{}", e.message())).args.into_iter().flatten().collect()
    }

    #[test]
    fn without_the_file_nothing_changes() {
        let run = Temp::new("models-none");
        assert_eq!(load_operator_config(&harness(), Some(&run.0)).unwrap(), load_operator_config(&harness(), None).unwrap());
        // 윗 역할만 골라도 워커 설정은 그대로다
        assert_eq!(with(r#"{"coordinator":"opus","operator":"claude-haiku-5-5"}"#).unwrap(), load_operator_config(&harness(), None).unwrap());
    }

    #[test]
    fn antigravity_is_open_to_the_coordinator_only_and_runs_on_agy() {
        for (text, ok) in [
            (r#"{"coordinator":"gemini-4-neon-high"}"#, true), (r#"{"operator":"gemini-4-neon-high"}"#, false),
            (r#"{"coordinator":"google/gemini-4-neon"}"#, false), (r#"{"coordinator":"gemini-4-neon high"}"#, false),
        ] {
            assert_eq!(check(&serde_json::from_str(text).unwrap()).is_ok(), ok, "{text}");
        }
        let tool = |id| coordinator_tool(Some(id));
        assert_eq!([coordinator_tool(None), tool("opus"), tool("claude-opus-5-6"), tool("meta/muse-spark-1.3"), tool("gemini-4-neon-high")], [Tool::Claude, Tool::Claude, Tool::Claude, Tool::Pi, Tool::Agy]);
        assert_eq!([upper_company("gemini-4-neon-high"), upper_company("meta/muse-spark-1.3"), upper_company("opus")], [Some("gemini"), Some("muse"), None]);
    }

    #[test]
    fn one_model_does_all_work_and_two_split_by_difficulty() {
        let cfg = with(r#"{"workers":{"claude":{"모두":"claude-opus-5-6"},"muse":{"쉬움":"meta/muse-ember-1.0","어려움":"meta/muse-spark-1.3"}}}"#).unwrap();
        for d in [None, Some("쉬움"), Some("어려움")] {
            let a = args(&cfg, "claude", d);
            assert!(a.contains(&"claude-opus-5-6".to_string()) && !a.iter().any(|x| x.contains("sonnet") || x.contains("haiku")), "{a:?}");
        }
        assert!(args(&cfg, "muse", Some("쉬움")).contains(&"meta/muse-ember-1.0".to_string()));
        assert!(args(&cfg, "muse", Some("어려움")).contains(&"meta/muse-spark-1.3".to_string()));
        assert!(args(&cfg, "muse", None).contains(&"meta/muse-spark-1.3".to_string()));
        assert_eq!(cfg["runners"]["muse"]["publicOnly"], true, "공개 제한은 그대로");
    }

    #[test]
    fn a_company_that_is_off_is_never_routed_to_or_fallen_back_to() {
        let cfg = with(r#"{"workers":{"opencode":{"모두":"opencode-go/deepseek-v4.1-flash"},"gemini":{"모두":"google/gemini-4-neon"}}}"#).unwrap();
        assert_eq!(cfg["allowedModels"], json!(["gemini", "opencode"]));
        let mut described: Vec<&String> = cfg["jev"]["routing"]["workerModels"].as_object().unwrap().keys().collect();
        described.sort();
        assert_eq!(described, ["gemini", "opencode"]);
        assert_eq!(cfg["fallback"], json!({ "claude": "gemini", "gemini": "opencode", "muse": "opencode", "opencode": "gemini" }));
        let pick = |m: &str, up: &dyn Fn(&str) -> bool| resolve_model(Some(&json!(m)), &cfg, up, true, &|_| None).map(|v| v["model"].clone()).map_err(|e| e.message().to_string());
        assert_eq!(pick("claude", &|_| true).unwrap(), "gemini");
        assert_eq!(pick("gemini", &|m| m != "gemini").unwrap(), "opencode");
        assert!(pick("gemini", &|m| m == "claude" || m == "muse").is_err());
        let alone = with(r#"{"workers":{"claude":{"모두":"sonnet"}}}"#).unwrap();
        assert_eq!(alone["fallback"], json!({ "gemini": "claude", "muse": "claude", "opencode": "claude" }));
    }

    #[test]
    fn a_name_from_the_other_gemini_route_leaves_that_route_on_its_default() {
        let run = Temp::new("models-route");
        run.write(MODELS_FILE, r#"{"workers":{"gemini":{"모두":"gemini-4-neon-high"}}}"#);
        assert_eq!(load_operator_config(&harness(), Some(&run.0)).unwrap()["runners"]["gemini"]["modelId"], "google/gemini-4-hydrogen:medium");
        run.write("operator.local.json", r#"{"runners":{"gemini":{"cli":"agy"}}}"#);
        let cfg = load_operator_config(&harness(), Some(&run.0)).unwrap();
        assert_eq!(cfg["runners"]["gemini"]["modelId"], "gemini-4-neon-high");
        assert!(args(&cfg, "gemini", None).contains(&"gemini-4-neon-high".to_string()));
    }

    #[test]
    fn a_broken_file_stops_with_the_reason() {
        for (text, why) in [
            ("{ broken", MODELS_FILE),
            ("[]", "최상위"),
            (r#"{"advisor":"opus"}"#, "advisor"),
            (r#"{"operator":"google/gemini-4-neon"}"#, "OpenCode"),
            (r#"{"operator":"meta/--x"}"#, "OpenCode"),
            (r#"{"coordinator":"google/gemini-4-neon"}"#, "OpenCode"),
            (r#"{"coordinator":"--dangerously-skip-permissions"}"#, "Claude"),
            (r#"{"workers":{}}"#, "하나 이상"),
            (r#"{"workers":{"openai":{"모두":"x"}}}"#, "openai"),
            (r#"{"workers":{"claude":{}}}"#, "workers.claude"),
            (r#"{"workers":{"claude":{"쉬움":"haiku"}}}"#, "workers.claude"),
            (r#"{"workers":{"claude":{"모두":"haiku","쉬움":"haiku"}}}"#, "workers.claude"),
            (r#"{"workers":{"muse":{"모두":"google/gemini-4-hydrogen"}}}"#, "workers.muse"),
            (r#"{"workers":{"gemini":{"모두":"google/a b"}}}"#, "workers.gemini"),
            (r#"{"workers":{"gemini":{"모두":"google/--x"}}}"#, "workers.gemini"),
        ] {
            let e = with(text).expect_err(text);
            assert!(e.contains(why) && e.contains(MODELS_FILE), "{text}: {e}");
        }
    }
}
