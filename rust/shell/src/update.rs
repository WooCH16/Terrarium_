//! 업데이트의 바깥쪽(electron-updater가 하던 일): GitHub 릴리스 확인, 설치 파일 받기·검증·실행. 판정은 terrarium_harness::app::updater.
//! 설치판에서만 켠다(실행 파일 옆에 제거 프로그램이 있을 때). 그냥 모은 배포 폴더와 개발 빌드는 확인하지 않는다.
//! 받은 파일은 latest.yml의 크기와 SHA-512가 맞을 때만 실행한다. 설치 파일에 코드 서명이 없어 믿는 근거는 electron-updater와 같이
//! GitHub 릴리스와 TLS다.
use crate::report::{note, or_if_broken, BROKEN};
use crate::{App, UserEvent};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use terrarium_harness::app::reports::Kind;
use terrarium_harness::app::updater::{self, Latest, Notifier, Step, UPDATE_EVERY, UPDATE_FIRST};

/// 설치 파일의 상한. latest.yml의 size가 이보다 크면 받지 않는다.
const MAX_SIZE: u64 = 500 * 1024 * 1024;
const MAX_TEXT: u64 = 4 * 1024 * 1024;
/// 인터넷이 끊긴 것은 앱의 오류가 아니라 기록하지 않는다. 이 말로 시작하는 실패가 그것이다.
const OFFLINE: &str = "연결하지 못함: ";

pub struct Updates {
    pub notifier: Notifier,
    /// https://github.com/<소유자>/<저장소>
    base: String,
    current: String,
    dir: PathBuf,
    found: Option<(String, Latest)>,
    file: Option<PathBuf>,
    next: Instant,
    checking: bool,
}

impl Updates {
    /// package: resources/app/package.json. 배포처는 Electron 판과 같이 build.publish[0]에서 읽는다.
    pub fn new(exe: &Path, package: &Value, local_app_data: &str, url_override: Option<&str>) -> Option<Updates> {
        let name = exe.file_stem()?.to_str()?;
        if !exe.with_file_name(format!("Uninstall {name}.exe")).exists() {
            return None;
        }
        let publish = &package["build"]["publish"][0];
        let base = match url_override {
            Some(u) => u.to_string(),
            None => format!("https://github.com/{}/{}", publish["owner"].as_str()?, publish["repo"].as_str()?),
        };
        let cache = format!("{}-updater", package["name"].as_str()?);
        Some(Updates {
            notifier: Notifier::default(),
            base,
            current: package["version"].as_str()?.to_string(),
            dir: Path::new(local_app_data).join(cache).join("pending"),
            found: None,
            file: None,
            next: Instant::now() + UPDATE_FIRST,
            checking: false,
        })
    }
}

/// 바깥으로 나가는 요청의 공통 설정(업데이트, 오류 보내기)
pub fn agent(url: &str) -> Result<ureq::Agent, String> {
    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        // 시험용 로컬 서버(시험과 testhooks 빌드)만 http다
        .https_only(!(cfg!(any(test, feature = "testhooks")) && url.starts_with("http://127.0.0.1:")))
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(60))
        .build())
}

fn get(url: &str, accept: &str) -> Result<ureq::Response, String> {
    agent(url)?.get(url).set("accept", accept).set("user-agent", "terrarium-updater").call().map_err(|e| match e {
        ureq::Error::Transport(e) => format!("{OFFLINE}{e}"),
        e => e.to_string(),
    })
}
/// 업데이트가 안 된 까닭을 남긴다.
#[track_caller]
fn note_failure(kind: Kind, e: &str) {
    if !e.starts_with(OFFLINE) && e != BROKEN {
        note(kind, e);
    }
}

