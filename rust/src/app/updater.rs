//! 앱 업데이트 알림(app/lib/updater.mjs)과, 그 아래에서 electron-updater가 하던 판정. 네트워크·프로세스는 rust/shell/src/update.rs.
//! 새 버전이 있으면 알리기만 한다. [업데이트]를 눌러야 받고, 다 받으면 깔고 다시 켠다.
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::time::Duration;

pub const UPDATE_EVERY: Duration = Duration::from_secs(60 * 60);
pub const UPDATE_FIRST: Duration = Duration::from_secs(10);

/// 상태 전이의 결과로 바깥이 할 일
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    None,
    Download,
    Install,
}

/// 화면에 보낼 상태: { state: idle|available|downloading|ready|error, version?, percent?, message? }
pub struct Notifier {
    pub status: Value,
    want_install: bool,
}

impl Default for Notifier {
    fn default() -> Self {
        Notifier { status: json!({ "state": "idle" }), want_install: false }
    }
}

impl Notifier {
    fn state(&self) -> &str {
        self.status["state"].as_str().unwrap_or("")
    }
    fn set(&mut self, status: Value) -> Option<Value> {
        self.status = status;
        Some(self.status.clone())
    }
    /// 받는 중이거나 받아 둔 뒤에는 다시 확인하지 않는다.
    pub fn should_check(&self) -> bool {
        !matches!(self.state(), "ready" | "downloading")
    }
    pub fn available(&mut self, version: &str) -> Option<Value> {
        if !self.should_check() {
            return None; // 이미 [업데이트]를 눌러 받는 중이면 상태를 덮지 않는다
        }
        self.set(json!({ "state": "available", "version": version }))
    }
    pub fn progress(&mut self, percent: f64) -> Option<Value> {
        let percent = percent.floor() as i64;
        if self.state() != "downloading" || self.status["percent"].as_i64() == Some(percent) {
            return None;
        }
        let mut next = self.status.clone();
        next["percent"] = json!(percent);
        self.set(next)
    }
    pub fn downloaded(&mut self, version: &str) -> (Option<Value>, Step) {
        let sent = self.set(json!({ "state": "ready", "version": version }));
        (sent, if self.want_install { Step::Install } else { Step::None })
    }
    /// 확인만 실패하면 조용히 둔다(다음 확인 때 다시). 받는 중 실패만 알린다.
    pub fn error(&mut self, message: &str) -> Option<Value> {
        if self.state() != "downloading" {
            return None;
        }
        Some(self.fail(message))
    }
    /// 받기나 설치 실행이 실패했다.
    pub fn fail(&mut self, message: &str) -> Value {
        self.want_install = false;
        let version = self.status["version"].clone();
        self.status = json!({ "state": "error", "version": version, "message": message.chars().take(200).collect::<String>() });
        self.status.clone()
    }
    /// [업데이트]: 찾아 둔 것이 없으면 아무것도 하지 않는다(false).
    pub fn apply(&mut self) -> (bool, Option<Value>, Step) {
        match self.state() {
            "ready" => (true, None, Step::Install),
            "available" => {
                self.want_install = true;
                let version = self.status["version"].clone();
                let sent = self.set(json!({ "state": "downloading", "version": version, "percent": 0 }));
                (true, sent, Step::Download)
            }
            _ => (false, None, Step::None),
        }
    }
}

/// latest.yml(electron-builder가 만든다)에서 쓰는 것
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Latest {
    pub version: String,
    /// 설치 파일 이름. 폴더가 섞인 이름은 받지 않는다.
    pub file: String,
    /// base64 SHA-512
    pub sha512: String,
    pub size: u64,
}

pub fn latest(text: &str) -> Option<Latest> {
    let value = |line: &str, key: &str| line.strip_prefix(key).and_then(|r| r.strip_prefix(':')).map(|r| r.trim().trim_matches(['\'', '"']).to_string());
    let top = |key: &str| text.lines().find_map(|l| value(l.trim_end(), key));
    let found = Latest {
        version: top("version")?,
        file: top("path")?,
        sha512: top("sha512")?,
        size: text.lines().find_map(|l| value(l.trim(), "size"))?.parse().ok()?,
    };
    (semver(&found.version).is_some() && safe_file(&found.file) && !found.sha512.is_empty()).then_some(found)
}

