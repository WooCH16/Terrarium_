//! 오류 기록의 바깥쪽(ADR 0018): panic 훅, 화면 오류 받기, 사용자가 켰을 때만 Sentry로 보내기.
//! 무엇을 남기고 보내는지는 terrarium_harness::app::reports가 정한다. 하네스 명령(안전장치 훅)에는 걸지 않는다.
//! 보낼 주소(DSN)는 빌드할 때 TERRARIUM_SENTRY_DSN으로 넣는다. 없이 빌드하면 어디에도 연결하지 않는다.
use crate::{update, win, App, Paths, UserEvent, View};
use serde_json::{json, Value};
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use terrarium_harness::app::reports::{envelope, event, screen_place, source_place, Dsn, Kind, Reports};
use terrarium_harness::app::services as svc;
use terrarium_harness::port::exec::Env;
use terrarium_harness::port::sys;

const FIRST: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(5 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// 화면 오류는 1분에 이만큼만 받는다.
const SCREEN_PER_MINUTE: u32 = 10;
/// 뒤에서 돌던 일이 죽어 화면에 돌려주는 말
pub const BROKEN: &str = "앱 안에서 오류가 나 끝내지 못했습니다.";
const PREF: &str = "sendErrors";
/// Sentry에 대는 프로그램 이름. 앱의 버전은 내용의 release에 있다.
const CLIENT: &str = "terrarium/1";

static REPORTS: OnceLock<Reports> = OnceLock::new();

/// 한 건을 남긴다. 자리는 부른 곳이다.
#[track_caller]
pub fn note(kind: Kind, message: &str) {
    let at = std::panic::Location::caller();
    if let Some(r) = REPORTS.get() {
        r.record(kind, &source_place(at.file(), at.line()), message);
    }
}

/// 기록할 곳을 정하고 panic 훅을 건다.
pub fn init(data: &str, version: &str, env: &Env) {
    let _ = REPORTS.set(Reports::new(&format!("{data}/reports"), version, &win::os_version(), env));
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let (Some(r), Some(at)) = (REPORTS.get(), info.location()) {
            let text = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
            r.record(Kind::Panic, &source_place(at.file(), at.line()), &text);
        }
        before(info);
    }));
}

/// work가 panic으로 죽으면 instead를 쓴다. 기록은 panic 훅이 남긴다.
pub fn or_if_broken<T>(work: impl FnOnce() -> T, instead: T) -> T {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(instead)
}

/// 화면이 기다리는 답 하나. 일이 panic으로 죽어 답하지 못하고 버려지면 실패를 돌려준다(전에는 화면이 끝없이 기다렸다).
pub struct Answer {
    proxy: crate::Proxy,
    view: View,
    id: u64,
}
impl Answer {
    pub fn new(app: &App, view: View, id: u64) -> Answer {
        Answer { proxy: app.proxy.clone(), view, id }
    }
    pub fn give(self, app: &App, value: Value) {
        app.reply(self.view, self.id, Ok(value));
    }
}
impl Drop for Answer {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let (view, id) = (self.view, self.id);
            let _ = self.proxy.send_event(UserEvent::Do(Box::new(move |app, _| {
                app.reply(view, id, Err(BROKEN.into()));
                app.tell_broken();
            })));
        }
    }
}

/// 보내기의 상태
pub struct Sender {
    dsn: Option<Dsn>,
    next: Instant,
    every: Duration,
    sending: bool,
    told: bool,
    screen: (Instant, u32),
}
impl Sender {
    pub fn new(paths: &Paths, env: &Env) -> Sender {
        // 시험용 빌드는 빌드할 때 든 주소를 쓰지 않는다: 시험이 진짜 프로젝트로 보내는 일이 없게
        let hooks = cfg!(feature = "testhooks");
        let test = |name: &str| env.get(name).filter(|_| hooks && !paths.packaged).cloned();
        let text = if hooks { test("TERRARIUM_SENTRY_DSN").unwrap_or_default() } else { option_env!("TERRARIUM_SENTRY_DSN").unwrap_or("").to_string() };
        let (first, every) = test("TERRARIUM_REPORT_MS").and_then(|v| v.parse().ok()).map(Duration::from_millis).map_or((FIRST, EVERY), |ms| (ms, ms));
        let now = Instant::now();
        Sender { dsn: Dsn::parse(&text, hooks), next: now + first, every, sending: false, told: false, screen: (now, 0) }
    }
}