fn text(url: &str, accept: &str) -> Result<String, String> {
    let mut out = String::new();
    get(url, accept)?.into_reader().take(MAX_TEXT).read_to_string(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// 새 버전이 있으면 (태그, latest.yml 내용).
pub fn check(base: &str, current: &str) -> Result<Option<(String, Latest)>, String> {
    let tag = if updater::is_prerelease(current) {
        updater::prerelease_tag(&text(&format!("{base}/releases.atom"), "application/atom+xml")?, current)
    } else {
        serde_json::from_str::<Value>(&text(&format!("{base}/releases/latest"), "application/json")?).ok().and_then(|v| v["tag_name"].as_str().map(str::to_string))
    };
    let Some(tag) = tag.filter(|t| updater::safe_tag(t)) else { return Err("릴리스 태그를 읽지 못했습니다".into()) };
    if !updater::newer(&tag, current) {
        return Ok(None);
    }
    let yml = text(&format!("{base}/releases/download/{tag}/latest.yml"), "*/*")?;
    let latest = updater::latest(&yml).ok_or("latest.yml을 읽지 못했습니다")?;
    Ok(updater::newer(&latest.version, current).then_some((tag, latest)))
}

fn digest(file: &Path) -> Option<(u64, String)> {
    let mut input = std::fs::File::open(file).ok()?;
    let (mut hash, mut buffer, mut total) = (Sha512::new(), vec![0; 1 << 16], 0u64);
    loop {
        match input.read(&mut buffer).ok()? {
            0 => return Some((total, STANDARD.encode(hash.finalize()))),
            n => {
                hash.update(&buffer[..n]);
                total += n as u64;
            }
        }
    }
}

/// 설치 파일을 dir에 받는다. 크기와 SHA-512가 맞지 않으면 남기지 않는다.
pub fn download(base: &str, tag: &str, latest: &Latest, dir: &Path, progress: &mut dyn FnMut(f64)) -> Result<PathBuf, String> {
    if latest.size == 0 || latest.size > MAX_SIZE || !updater::safe_file(&latest.file) {
        return Err("latest.yml의 설치 파일 정보가 이상합니다".into());
    }
    let target = dir.join(&latest.file);
    let want = (latest.size, latest.sha512.clone());
    if digest(&target).as_ref() == Some(&want) {
        return Ok(target);
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = dir.join(format!("{}.part", latest.file));
    let mut input = get(&format!("{base}/releases/download/{tag}/{}", latest.file), "*/*")?.into_reader().take(latest.size + 1);
    let mut output = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let (mut buffer, mut total) = (vec![0; 1 << 16], 0u64);
    loop {
        let n = input.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        output.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        total += n as u64;
        progress(total.min(latest.size) as f64 * 100.0 / latest.size as f64);
    }
    drop(output);
    if digest(&part) != Some(want) {
        let _ = std::fs::remove_file(&part);
        return Err("받은 파일이 latest.yml의 크기·SHA-512와 다릅니다".into());
    }
    std::fs::rename(&part, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

/// electron-updater와 같은 인자: 조용히 깔고 다시 켠다.
fn run_installer(file: &Path) -> Result<(), String> {
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    Command::new(file)
        .args(["--updated", "/S", "--force-run"])
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

type Reply = Box<dyn FnOnce(&mut App, Value) + Send>;

impl App {
    fn send_update(&self, status: Option<Value>) {
        if let Some(status) = status {
            self.to_tower("update:status", &status);
        }
    }

    pub fn update_status(&self) -> Value {
        self.updates.as_ref().map_or_else(|| json!({ "state": "idle" }), |u| u.notifier.status.clone())
    }

    /// 다음에 확인할 때
    pub fn update_due(&self) -> Option<Instant> {
        self.updates.as_ref().map(|u| u.next)
    }

    pub fn poll_update(&mut self, now: Instant) {
        let Some(u) = self.updates.as_mut().filter(|u| now >= u.next) else { return };
        u.next = now + UPDATE_EVERY;
        if u.checking || !u.notifier.should_check() {
            return;
        }
        u.checking = true;
        let (base, current) = (u.base.clone(), u.current.clone());
        self.background(move || or_if_broken(|| check(&base, &current), Err(BROKEN.into())), |app, _, result| {
            let Some(u) = app.updates.as_mut() else { return };
            u.checking = false;
            match result {
                Ok(Some((tag, latest))) => {
                    let sent = u.notifier.available(&latest.version);
                    if sent.is_some() {
                        u.found = Some((tag, latest));
                    }
                    app.send_update(sent);
                }
                Ok(None) => {}
                Err(e) => note_failure(Kind::UpdateCheck, &e),
            }
        });
    }

    /// [업데이트]. 도는 세션이 있으면 먼저 묻는다.
    pub fn update_install(&mut self, reply: Reply) {
        let ready = self.updates.as_ref().is_some_and(|u| matches!(u.notifier.status["state"].as_str(), Some("available" | "ready")));
        if !ready {
            return reply(self, json!(false));
        }
        let busy = self.flow.busy_count();
        if busy == 0 {
            let started = self.update_apply();
            return reply(self, json!(started));
        }
        let options = json!({ "type": "warning", "buttons": ["확인", "돌아가기"], "defaultId": 1, "cancelId": 1, "noLink": true, "title": "Terrarium", "message": "진행중인 세션이 있습니다.",
            "detail": format!("돌고 있는 세션 {busy}개(코디네이터·어드바이저·오퍼레이터·워커).\n\n확인을 누르면 새 버전을 받은 뒤 앱을 닫고 업데이트를 깔고 다시 켭니다. 코디네이터의 지금 차례는 끊깁니다. 이미 하달된 오퍼레이터·워커는 따로 돌며 끝까지 갑니다.\n돌아가기를 누르면 아무것도 받지 않고 그대로 둡니다.") });
        self.ask(options, move |app, _, answer| {
            let started = answer == 0 && app.update_apply();
            reply(app, json!(started));
        });
    }

    fn update_apply(&mut self) -> bool {
        let Some(u) = self.updates.as_mut() else { return false };
        let (ok, sent, step) = u.notifier.apply();
        self.send_update(sent);
        match step {
            Step::Download => self.update_download(),
            Step::Install => self.update_run(),
            Step::None => {}
        }
        ok
    }

    fn update_download(&mut self) {
        let Some(u) = self.updates.as_ref() else { return };
        let Some((tag, latest)) = u.found.clone() else { return };
        let (base, dir, proxy) = (u.base.clone(), u.dir.clone(), self.proxy.clone());
        let version = latest.version.clone();
        let work = move || {
            let mut last = -1.0;
            download(&base, &tag, &latest, &dir, &mut |percent| {
                if percent.floor() != last {
                    last = percent.floor();
                    let percent = last;
                    let _ = proxy.send_event(UserEvent::Do(Box::new(move |app, _| {
                        let sent = app.updates.as_mut().and_then(|u| u.notifier.progress(percent));
                        app.send_update(sent);
                    })));
                }
            })
        };
        self.background(move || or_if_broken(work, Err(BROKEN.into())), move |app, _, result| {
            let Some(u) = app.updates.as_mut() else { return };
            match result {
                Ok(file) => {
                    u.file = Some(file);
                    let (sent, step) = u.notifier.downloaded(&version);
                    app.send_update(sent);
                    if step == Step::Install {
                        app.update_run();
                    }
                }
                Err(e) => {
                    note_failure(Kind::UpdateDownload, &e);
                    let sent = u.notifier.error(&e);
                    app.send_update(sent);
                }
            }
        });
    }

    /// 설치 파일을 띄우고 앱을 닫는다(닫기 확인은 이미 받았다).
    fn update_run(&mut self) {
        let Some(file) = self.updates.as_ref().and_then(|u| u.file.clone()) else { return };
        match run_installer(&file) {
            Ok(()) => self.closing = true,
            Err(e) => {
                let sent = self.updates.as_mut().map(|u| u.notifier.fail(&e));
                self.send_update(sent);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 진짜 배포처에서 확인·받기·검증까지(실행하지 않는다). 네트워크를 쓰므로 따로 돌린다:
    /// cargo test --release live_release -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_release() {
        let package: Value = serde_json::from_str(include_str!("../../../app/package.json")).unwrap();
        let publish = &package["build"]["publish"][0];
        let base = format!("https://github.com/{}/{}", publish["owner"].as_str().unwrap(), publish["repo"].as_str().unwrap());
        let (tag, latest) = check(&base, "0.0.1").unwrap().expect("새 버전");
        println!("{tag} {} {}", latest.file, latest.size);
        assert!(check(&base, &latest.version).unwrap().is_none(), "같은 버전은 업데이트가 아니다");
        let dir = std::env::temp_dir().join(format!("terrarium-live-{}", std::process::id()));
        let mut seen = 0.0;
        let file = download(&base, &tag, &latest, &dir, &mut |p| seen = p).unwrap();
        assert_eq!((std::fs::metadata(&file).unwrap().len(), seen), (latest.size, 100.0));
        let wrong = Latest { sha512: "AAAA".into(), ..latest };
        let other = dir.join("wrong");
        assert!(download(&base, &tag, &wrong, &other, &mut |_| {}).is_err());
        assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0, "맞지 않는 파일은 남기지 않는다");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
