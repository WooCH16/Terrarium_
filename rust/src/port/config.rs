//! operator/config.mjs: 오퍼레이터 설정 읽기와 검증. 오류 문장은 원본과 같다(파일 읽기·JSON 오류의 괄호 안 설명만 다르다).
use crate::jsx::{js_trim, JS_WS_CLASS};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

pub const LOCAL_CONFIG_NAME: &str = "operator.local.json";
pub fn agy_gemini_runner() -> Value {
    json!({ "command": ["agy", "--model", "gemini-4-hydrogen-medium", "--output-format", "json", "--log-file", "{logFile}"], "cli": "agy", "via": "direct", "modelId": "gemini-4-hydrogen-medium" })
}

static ENDPOINT: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^https://[^{JS_WS_CLASS}/]+/[^{JS_WS_CLASS}]*$")).expect("regex"));
static SECRET_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9_]{0,63}$").expect("regex"));

type R<T> = Result<T, String>;

fn obj<'a>(v: Option<&'a Value>, message: impl FnOnce() -> String) -> R<&'a Map<String, Value>> {
    v.and_then(Value::as_object).ok_or_else(message)
}
fn is_string_array(v: Option<&Value>) -> bool {
    v.and_then(Value::as_array).is_some_and(|a| a.iter().all(Value::is_string))
}
fn check_keys(o: &Map<String, Value>, keys: &[&str], place: &str) -> R<()> {
    if let Some(k) = keys.iter().find(|k| !o.contains_key(**k)) {
        return Err(format!("{place}에 필수 키 {k}가 없습니다."));
    }
    if let Some(k) = o.keys().find(|k| !keys.contains(&k.as_str())) {
        return Err(format!("{place}에 알 수 없는 키 {k}가 있습니다."));
    }
    Ok(())
}
fn is_integer(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|f| f.is_finite() && f.fract() == 0.0)
}
fn strings(v: &Value) -> Vec<&str> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}
fn read_json(file: &str, read_err: impl Fn(String) -> String, parse_err: impl Fn(String) -> String) -> R<Value> {
    let raw = fs::read(file).map_err(|e| read_err(e.to_string()))?;
    serde_json::from_str(&String::from_utf8_lossy(&raw)).map_err(|e| parse_err(e.to_string()))
}

pub fn load_operator_config(file: &str, run: Option<&str>) -> R<Value> {
    let mut parsed = read_json(file, |e| format!("설정 파일을 읽을 수 없습니다: {file} ({e})"), |e| format!("설정 파일 JSON이 올바르지 않습니다: {file} ({e})"))?;
    check_config(&parsed)?;
    if let Some(run) = run.filter(|r| !r.is_empty()) {
        let local = format!("{}/{LOCAL_CONFIG_NAME}", run.replace('\\', "/").trim_end_matches('/'));
        apply_local_override(&mut parsed, &local)?;
        super::models::apply_run(&mut parsed, run)?;
    }
    Ok(parsed)
}

fn check_config(parsed: &Value) -> R<()> {
    let top = obj(Some(parsed), || "설정 파일의 최상위는 객체여야 합니다.".into())?;
    check_keys(top, &["allowedModels", "runners", "fallback", "workerRetries", "rejectLimit", "noReportRetries", "sessionRestarts", "ci", "jev"], "설정")?;
    check_jev(top.get("jev"), top.get("allowedModels"))?;
    for key in ["workerRetries", "rejectLimit", "noReportRetries", "sessionRestarts"] {
        if !is_integer(top.get(key)).is_some_and(|f| f >= 0.0) {
            return Err(format!("{key}는 0 이상의 정수여야 합니다: {}", top.get(key).map(Value::to_string).unwrap_or_default()));
        }
    }
    if !is_string_array(top.get("allowedModels")) {
        return Err("allowedModels는 문자열 배열이어야 합니다.".into());
    }
    let allowed = strings(&top["allowedModels"]);
    let runners = obj(top.get("runners"), || "runners는 객체여야 합니다.".into())?;
    for (name, r) in runners {
        check_runner(name, r)?;
    }
    let fallback = obj(top.get("fallback"), || "fallback은 객체여야 합니다.".into())?;
    let ci = obj(top.get("ci"), || "ci는 객체여야 합니다.".into())?;
    check_keys(ci, &["mergeQueue", "cacheKey", "excludeTests"], "ci")?;
    if !matches!(ci["mergeQueue"].as_str(), Some("github" | "local")) {
        return Err(format!("ci.mergeQueue는 'github' 또는 'local'이어야 합니다: {}", ci["mergeQueue"]));
    }
    if !is_string_array(ci.get("cacheKey")) {
        return Err("ci.cacheKey는 문자열 배열이어야 합니다.".into());
    }
    if !is_string_array(ci.get("excludeTests")) {
        return Err("ci.excludeTests는 문자열 배열이어야 합니다.".into());
    }
    if let Some(model) = allowed.iter().find(|m| !runners.contains_key(**m)) {
        return Err(format!("허용된 모델 {model}의 runners 항목이 없습니다."));
    }
    for (from, to) in fallback {
        if !to.as_str().is_some_and(|t| allowed.contains(&t)) {
            return Err(format!("fallback.{from}의 대체 모델 {}가 허용 목록(allowedModels)에 없습니다.", crate::jsx::js_str(Some(to))));
        }
    }
    Ok(())
}