/// 실패하면 다음까지 기다릴 시간
fn post(dsn: &Dsn, body: &str) -> Result<(), Duration> {
    let agent = update::agent(&dsn.url).map_err(|_| RETRY)?;
    let sent = agent
        .post(&dsn.url)
        .set("content-type", "application/x-sentry-envelope")
        .set("user-agent", CLIENT)
        .set("x-sentry-auth", &format!("Sentry sentry_version=7, sentry_client={CLIENT}, sentry_key={}", dsn.key))
        .send_string(body);
    match sent {
        Ok(answer) => {
            let _ = answer.into_reader().take(4096).read_to_end(&mut Vec::new());
            Ok(())
        }
        Err(ureq::Error::Status(429, answer)) => Err(answer.header("retry-after").and_then(|v| v.trim().parse().ok()).map_or(RETRY, Duration::from_secs).clamp(Duration::from_secs(60), DAY)),
        // 주소나 내용이 틀렸다는 답은 곧바로 다시 해도 같다
        Err(ureq::Error::Status(400..=499, _)) => Err(DAY),
        Err(_) => Err(RETRY),
    }
}

fn turned_on(prefs: &str) -> bool {
    svc::read_prefs(prefs)[PREF] == json!(true)
}
fn event_id() -> String {
    win::uuid().replace('-', "")
}

/// 밀린 것을 하나씩 보낸다. 한 건마다 스위치를 다시 본다. 실패하면 거기서 멈추고 기다릴 시간을 낸다.
fn send_due(reports: &Reports, dsn: &Dsn, prefs: &str) -> Option<Duration> {
    for record in reports.due(sys::now_ms()) {
        if !turned_on(prefs) {
            break;
        }
        if let Some(event) = event(&record, &event_id()) {
            if let Err(wait) = post(dsn, &envelope(&event, sys::now_ms())) {
                return Some(wait);
            }
        }
        reports.mark_sent(&record, sys::now_ms());
    }
    None
}

impl App {
    /// 뒤에서 돌던 일이 죽었다고 한 번만 알린다.
    fn tell_broken(&mut self) {
        if std::mem::replace(&mut self.reporter.told, true) {
            return;
        }
        let options = json!({ "type": "warning", "buttons": ["확인"], "defaultId": 0, "cancelId": 0, "title": "Terrarium", "message": BROKEN,
            "detail": "방금 한 일이 끝나지 않았을 수 있습니다. 다시 해 보고, 되풀이되면 앱을 다시 켜세요.\n설정 → 오류 기록에 남아 있습니다." });
        self.ask(options, |_, _, _| {});
    }

    /// 화면의 스크립트 오류. 화면이 보낸 값은 믿지 않는다.
    pub fn screen_error(&mut self, arg: &Value) {
        let (from, n) = self.reporter.screen;
        let fresh = from.elapsed() >= Duration::from_secs(60);
        if !fresh && n >= SCREEN_PER_MINUTE {
            return;
        }
        self.reporter.screen = if fresh { (Instant::now(), 1) } else { (from, n + 1) };
        let text = |k: &str| arg.get(k).and_then(Value::as_str).unwrap_or("");
        let number = |k: &str| arg.get(k).and_then(Value::as_u64).unwrap_or(0);
        // 뒤의 일이 죽어 돌려준 실패는 panic으로 이미 남았다
        if text("message") == BROKEN {
            return;
        }
        if let Some(r) = REPORTS.get() {
            r.record(Kind::Screen, &screen_place(text("file"), number("line"), number("col")), text("message"));
        }
    }

