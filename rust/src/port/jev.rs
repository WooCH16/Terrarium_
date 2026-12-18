//! operator/jev.mjs: TypeSafe System One(Jev) 호출. 키는 인자·출력·기록에 남기지 않는다.
use super::env_file::read_secret;
use super::exec::Env;
use crate::jsx::{get, js_str, utf16_prefix};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub const KEY_NAME: &str = "TYPESAFE_API_KEY";
pub const RETRIES: u32 = 2;
const BACKOFF_MS: [u64; 2] = [1000, 3000];

#[derive(Debug)]
pub struct JevError {
    pub message: String,
    pub retryable: bool,
    pub retry_after_ms: Option<u64>,
}
fn fatal(message: impl Into<String>) -> JevError {
    JevError { message: message.into(), retryable: false, retry_after_ms: None }
}
fn retryable(message: String, retry_after_ms: Option<u64>) -> JevError {
    JevError { message, retryable: true, retry_after_ms }
}

/// (키, 출처 설명) 또는 None.
pub fn find_jev_key(env: &Env, run: Option<&str>, harness_dir: Option<&str>) -> Result<Option<(String, String)>, String> {
    Ok(read_secret(KEY_NAME, env, run, harness_dir)?.map(|s| (s.value, s.source)))
}

/// 물은 질문마다 같은 이름·같은 타입의 답이 있어야 한다.
pub fn check_answers(questions: &Value, body: &Value) -> Result<(), JevError> {
    let answers = get(body, "answers").and_then(Value::as_object);
    let model_ok = get(body, "model").and_then(Value::as_str).is_some_and(|m| !m.is_empty());
    let (Some(answers), true) = (answers, model_ok) else { return Err(fatal("Jev 응답 모양이 다릅니다(model, answers 없음).")) };
    let empty = serde_json::Map::new();
    for (name, q) in questions.as_object().unwrap_or(&empty) {
        let a = answers.get(name).filter(|a| a.is_object() && a.get("type") == q.get("type"));
        let Some(a) = a else { return Err(fatal(format!("Jev 응답에 질문 {name}의 답이 없거나 타입이 다릅니다."))) };
        match q.get("type").and_then(Value::as_str) {
            Some("noul") => {
                if !a.get("noul").and_then(Value::as_f64).is_some_and(|p| (0.0..=1.0).contains(&p)) {
                    return Err(fatal(format!("Jev 응답의 {name}.noul이 0~1 사이 숫자가 아닙니다.")));
                }
            }
            Some("choice") => {
                let in_options = a.get("choice").and_then(Value::as_str).is_some_and(|c| q.get("criteria").and_then(Value::as_object).is_some_and(|o| o.contains_key(c)));
                if !in_options || !a.get("probabilities").is_some_and(Value::is_object) {
                    return Err(fatal(format!("Jev 응답의 {name}.choice가 보기에 없습니다.")));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn is_timeout(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(e) = current {
        if e.downcast_ref::<std::io::Error>().is_some_and(|io| matches!(io.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)) {
            return true;
        }
        current = e.source();
    }
    false
}

/// 429·5xx의 retry-after(초). 머리가 없으면 0(원본의 Number(null)과 같다: 곧바로 다시 부른다), 숫자가 아니면 None.
fn retry_after_ms(header: Option<&str>) -> Option<u64> {
    let t = header.map(str::trim).unwrap_or("");
    let n = if t.is_empty() { Some(0.0) } else { t.parse::<f64>().ok() };
    n.filter(|n| n.is_finite() && *n >= 0.0).map(|n| (n.min(60.0) * 1000.0) as u64)
}

/// 한 번의 HTTP 요청. 시험은 가짜 fetch를 넣는다.
pub struct HttpRequest<'a> {
    pub url: &'a str,
    pub headers: [(&'static str, String); 2],
    pub body: &'a str,
    pub timeout_ms: u64,
}
pub struct HttpReply {
    pub status: u16,
    pub retry_after: Option<String>,
    pub text: String,
}
pub enum HttpFail {
    TimedOut,
    /// 연결 실패 등. 문장은 원본의 fetch 오류 첫 줄
    Failed(String),
}
pub type Transport<'a> = &'a dyn Fn(&HttpRequest) -> Result<HttpReply, HttpFail>;

pub fn https(request: &HttpRequest) -> Result<HttpReply, HttpFail> {
    let failed = || HttpFail::Failed("fetch failed".into());
    let tls = native_tls::TlsConnector::new().map_err(|_| failed())?;
    let agent = ureq::AgentBuilder::new().tls_connector(Arc::new(tls)).timeout(Duration::from_millis(request.timeout_ms)).build();
    let mut post = agent.post(request.url);
    for (name, value) in &request.headers {
        post = post.set(name, value);
    }
    let res = match post.send_string(request.body) {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(ureq::Error::Transport(t)) => return Err(if is_timeout(&t) { HttpFail::TimedOut } else { failed() }),
    };
    let status = res.status();
    let retry_after = res.header("retry-after").map(str::to_string);
    Ok(HttpReply { status, retry_after, text: res.into_string().unwrap_or_default() })
}

pub fn ask_jev(jev: &Value, key: Option<&str>, state: &Value, questions: &Value, transport: Transport) -> Result<Value, JevError> {
    let Some(key) = key.filter(|k| !k.is_empty()) else { return Err(fatal(format!("{KEY_NAME}가 없습니다. 환경 변수나 실행 폴더의 .env에 넣으세요."))) };
    if !questions.as_object().is_some_and(|q| !q.is_empty()) {
        return Err(fatal("질문이 없습니다."));
    }
    let timeout_ms = get(jev, "timeoutMs").and_then(Value::as_f64).unwrap_or(0.0).max(1.0) as u64;
    let mut request_body = json!({ "model": get(jev, "model"), "state": state, "questions": questions });
    if let Some(o) = request_body.as_object_mut() {
        if get(jev, "model").is_none() {
            o.shift_remove("model");
        }
    }
    let url = js_str(get(jev, "endpoint"));
    let body = request_body.to_string();
    let request = HttpRequest { url: &url, headers: [("content-type", "application/json".into()), ("authorization", format!("Bearer {key}"))], body: &body, timeout_ms };
    let HttpReply { status, retry_after: after, text } = transport(&request).map_err(|e| match e {
        HttpFail::TimedOut => retryable(format!("Jev 호출 시간 초과({timeout_ms}ms)"), None),
        HttpFail::Failed(m) => retryable(format!("Jev 호출 실패: {}", m.split('\n').next().unwrap_or("")), None),
    })?;
    if status != 200 {
        let detail = match serde_json::from_str::<Value>(&text) {
            Ok(v) => match get(&v, "detail") {
                Some(Value::String(d)) => d.clone(),
                d => utf16_prefix(&d.filter(|d| !d.is_null()).cloned().unwrap_or_else(|| json!("")).to_string(), 200),
            },
            Err(_) => utf16_prefix(&text, 200),
        };
        let limit = if status == 429 { "(요청 한도 초과)" } else { "" };
        let tail = if detail.is_empty() { String::new() } else { format!(": {detail}") };
        let message = format!("Jev 응답 {status}{limit}{tail}");
        return Err(if status == 429 || status >= 500 { retryable(message, retry_after_ms(after.as_deref())) } else { fatal(message) });
    }
    let body: Value = serde_json::from_str(&text).map_err(|_| fatal("Jev 응답이 JSON이 아닙니다."))?;
    check_answers(questions, &body)?;
    Ok(body)
}

/// 일시적 실패는 retries번까지 다시 부른다. 성공하면 (응답, 몇 번째).
pub fn ask_jev_with_retry(jev: &Value, key: Option<&str>, state: &Value, questions: &Value, sleep: &dyn Fn(u64), retries: u32, transport: Transport) -> Result<(Value, u32), JevError> {
    let mut attempt = 1;
    loop {
        match ask_jev(jev, key, state, questions, transport) {
            Ok(v) => return Ok((v, attempt)),
            Err(mut e) => {
                if !e.retryable || attempt > retries {
                    if e.retryable {
                        e.message = format!("{} ({attempt}번 시도)", e.message);
                    }
                    return Err(e);
                }
                sleep(e.retry_after_ms.unwrap_or(BACKOFF_MS[(attempt as usize - 1).min(BACKOFF_MS.len() - 1)]));
                attempt += 1;
            }
        }
    }
}

/// Noul 확률을 예·아니오·애매로 읽는다.
pub fn read_noul(p: f64, yes: f64, no: f64) -> &'static str {
    if p >= yes {
        "예"
    } else if p <= no {
        "아니오"
    } else {
        "애매"
    }
}