fn check_runner(name: &str, r: &Value) -> R<()> {
    let bad_command = || format!("runners.{name}.command는 문자열 배열이어야 합니다.");
    let r = r.as_object().filter(|r| is_string_array(r.get("command"))).ok_or_else(bad_command)?;
    if let Some(k) = r.keys().find(|k| !["command", "cli", "via", "modelId", "temporary", "publicOnly", "secretEnv", "tiers"].contains(&k.as_str())) {
        return Err(format!("runners.{name}에 알 수 없는 키 {k}가 있습니다."));
    }
    if r.get("publicOnly").is_some_and(|v| !v.is_boolean()) {
        return Err(format!("runners.{name}.publicOnly는 true 또는 false여야 합니다."));
    }
    if let Some(tiers) = r.get("tiers") {
        let ok = tiers.as_object().is_some_and(|t| !t.is_empty() && t.iter().all(|(k, v)| (k == "쉬움" || k == "어려움") && v.as_str().is_some_and(|s| !s.is_empty())));
        if !ok {
            return Err(format!("runners.{name}.tiers는 쉬움·어려움을 키로 하는 모델 ID 객체여야 합니다."));
        }
        if !r.get("modelId").and_then(Value::as_str).is_some_and(|m| strings(&r["command"]).contains(&m)) {
            return Err(format!("runners.{name}.tiers를 쓰려면 modelId가 명령 안에 있어야 합니다."));
        }
    }
    if let Some(v) = r.get("secretEnv") {
        if !is_string_array(Some(v)) || strings(v).iter().any(|n| !SECRET_NAME.is_match(n)) {
            return Err(format!("runners.{name}.secretEnv는 대문자 환경 변수 이름의 배열이어야 합니다."));
        }
    }
    if r.get("cli").is_some_and(|v| !matches!(v.as_str(), Some("pi" | "agy" | "claude"))) {
        return Err(format!("runners.{name}.cli는 pi, agy, claude 중 하나여야 합니다."));
    }
    if r.get("via").is_some_and(|v| !matches!(v.as_str(), Some("pi" | "direct"))) {
        return Err(format!("runners.{name}.via는 pi 또는 direct여야 합니다."));
    }
    for k in ["modelId", "temporary"] {
        if r.get(k).is_some_and(|v| !v.as_str().is_some_and(|s| !s.is_empty())) {
            return Err(format!("runners.{name}.{k}는 비어 있지 않은 문자열이어야 합니다."));
        }
    }
    Ok(())
}

