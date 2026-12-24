//! 앱에서 난 오류의 기록과, 사용자가 켰을 때 Sentry로 보낼 내용(ADR 0018, docs/plans/plan-sentry.md).
//! 기록은 이 PC의 앱 데이터 폴더에만 남는다. 보낼 내용은 event()가 정해 둔 칸만 새로 만들고, 메시지의 글은 넣지 않는다.
//! panic 훅에서도 불리므로 여기 함수는 panic을 내지 않는다.
use crate::policy::find_secret;
use crate::port::exec::Env;
use crate::port::sys;
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

pub const MAX_RECORDS: usize = 20;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
pub const KEEP_MS: i64 = 30 * DAY_MS;
/// 같은 오류는 하루에 한 번만 보낸다(되풀이되는 오류가 한 달 한도를 다 쓰지 않게).
pub const RESEND_MS: i64 = DAY_MS;
const MAX_MESSAGE: usize = 500;

static SAFE_PLACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._/@+-]{1,160}(:[0-9]{1,7}){0,2}$").expect("정규식"));
static SAFE_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9][0-9A-Za-z.+-]{0,39}$").expect("정규식"));
static EMAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").expect("정규식"));
static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^\s"'<>)]+"#).expect("정규식"));
static SECRET_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)KEY|TOKEN|SECRET|PASSWORD|PASSWD|CREDENTIAL").expect("정규식"));