pub fn safe_file(name: &str) -> bool {
    name.ends_with(".exe")
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        && !name.contains("..")
}

type Semver = (u64, u64, u64, Vec<String>);

/// X.Y.Z 또는 X.Y.Z-pre(.n). 앞의 v는 뗀다.
fn semver(text: &str) -> Option<Semver> {
    let text = text.strip_prefix('v').unwrap_or(text);
    let text = text.split('+').next()?;
    let (core, pre) = match text.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (text, None),
    };
    let mut n = core.split('.').map(|x| (!x.is_empty() && x.bytes().all(|b| b.is_ascii_digit())).then(|| x.parse::<u64>().ok()).flatten());
    let (a, b, c) = (n.next()??, n.next()??, n.next()??);
    let pre: Vec<String> = pre.map(|p| p.split('.').map(str::to_string).collect()).unwrap_or_default();
    let ok = |s: &String| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    (n.next().is_none() && pre.iter().all(ok)).then_some((a, b, c, pre))
}

fn compare(a: &Semver, b: &Semver) -> Ordering {
    (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)).then_with(|| match (a.3.is_empty(), b.3.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for (x, y) in a.3.iter().zip(&b.3) {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
            a.3.len().cmp(&b.3.len())
        }
    })
}

/// candidate가 current보다 새것인가. 읽지 못하면 아니다(내려가지 않는다).
pub fn newer(candidate: &str, current: &str) -> bool {
    matches!((semver(candidate), semver(current)), (Some(a), Some(b)) if compare(&a, &b) == Ordering::Greater)
}

/// 미리보기 판인가. 그러면 /releases/latest가 아니라 릴리스 목록에서 고른다.
pub fn is_prerelease(version: &str) -> bool {
    semver(version).is_some_and(|v| !v.3.is_empty())
}

/// releases.atom에서 미리보기 판이 따라갈 태그(electron-updater GitHubProvider의 규칙). 목록은 새것부터다.
pub fn prerelease_tag(atom: &str, current: &str) -> Option<String> {
    let channel = semver(current)?.3.first()?.clone();
    let known = |c: &str| c == "alpha" || c == "beta";
    atom.split("/releases/tag/").skip(1).filter_map(|rest| rest.split(['"', '<']).next()).find(|tag| {
        let Some(v) = semver(tag) else { return false };
        let theirs = v.3.first().map(String::as_str);
        let same = theirs == Some(channel.as_str());
        let related = known(&channel) && theirs.is_none_or(known) && !(channel == "beta" && theirs == Some("alpha"));
        same || related
    }).map(str::to_string)
}