    pub fn reports_state(&self) -> Value {
        let items = REPORTS.get().map(Reports::list).unwrap_or_default();
        // 기록이 없으면 보기로 만든 한 건
        let sample = json!({ "kind": "panic", "place": "rust/shell/src/main.rs:1", "version": self.version, "os": win::os_version(), "count": 1, "last": sys::now_ms() });
        json!({
            "supported": true,
            "canSend": self.reporter.dsn.is_some(),
            "send": self.reporter.dsn.is_some() && turned_on(&self.prefs_file()),
            "sample": event(items.first().unwrap_or(&sample), "(보낼 때마다 새로 만드는 번호)"),
            "example": items.is_empty(),
            "items": items,
        })
    }
    pub fn reports_set(&mut self, on: bool) -> Value {
        if on && self.reporter.dsn.is_none() {
            return json!({ "ok": false, "error": "이 빌드에는 보낼 곳이 없습니다." });
        }
        if on && !turned_on(&self.prefs_file()) {
            if let Some(r) = REPORTS.get() {
                r.skip_unsent();
            }
        }
        match svc::write_prefs(&self.prefs_file(), &json!({ PREF: on })) {
            Ok(()) => json!({ "ok": true }),
            Err(e) => json!({ "ok": false, "error": format!("설정을 적지 못했습니다: {e}") }),
        }
    }
    pub fn reports_clear(&self) {
        if let Some(r) = REPORTS.get() {
            r.clear();
        }
    }
    pub fn reports_dir(&self) -> Option<String> {
        let dir = REPORTS.get()?.dir();
        std::fs::create_dir_all(dir).ok()?;
        Some(dir.replace('/', "\\"))
    }

