//! operator/model-exec.mjs의 출력 관찰기: 실행 출력에서 실제 모델 이름과 응답 본문을 읽는다.
use crate::jsx::{get, str_or_empty, truthy, utf16_prefix};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

/// 줄바꿈 없이 쌓이는 출력의 상한(바이트).
const MAX_OUT: usize = 4 * 1024 * 1024;

static AGY_LOG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"Print mode: starting[^\n]*(?-u:\b)model="([^"]+)""#).expect("regex"));

/// JSON.parse처럼 짝 없는 서로게이트 이스케이프가 있어도 읽는다(그 자리는 U+FFFD).
pub fn parse_line(l: &str) -> Option<Value> {
    serde_json::from_str(l).ok().or_else(|| l.contains("\\u").then(|| serde_json::from_str(&replace_lone_surrogates(l)).ok()).flatten())
}

fn replace_lone_surrogates(l: &str) -> String {
    let b = l.as_bytes();
    let unit = |i: usize| -> Option<u32> {
        if b.get(i) != Some(&b'\\') || b.get(i + 1) != Some(&b'u') {
            return None;
        }
        u32::from_str_radix(l.get(i + 2..i + 6)?, 16).ok()
    };
    let mut out = String::with_capacity(l.len());
    let (mut from, mut i) = (0, 0);
    while i < b.len() {
        if b[i] != b'\\' {
            i += 1;
            continue;
        }
        match unit(i) {
            Some(0xD800..=0xDBFF) if matches!(unit(i + 6), Some(0xDC00..=0xDFFF)) => i += 12,
            Some(0xD800..=0xDFFF) => {
                out.push_str(&l[from..i]);
                out.push_str("\\ufffd");
                i += 6;
                from = i;
            }
            // 다른 이스케이프(\\\\ 포함)는 두 글자를 건너뛴다
            _ => i += 2,
        }
    }
    out.push_str(&l[from..]);
    out
}

pub fn agy_log_model(log: &str) -> Option<String> {
    AGY_LOG.captures(log).map(|c| c[1].to_string())
}

#[derive(Default)]
struct Pi {
    model: Option<String>,
    provider: Option<String>,
    text: String,
    error: Option<String>,
}
#[derive(Default)]
struct Claude {
    init_model: Option<String>,
    result: Option<Value>,
}
#[derive(Default)]
struct Agy {
    model: Option<String>,
    result: Option<Value>,
}
enum Kind {
    Pi(Pi),
    Claude(Claude),
    Agy(Agy),
    None,
}

pub struct Observer {
    buf: String,
    kind: Kind,
}

fn nonempty(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

impl Pi {
    fn line(&mut self, l: &str) {
        if !l.starts_with(r#"{"type":"message_"#) && !l.starts_with(r#"{"type":"turn_end""#) {
            return;
        }
        if !l.contains(r#""role":"assistant""#) {
            return;
        }
        let Some(ev) = parse_line(l) else { return };
        let Some(m) = get(&ev, "message") else { return };
        if get(m, "role").and_then(Value::as_str) != Some("assistant") {
            return;
        }
        if let Some(model) = nonempty(get(m, "model")) {
            self.model = Some(model);
            if let Some(p) = get(m, "provider").and_then(Value::as_str) {
                self.provider = Some(p.to_string());
            }
        }
        if get(m, "stopReason").and_then(Value::as_str) == Some("error") || truthy(get(m, "errorMessage")) {
            self.error = Some(match get(m, "errorMessage") {
                None | Some(Value::Null) => "Pi 오류".to_string(),
                v => crate::jsx::js_str(v),
            });
        }
        if get(&ev, "type").and_then(Value::as_str) == Some("message_end") {
            if let Some(content) = get(m, "content").and_then(Value::as_array) {
                let t: String = content.iter().filter(|c| get(c, "type").and_then(Value::as_str) == Some("text")).filter_map(|c| get(c, "text").and_then(Value::as_str)).collect();
                if !t.is_empty() {
                    self.text = t;
                }
            }
        }
    }
}
impl Claude {
    fn line(&mut self, l: &str) {
        let Some(ev) = parse_line(l) else { return };
        let Some(o) = ev.as_object() else { return };
        let kind = o.get("type");
        if kind.and_then(Value::as_str) == Some("system") && o.get("subtype").and_then(Value::as_str) == Some("init") {
            if let Some(m) = nonempty(o.get("model")) {
                self.init_model = Some(m);
            }
        } else if kind.and_then(Value::as_str) == Some("result") || (kind.is_none() && (o.contains_key("result") || o.contains_key("modelUsage"))) {
            self.result = Some(ev);
        }
    }
}
impl Agy {
    fn line(&mut self, l: &str) {
        if !l.starts_with(r#"{"event":"init""#) && !l.starts_with(r#"{"event":"result""#) {
            return;
        }
        let Some(ev) = parse_line(l) else { return };
        match get(&ev, "event").and_then(Value::as_str) {
            Some("init") => {
                if let Some(m) = nonempty(ev.get("init").and_then(|i| i.get("model"))) {
                    self.model = Some(m);
                }
            }
            Some("result") => self.result = Some(get(&ev, "result").filter(|r| !r.is_null()).cloned().unwrap_or_else(|| json!({}))),
            _ => {}
        }
    }
}

impl Observer {
    pub fn new(cli: &str) -> Observer {
        let kind = match cli {
            "pi" => Kind::Pi(Pi::default()),
            "claude" => Kind::Claude(Claude::default()),
            "agy" => Kind::Agy(Agy::default()),
            _ => Kind::None,
        };
        Observer { buf: String::new(), kind }
    }
    fn line(&mut self, l: &str) {
        // pi와 agy는 줄 끝의 \r을 떼고, claude는 그대로 JSON으로 푼다
        match &mut self.kind {
            Kind::Pi(o) => o.line(l.strip_suffix('\r').unwrap_or(l)),
            Kind::Agy(o) => o.line(l.strip_suffix('\r').unwrap_or(l)),
            Kind::Claude(o) => o.line(l),
            Kind::None => {}
        }
    }
    pub fn write(&mut self, chunk: &str) {
        if matches!(self.kind, Kind::None) {
            return;
        }
        self.buf.push_str(chunk);
        let buf = std::mem::take(&mut self.buf);
        let mut rest = buf.as_str();
        while let Some(i) = rest.find('\n') {
            self.line(&rest[..i]);
            rest = &rest[i + 1..];
        }
        if rest.len() <= MAX_OUT {
            self.buf = rest.to_string();
        }
    }
    /// { text, model, trace, error } (agy는 denied도). log는 agy의 --log-file 내용.
    pub fn finish(&mut self, log: Option<&str>) -> Value {
        let buf = std::mem::take(&mut self.buf);
        if !buf.is_empty() {
            self.line(&buf);
        }
        match &self.kind {
            Kind::Pi(o) => {
                let full = o.model.as_ref().map(|m| match o.provider.as_deref().filter(|p| !p.is_empty()) {
                    Some(p) => format!("{p}/{m}"),
                    None => m.clone(),
                });
                let trace = full.as_ref().map(|f| format!("pi: message.provider/model={f}"));
                json!({ "text": o.text, "model": full, "trace": trace, "error": o.error })
            }
            Kind::Claude(o) => {
                let r = o.result.as_ref();
                let used = r.and_then(|r| get(r, "modelUsage")).and_then(Value::as_object).map(|m| m.keys().cloned().collect::<Vec<_>>().join(",")).filter(|s| !s.is_empty());
                let failed = r.is_some_and(|r| truthy(get(r, "is_error")) || str_or_empty(get(r, "subtype")).starts_with("error"));
                let error = match r {
                    None => Some("claude가 결과 줄 없이 끝났습니다.".to_string()),
                    Some(r) if failed => {
                        let joined = get(r, "errors").and_then(Value::as_array).map(|a| a.iter().map(|x| str_or_empty(Some(x))).collect::<Vec<_>>().join("; "));
                        let first = [get(r, "result").cloned(), joined.map(Value::from), get(r, "subtype").cloned()].into_iter().flatten().find(|v| truthy(Some(v)));
                        let text = first.map(|v| crate::jsx::js_str(Some(&v))).unwrap_or_else(|| "claude 오류".into());
                        Some(utf16_prefix(&text, 300))
                    }
                    Some(_) => None,
                };
                let model = used.clone().or_else(|| o.init_model.clone());
                let trace = used.map(|u| format!("claude: modelUsage={u}")).or_else(|| o.init_model.as_ref().map(|m| format!("claude: init.model={m}")));
                let text = r.and_then(|r| get(r, "result")).and_then(Value::as_str).unwrap_or("");
                json!({ "text": text, "model": model, "trace": trace, "error": error })
            }
            Kind::Agy(o) => {
                let r = o.result.as_ref();
                let logged = log.and_then(agy_log_model);
                let actual = o.model.clone().or_else(|| logged.clone());
                let ok = r.and_then(|r| get(r, "status")).and_then(Value::as_str) == Some("SUCCESS");
                let conv = nonempty(r.and_then(|r| get(r, "conversation_id")));
                let trace = match (&logged, &conv, ok) {
                    (Some(l), Some(c), true) => Some(format!("agy: conversation_id={c}, log model=\"{l}\"")),
                    _ => None,
                };
                let error = (!ok).then(|| {
                    let pick = [r.and_then(|r| get(r, "error")), r.and_then(|r| get(r, "status"))].into_iter().flatten().find(|v| !v.is_null());
                    utf16_prefix(&pick.map(|v| crate::jsx::js_str(Some(v))).unwrap_or_else(|| "agy가 결과 줄 없이 끝났습니다.".into()), 300)
                });
                let denied: Vec<String> = r
                    .and_then(|r| get(r, "denied_actions"))
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(|d| match get(d, "action") { None | Some(Value::Null) => "?".to_string(), v => crate::jsx::js_str(v) }).collect())
                    .unwrap_or_default();
                let text = r.and_then(|r| get(r, "response")).and_then(Value::as_str).unwrap_or("");
                json!({ "text": text, "model": actual, "trace": trace, "error": error, "denied": denied })
            }
            Kind::None => json!({ "text": "", "model": null, "trace": null, "error": null }),
        }
    }
}

/// 요청한 모델 값과 출력에서 읽은 실제 모델 이름이 맞는지.
pub fn model_matches(kind: &str, actual: Option<&str>) -> bool {
    let family = match kind {
        "claude" | "gemini" | "muse" | "opencode" => kind,
        _ => return false,
    };
    actual.is_some_and(|a| !a.is_empty() && a.to_lowercase().contains(family))
}