/// 오류의 종류. 보내는 이름은 여기 적힌 것뿐이다.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Panic,
    Screen,
    UpdateCheck,
    UpdateDownload,
    Settings,
    Window,
}
impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Panic, Kind::Screen, Kind::UpdateCheck, Kind::UpdateDownload, Kind::Settings, Kind::Window];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Panic => "panic",
            Kind::Screen => "screen",
            Kind::UpdateCheck => "update-check",
            Kind::UpdateDownload => "update-download",
            Kind::Settings => "settings-write",
            Kind::Window => "window",
        }
    }
    fn parse(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// 소스 파일의 자리. 빌드한 PC의 폴더(사용자 이름)가 남지 않게 저장소 안의 경로만 남긴다.
pub fn source_place(file: &str, line: u32) -> String {
    let f = file.replace('\\', "/");
    let after = |mark: &str| f.rfind(mark).map(|i| f[i + mark.len()..].to_string());
    let short = if let Some(rest) = after("/rust/shell/src/") {
        format!("rust/shell/src/{rest}")
    } else if let Some(rest) = after("/rust/src/") {
        format!("rust/src/{rest}")
    } else if let Some(rest) = f.strip_prefix("src/") {
        format!("rust/shell/src/{rest}") // 껍데기 자신은 상대 경로로 컴파일된다
    } else if let Some(rest) = f.find("/registry/src/").and_then(|i| f[i + "/registry/src/".len()..].split_once('/')) {
        format!("crate/{}", rest.1)
    } else if let Some(i) = f.find("/library/").filter(|_| f.contains("rustc/")) {
        format!("std{}", &f[i..])
    } else {
        format!("other/{}", f.rsplit('/').next().unwrap_or(""))
    };
    safe_place(format!("{short}:{line}"))
}

/// 화면의 자리. 앱이 내준 파일이 아니면 이름을 남기지 않는다.
pub fn screen_place(url: &str, line: u64, col: u64) -> String {
    let path = url.strip_prefix("http://app.localhost/").or_else(|| url.strip_prefix("app://localhost/")).unwrap_or("");
    let path = path.split(['?', '#']).next().unwrap_or("");
    if path.is_empty() {
        return "screen".into();
    }
    match safe_place(format!("{path}:{line}:{col}")) {
        p if p == "unknown" => "screen".into(),
        p => p,
    }
}
fn safe_place(place: String) -> String {
    if SAFE_PLACE.is_match(&place) { place } else { "unknown".into() }
}

pub struct Reports {
    dir: String,
    version: String,
    os: String,
    /// 이 PC의 기록에서도 가릴 말과 대신 적을 말(긴 것부터)
    hide: Vec<(Regex, &'static str)>,
    lock: Mutex<()>,
}

impl Reports {
    pub fn new(dir: &str, version: &str, os: &str, env: &Env) -> Reports {
        let mut words: Vec<(String, &'static str)> = env
            .iter()
            .filter_map(|(name, value)| {
                let upper = name.to_ascii_uppercase();
                let instead = match upper.as_str() {
                    "USERPROFILE" => "~",
                    "USERNAME" => "<사용자>",
                    "COMPUTERNAME" => "<PC>",
                    _ if SECRET_NAME.is_match(name) && value.len() >= 8 => "<가림>",
                    _ => return None,
                };
                (value.chars().count() >= 2).then(|| (value.clone(), instead))
            })
            .collect();
        words.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
        // 경로는 \와 /가 섞여 나온다
        let hide = words.into_iter().filter_map(|(w, instead)| Some((Regex::new(&format!("(?i){}", regex::escape(&w.replace('\\', "/")).replace('/', r"[\\/]+"))).ok()?, instead))).collect();
        Reports { dir: dir.into(), version: version.into(), os: os.into(), hide, lock: Mutex::new(()) }
    }
    pub fn dir(&self) -> &str {
        &self.dir
    }

    /// 이 PC에만 남기는 메시지. 키로 보이는 것이 있으면 통째로 버린다.
    pub fn scrub(&self, text: &str) -> String {
        if find_secret(text) {
            return "<가림>".into();
        }
        let mut out: String = text.chars().take(4 * MAX_MESSAGE).collect();
        for (word, instead) in &self.hide {
            out = word.replace_all(&out, *instead).into_owned();
        }
        out = URL.replace_all(&out, "<주소>").into_owned();
        out = EMAIL.replace_all(&out, "<메일>").into_owned();
        out.chars().take(MAX_MESSAGE).collect()
    }

    /// 잠금을 기다리다 멈추지 않는다(잠근 채로 panic이 나면 같은 스레드가 여기로 다시 온다).
    fn guard(&self) -> Option<MutexGuard<'_, ()>> {
        for _ in 0..50 {
            match self.lock.try_lock() {
                Ok(g) => return Some(g),
                Err(std::sync::TryLockError::Poisoned(p)) => return Some(p.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        None
    }
    fn file(&self, id: &str) -> String {
        format!("{}/{id}.json", self.dir)
    }
    fn write(&self, record: &Value) {
        let Some(id) = record["id"].as_str() else { return };
        let (file, tmp) = (self.file(id), format!("{}.tmp", self.file(id)));
        let _ = std::fs::create_dir_all(&self.dir).and_then(|()| std::fs::write(&tmp, record.to_string())).and_then(|()| std::fs::rename(&tmp, &file));
    }
    /// 최근 것부터. 읽지 못하는 파일은 넘어간다.
    fn read_all(&self) -> Vec<Value> {
        let mut all: Vec<Value> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let record: Value = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
                (record["id"].as_str() == name.strip_suffix(".json")).then_some(record)
            })
            .collect();
        all.sort_by_key(|r| std::cmp::Reverse(r["last"].as_i64().unwrap_or(0)));
        all
    }

    /// 한 건을 남긴다. 같은 버전의 같은 자리에서 난 같은 종류는 횟수만 올린다. 쓰지 못하면 조용히 넘어간다.
    pub fn record(&self, kind: Kind, place: &str, message: &str) {
        self.record_at(kind, place, message, sys::now_ms());
    }
    fn record_at(&self, kind: Kind, place: &str, message: &str, now: i64) {
        let place = safe_place(place.to_string());
        let hash = Sha256::digest(format!("{}|{place}|{}", kind.name(), self.version));
        let id: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
        let message = self.scrub(message);
        let Some(_guard) = self.guard() else { return };
        let old: Value = std::fs::read(self.file(&id)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        self.write(&json!({
            "id": id, "kind": kind.name(), "place": place, "message": message, "version": self.version, "os": self.os,
            "first": old["first"].as_i64().unwrap_or(now), "last": now, "count": old["count"].as_u64().unwrap_or(0).saturating_add(1),
            "sent": old["sent"].as_u64().unwrap_or(0), "sentAt": old["sentAt"].as_i64().unwrap_or(0),
        }));
        for (i, r) in self.read_all().iter().enumerate() {
            if i >= MAX_RECORDS || now - r["last"].as_i64().unwrap_or(0) > KEEP_MS {
                if let Some(id) = r["id"].as_str() {
                    let _ = std::fs::remove_file(self.file(id));
                }
            }
        }
    }

    pub fn list(&self) -> Vec<Value> {
        let _guard = self.guard();
        self.read_all()
    }
    pub fn clear(&self) {
        let _guard = self.guard();
        for r in self.read_all() {
            if let Some(id) = r["id"].as_str() {
                let _ = std::fs::remove_file(self.file(id));
            }
        }
    }

    /// 지금까지의 기록은 보내지 않은 채 넘어간다(보내기를 켤 때).
    pub fn skip_unsent(&self) {
        let _guard = self.guard();
        for mut r in self.read_all() {
            r["sent"] = r["count"].clone();
            self.write(&r);
        }
    }
    /// 지금 보낼 기록
    pub fn due(&self, now: i64) -> Vec<Value> {
        let n = |r: &Value, k: &str| r[k].as_u64().unwrap_or(0);
        self.list().into_iter().filter(|r| n(r, "count") > n(r, "sent") && now - r["sentAt"].as_i64().unwrap_or(0) >= RESEND_MS).collect()
    }
    /// 보낸 것을 적는다. 보내는 사이에 지웠으면 되살리지 않고, 더 난 횟수는 남긴다.
    pub fn mark_sent(&self, sent: &Value, now: i64) {
        let _guard = self.guard();
        let Some(mut r) = self.read_all().into_iter().find(|r| r["id"] == sent["id"]) else { return };
        r["sent"] = sent["count"].clone();
        r["sentAt"] = json!(now);
        self.write(&r);
    }
}

/// Sentry에 보내는 내용의 전부. 기록 파일을 믿지 않고 칸마다 모양을 다시 본다. 메시지는 넣지 않는다.
pub fn event(record: &Value, event_id: &str) -> Option<Value> {
    let text = |k: &str| record[k].as_str().unwrap_or("");
    let kind = Kind::parse(text("kind"))?.name();
    let place = Some(text("place")).filter(|p| SAFE_PLACE.is_match(p))?;
    let version = Some(text("version")).filter(|v| SAFE_VERSION.is_match(v))?;
    let os = Some(text("os")).filter(|v| SAFE_VERSION.is_match(v)).unwrap_or("0");
    let mut parts = place.split(':');
    let mut frame = json!({ "filename": parts.next().unwrap_or(""), "in_app": true });
    for (name, value) in ["lineno", "colno"].into_iter().zip(parts) {
        frame[name] = json!(value.parse::<u64>().unwrap_or(0));
    }
    Some(json!({
        "event_id": event_id,
        "timestamp": record["last"].as_i64().unwrap_or(0) as f64 / 1000.0,
        "platform": "other",
        "level": "error",
        "release": format!("terrarium@{version}"),
        "sdk": { "name": "terrarium", "version": version, "settings": { "infer_ip": "never" } },
        "contexts": { "os": { "name": "Windows", "version": os } },
        "tags": { "kind": kind },
        "extra": { "count": record["count"].as_u64().unwrap_or(1) },
        "fingerprint": [kind, place],
        "exception": { "values": [{ "type": kind, "value": place, "stacktrace": { "frames": [frame] } }] },
    }))
}

/// Sentry가 받는 묶음(envelope): 머리 한 줄, 항목 머리 한 줄, 내용
pub fn envelope(event: &Value, now: i64) -> String {
    let body = event.to_string();
    format!("{}\n{}\n{body}\n", json!({ "event_id": event["event_id"], "sent_at": sys::iso_from_ms(now) }), json!({ "type": "event", "length": body.len() }))
}

/// Sentry 프로젝트의 주소(DSN)
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Dsn {
    pub url: String,
    pub key: String,
}
impl Dsn {
    /// https만 받는다. local은 시험용 로컬 서버(http://127.0.0.1)를 허락한다.
    pub fn parse(text: &str, local: bool) -> Option<Dsn> {
        let u = url::Url::parse(text.trim()).ok()?;
        if u.scheme() != "https" && !(local && u.scheme() == "http" && u.host_str() == Some("127.0.0.1")) {
            return None;
        }
        let hex = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric());
        let (prefix, project) = u.path().rsplit_once('/')?;
        if !hex(u.username()) || project.is_empty() || !project.chars().all(|c| c.is_ascii_digit()) || u.query().is_some() {
            return None;
        }
        let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
        Some(Dsn { url: format!("{}://{}{port}{prefix}/api/{project}/envelope/", u.scheme(), u.host_str()?), key: u.username().into() })
    }
}

#[cfg(test)]
#[path = "reports_tests.rs"]
mod tests;