fn check_jev(jev: Option<&Value>, allowed: Option<&Value>) -> R<()> {
    let jev = obj(jev, || "jev는 객체여야 합니다.".into())?;
    check_keys(jev, &["endpoint", "model", "timeoutMs", "yes", "no", "routing"], "jev")?;
    if !jev["endpoint"].as_str().is_some_and(|e| ENDPOINT.is_match(e)) {
        return Err("jev.endpoint는 https:// 주소여야 합니다.".into());
    }
    if !jev["model"].as_str().is_some_and(|m| !m.is_empty()) {
        return Err("jev.model은 비어 있지 않은 문자열이어야 합니다.".into());
    }
    if !is_integer(jev.get("timeoutMs")).is_some_and(|f| f > 0.0) {
        return Err("jev.timeoutMs는 양의 정수여야 합니다.".into());
    }
    let prob = |k: &str| jev.get(k).and_then(Value::as_f64).filter(|v| *v > 0.0 && *v < 1.0);
    if !matches!((prob("yes"), prob("no")), (Some(yes), Some(no)) if no < yes) {
        return Err("jev.yes와 jev.no는 0과 1 사이이고 no < yes여야 합니다.".into());
    }
    let routing = obj(jev.get("routing"), || "jev.routing은 객체여야 합니다.".into())?;
    check_keys(routing, &["workerModels", "types", "difficulty"], "jev.routing")?;
    let texts = |o: &Map<String, Value>, place: &str| -> R<()> {
        match o.iter().find(|(_, v)| !v.as_str().is_some_and(|s| !js_trim(s).is_empty())) {
            Some((k, _)) => Err(format!("{place}.{k}는 비어 있지 않은 설명이어야 합니다.")),
            None => Ok(()),
        }
    };
    let wm = routing["workerModels"].as_object().filter(|o| !o.is_empty()).ok_or_else(|| "jev.routing.workerModels는 모델 하나 이상의 설명이 든 객체여야 합니다.".to_string())?;
    if is_string_array(allowed) {
        let allowed = strings(allowed.expect("checked"));
        if let Some(k) = wm.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(format!("jev.routing.workerModels의 {k}가 허용 목록(allowedModels)에 없습니다."));
        }
    }
    texts(wm, "jev.routing.workerModels")?;
    for (key, names) in [("types", ["작업", "조사"]), ("difficulty", ["쉬움", "어려움"])] {
        let o = obj(routing.get(key), || format!("jev.routing.{key}는 객체여야 합니다."))?;
        check_keys(o, &names, &format!("jev.routing.{key}"))?;
        texts(o, &format!("jev.routing.{key}"))?;
    }
    Ok(())
}

fn apply_local_override(cfg: &mut Value, file: &str) -> R<()> {
    if !Path::new(file).exists() {
        return Ok(());
    }
    let local = read_json(file, |e| format!("로컬 설정 {file}을 읽을 수 없습니다({e})."), |e| format!("로컬 설정 {file}을 읽을 수 없습니다({e})."))?;
    let top = obj(Some(&local), || format!("로컬 설정 {file}의 최상위는 객체여야 합니다."))?;
    check_keys(top, &["runners"], &format!("로컬 설정 {file}"))?;
    let runners = obj(top.get("runners"), || "로컬 설정의 runners는 객체여야 합니다.".into())?;
    for (name, r) in runners {
        if cfg["runners"].get(name).is_none() {
            return Err(format!("로컬 설정의 runners.{name}은 기본 설정에 없는 모델입니다."));
        }
        let r = obj(Some(r), || format!("로컬 설정의 runners.{name}은 객체여야 합니다."))?;
        if let Some(k) = r.keys().find(|k| !(*k == "publicOnly" || (*k == "cli" && name == "gemini"))) {
            return Err(format!("로컬 설정 runners.{name}에 알 수 없는 키 {k}가 있습니다."));
        }
        if let Some(cli) = r.get("cli") {
            match cli.as_str() {
                Some("agy") => {
                    let mut next = agy_gemini_runner();
                    if let Some(p) = cfg["runners"][name].get("publicOnly") {
                        next["publicOnly"] = p.clone();
                    }
                    cfg["runners"][name] = next;
                }
                Some("pi") => {}
                _ => return Err("로컬 설정의 runners.gemini.cli는 agy 또는 pi여야 합니다.".into()),
            }
        }
        if let Some(p) = r.get("publicOnly") {
            if !p.is_boolean() {
                return Err(format!("로컬 설정의 runners.{name}.publicOnly는 true 또는 false여야 합니다."));
            }
            cfg["runners"][name]["publicOnly"] = p.clone();
        }
    }
    Ok(())
}