/// 내려받기 주소에 넣어도 되는 태그인가
pub fn safe_tag(tag: &str) -> bool {
    tag.starts_with('v') && semver(tag).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    // app/test/updater.test.mjs의 세 시험
    #[test]
    fn checks_hourly() {
        assert_eq!(UPDATE_EVERY, Duration::from_secs(60 * 60));
    }

    #[test]
    fn finds_only_until_the_button_is_pressed() {
        let mut n = Notifier::default();
        assert_eq!(n.apply(), (false, None, Step::None), "찾기 전에는 받지 않는다");
        assert!(n.should_check());
        assert_eq!(n.available("0.4.0"), Some(json!({ "state": "available", "version": "0.4.0" })));
        assert!(n.should_check(), "알려만 둔 동안에도 더 새 버전이 있는지 다시 확인한다");
        let (ok, sent, step) = n.apply();
        assert_eq!((ok, step), (true, Step::Download));
        assert_eq!(sent, Some(json!({ "state": "downloading", "version": "0.4.0", "percent": 0 })));
        assert_eq!(n.progress(41.7).unwrap()["percent"], 41);
        assert_eq!(n.progress(41.9), None, "같은 %면 다시 안 보냄");
        assert!(!n.should_check());
        assert_eq!(n.available("0.5.0"), None, "받는 중에는 덮지 않는다");
        assert_eq!(n.downloaded("0.4.0"), (Some(json!({ "state": "ready", "version": "0.4.0" })), Step::Install));
        assert!(!n.should_check(), "받은 뒤에는 다시 확인하지 않는다");
    }

    #[test]
    fn check_failures_are_quiet_download_failures_are_shown() {
        let mut n = Notifier::default();
        assert_eq!(n.error("오프라인"), None);
        n.available("1.0.0");
        n.apply();
        let sent = n.error("끊김").unwrap();
        assert_eq!((sent["state"].as_str(), sent["version"].as_str()), (Some("error"), Some("1.0.0")));
        assert_eq!(n.apply().0, false, "받기가 실패하면 깔지 않는다");
        assert_eq!(n.available("1.0.0").unwrap()["state"], "available", "다음 확인에서 다시 찾으면 다시 누를 수 있다");
        assert_eq!(n.downloaded("1.0.0").1, Step::None, "실패한 뒤에는 누르기 전에 깔지 않는다");
    }

    const YML: &str = "version: 0.3.16\nfiles:\n  - url: Terrarium-Setup-0.3.16.exe\n    sha512: abc+/==\n    size: 123\npath: Terrarium-Setup-0.3.16.exe\nsha512: abc+/==\nreleaseDate: '2026-12-17T16:05:28.524Z'\n";

    #[test]
    fn reads_latest_yml() {
        let want = Latest { version: "0.3.16".into(), file: "Terrarium-Setup-0.3.16.exe".into(), sha512: "abc+/==".into(), size: 123 };
        assert_eq!(latest(YML), Some(want.clone()));
        assert_eq!(latest(&YML.replace('\n', "\r\n")), Some(want));
        assert_eq!(latest("<html>Not Found</html>"), None);
        for bad in ["path: ..\\evil.exe", "path: a/b.exe", "path: https://x/y.exe", "path: run.bat", "path: .exe", "path: a..exe"] {
            assert_eq!(latest(&YML.replace("path: Terrarium-Setup-0.3.16.exe", bad)), None, "{bad}");
        }
    }

    #[test]
    fn only_newer_versions_count() {
        for (a, b) in [("0.3.16", "0.3.15"), ("0.4.0", "0.3.99"), ("1.0.0", "1.0.0-beta.2"), ("1.0.0-beta.2", "1.0.0-beta.1"), ("1.0.0-beta.10", "1.0.0-beta.9"), ("1.0.0-beta.1", "0.9.9")] {
            assert!(newer(a, b), "{a} > {b}");
            assert!(!newer(b, a), "{b} > {a}");
        }
        assert!(!newer("0.3.15", "0.3.15"));
        assert!(!newer("garbage", "0.3.15"));
        assert!(!newer("9.9.9", ""));
    }

    #[test]
    fn prerelease_follows_its_channel() {
        let atom = |tags: &[&str]| tags.iter().map(|t| format!("<entry><link rel=\"alternate\" href=\"https://github.com/o/r/releases/tag/{t}\"/></entry>")).collect::<String>();
        assert!(is_prerelease("0.4.0-beta.1") && !is_prerelease("0.4.0"));
        assert_eq!(prerelease_tag(&atom(&["v0.4.0-beta.2", "v0.3.15"]), "0.4.0-beta.1").as_deref(), Some("v0.4.0-beta.2"));
        assert_eq!(prerelease_tag(&atom(&["v0.4.0", "v0.4.0-beta.2"]), "0.4.0-beta.1").as_deref(), Some("v0.4.0"), "정식 판이 나오면 옮겨 간다");
        assert_eq!(prerelease_tag(&atom(&["v0.5.0-alpha.1", "v0.4.0-beta.2"]), "0.4.0-beta.1").as_deref(), Some("v0.4.0-beta.2"), "beta는 alpha로 내려가지 않는다");
        assert_eq!(prerelease_tag(&atom(&["v0.4.0", "v0.4.0-rc.2"]), "0.4.0-rc.1").as_deref(), Some("v0.4.0-rc.2"));
        assert_eq!(prerelease_tag(&atom(&["nightly"]), "0.4.0-beta.1"), None);
        assert!(safe_tag("v0.3.16") && !safe_tag("0.3.16") && !safe_tag("v0.3.16/../x"));
    }
}