    pub fn poll_reports(&mut self, now: Instant) {
        if self.reporter.sending || now < self.reporter.next {
            return;
        }
        self.reporter.next = now + self.reporter.every;
        let (Some(reports), Some(dsn)) = (REPORTS.get(), self.reporter.dsn.clone()) else { return };
        let prefs = self.prefs_file();
        if !turned_on(&prefs) {
            return;
        }
        self.reporter.sending = true;
        self.background(move || or_if_broken(|| send_due(reports, &dsn, &prefs), Some(DAY)), |app, _, wait| {
            app.reporter.sending = false;
            app.reporter.next = Instant::now() + wait.unwrap_or(app.reporter.every);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::path::PathBuf;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("terrarium-report-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }
        fn path(&self, rest: &str) -> String {
            crate::fwd(&self.0.join(rest).to_string_lossy())
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// 정해 둔 답을 차례로 내는 가짜 Sentry. 받은 요청을 돌려준다.
    fn server(answers: &'static [&'static str]) -> (Dsn, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let dsn = Dsn { url: format!("http://127.0.0.1:{}/api/7/envelope/", listener.local_addr().unwrap().port()), key: "abc".into() };
        let got = std::thread::spawn(move || {
            answers
                .iter()
                .map(|answer| {
                    let (mut socket, _) = listener.accept().unwrap();
                    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let (mut text, mut buffer) = (Vec::new(), [0u8; 4096]);
                    loop {
                        let n = socket.read(&mut buffer).unwrap();
                        text.extend_from_slice(&buffer[..n]);
                        let all = String::from_utf8_lossy(&text).into_owned();
                        let want = all.to_lowercase().split("content-length: ").nth(1).and_then(|r| r.split("\r\n").next()?.parse::<usize>().ok());
                        if let (Some((_, body)), Some(want)) = (all.split_once("\r\n\r\n"), want) {
                            if body.len() >= want {
                                break;
                            }
                        }
                        assert!(n > 0, "요청이 끊겼다");
                    }
                    socket.write_all(format!("HTTP/1.1 {answer}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").as_bytes()).unwrap();
                    String::from_utf8(text).unwrap()
                })
                .collect()
        });
        (dsn, got)
    }
    fn setup(name: &str, on: bool) -> (Folder, Reports, String) {
        let t = Folder::new(name);
        let env: Env = [("USERNAME".to_string(), "mira".to_string())].into_iter().collect();
        let r = Reports::new(&t.path("reports"), "0.4.0", "10.0.26300", &env);
        let prefs = t.path("prefs.json");
        svc::write_prefs(&prefs, &json!({ PREF: on })).unwrap();
        (t, r, prefs)
    }

    #[test]
    fn sends_each_record_with_only_the_allowed_content() {
        let (_t, r, prefs) = setup("send", true);
        r.record(Kind::Panic, "rust/shell/src/main.rs:3", "mira의 비밀 메시지");
        r.record(Kind::Screen, "tower/app.js:1:2", "화면 메시지");
        let (dsn, got) = server(&["200 OK", "200 OK"]);
        assert_eq!(send_due(&r, &dsn, &prefs), None);
        let got = got.join().unwrap();
        for request in &got {
            let (head, body) = request.split_once("\r\n\r\n").unwrap();
            assert!(head.starts_with("POST /api/7/envelope/ HTTP/1.1"), "{head}");
            assert!(head.to_lowercase().contains("sentry_version=7") && head.contains("sentry_key=abc"), "{head}");
            assert!(!request.contains("메시지") && !request.contains("mira"), "{request}");
            let sent: Value = serde_json::from_str(body.lines().nth(2).unwrap()).unwrap();
            assert_eq!(sent["event_id"].as_str().unwrap().len(), 32);
            assert!(sent.get("user").is_none() && sent.get("server_name").is_none());
        }
        assert!(r.due(sys::now_ms()).is_empty(), "보낸 것은 다시 보내지 않는다");
    }

    #[test]
    fn failures_keep_the_record_and_wait() {
        let (_t, r, prefs) = setup("fail", true);
        r.record(Kind::Panic, "a.rs:1", "");
        for (answer, wait) in [
            (&["429 Too Many Requests\r\nRetry-After: 120"], Duration::from_secs(120)),
            (&["429 Too Many Requests\r\nRetry-After: 1"], Duration::from_secs(60)),
            (&["403 Forbidden"], DAY),
            (&["500 Oops"], RETRY),
        ] {
            let (dsn, got) = server(answer);
            assert_eq!(send_due(&r, &dsn, &prefs), Some(wait), "{answer:?}");
            got.join().unwrap();
        }
        let gone = Dsn { url: "http://127.0.0.1:1/api/7/envelope/".into(), key: "abc".into() };
        assert_eq!(send_due(&r, &gone, &prefs), Some(RETRY), "닿지 못함");
        assert_eq!(r.due(sys::now_ms()).len(), 1, "보내지 못한 기록은 남는다");
    }

    #[test]
    fn nothing_leaves_when_turned_off() {
        let (_t, r, prefs) = setup("off", false);
        r.record(Kind::Panic, "a.rs:1", "");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let dsn = Dsn { url: format!("http://127.0.0.1:{}/api/7/envelope/", listener.local_addr().unwrap().port()), key: "abc".into() };
        assert_eq!(send_due(&r, &dsn, &prefs), None);
        assert!(listener.accept().is_err(), "연결하지 않는다");
        assert_eq!(r.due(sys::now_ms()).len(), 1);
    }

    #[test]
    fn a_broken_job_gives_the_stand_in() {
        assert_eq!(or_if_broken(|| 1, 2), 1);
        assert_eq!(or_if_broken(|| panic!("시험용 panic"), 2), 2);
    }

    /// 진짜 Sentry 프로젝트로 시험 오류 한 건을 보낸다. 가입한 뒤 주소가 맞는지 볼 때만 따로 돌린다(docs/plans/plan-sentry.md):
    /// cargo test --release live_sentry -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_sentry() {
        let text = std::env::var("TERRARIUM_SENTRY_DSN").expect("TERRARIUM_SENTRY_DSN에 DSN을 넣으세요");
        let dsn = Dsn::parse(&text, false).expect("DSN 모양이 아닙니다");
        let record = json!({ "kind": "window", "place": "rust/shell/src/report.rs:1", "version": "0.0.0-test", "os": win::os_version(), "count": 1, "last": sys::now_ms() });
        let event = event(&record, &event_id()).unwrap();
        post(&dsn, &envelope(&event, sys::now_ms())).expect("Sentry가 받지 않았습니다");
        println!("보냈습니다. Sentry 화면에서 terrarium@0.0.0-test를 찾으세요: {}", event["event_id"]);
    }
}
