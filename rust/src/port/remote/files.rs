//! 두 컴퓨터 사이를 오가는 파일과 git 객체. 받은 이름은 정해진 폴더 안의 것만 쓴다.
use crate::port::exec::{exec_file, Opts};
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

/// 하달 기록 파일 하나의 상한. 넘는 것은 옮기지 않는다.
const MAX_FILE: u64 = 16 * 1024 * 1024;
static HANDOFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h[1-9][0-9]{0,8}$").expect("regex"));
static SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{40}$").expect("regex"));

pub fn is_handoff(h: &str) -> bool {
    HANDOFF.is_match(h)
}
pub fn is_sha(s: &str) -> bool {
    SHA.is_match(s)
}
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// 폴더 안을 가리키는 상대 경로인가(위로 나가기, 드라이브, 스트림 이름 거부).
pub fn is_safe_rel(rel: &str) -> bool {
    !rel.is_empty() && rel.len() < 400 && !rel.contains(['\\', ':', '\0']) && rel.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && !p.ends_with(['.', ' ']))
}

pub fn write_file(file: &str, body: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("파일을 쓰지 못했습니다({file}): {e}");
    if let Some(dir) = Path::new(file).parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let tmp = format!("{file}.tmp-{}", std::process::id());
    std::fs::write(&tmp, body).map_err(fail)?;
    // 화면이 읽는 순간에는 바꾸기가 막힐 수 있다
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, file) {
            Ok(()) => return Ok(()),
            Err(_) if tries < 25 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(fail(e));
            }
        }
    }
}

/// 폴더 아래의 (상대 경로, 크기, 고친 시각 ns). 링크는 따라가지 않는다.
pub fn list(dir: &str) -> Vec<(String, u64, u128)> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, u64, u128)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let rel = format!("{prefix}{}", e.file_name().to_string_lossy());
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                walk(&e.path(), &format!("{rel}/"), out);
            } else if kind.is_file() {
                let Ok(m) = e.metadata() else { continue };
                let at = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
                out.push((rel, m.len(), at));
            }
        }
    }
    let mut out = Vec::new();
    walk(Path::new(dir), "", &mut out);
    out.sort();
    out
}
/// 옮길 기록인가: 잠금·임시 파일, 가짜 홈, 이 PC만의 기록은 뺀다.
pub fn is_record(rel: &str, size: u64) -> bool {
    size <= MAX_FILE && is_safe_rel(rel) && !rel.starts_with("agy-home-") && !rel.ends_with(".lock") && !rel.contains(".tmp") && rel != "remote.json"
}

pub fn git(repo: &str, args: &[&str]) -> Result<String, String> {
    let mut full: Vec<String> = ["-C", repo, "-c", "core.fsmonitor=false", "-c", "core.longpaths=true"].map(String::from).to_vec();
    full.extend(args.iter().map(|a| a.to_string()));
    exec_file("git", &full, Opts { max_buffer: 16 * 1024 * 1024, ..Default::default() }).map(|o| o.trim().to_string()).map_err(|e| format!("git {} 실패: {}", args.first().unwrap_or(&""), e.stderr.lines().next().unwrap_or("").trim()))
}
pub fn has_commit(repo: &str, sha: &str) -> bool {
    is_sha(sha) && git(repo, &["cat-file", "-e", &format!("{sha}^{{commit}}")]).is_ok()
}
/// 하달 하나의 브랜치: 이름(refs/heads/ 뗌) → 커밋
pub fn handoff_refs(repo: &str, handoff: &str) -> Result<Map<String, Value>, String> {
    let out = git(repo, &["for-each-ref", "--format=%(refname:lstrip=2) %(objectname)", &format!("refs/heads/{handoff}/"), &format!("refs/heads/integration/{handoff}")])?;
    Ok(out.lines().filter_map(|l| l.split_once(' ')).map(|(n, s)| (n.to_string(), json!(s))).collect())
}
/// 그 하달의 브랜치 이름인가(main이나 다른 하달의 이름을 받지 않는다).
pub fn is_handoff_ref(name: &str, handoff: &str) -> bool {
    name == format!("integration/{handoff}") || name.strip_prefix(&format!("{handoff}/issue-")).is_some_and(|n| !n.is_empty() && n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit()))
}

/// refs(이름 → 커밋)에서 상대가 가진 have를 뺀 꾸러미. 보낼 새 커밋이 없으면 빈 바이트.
pub fn bundle(repo: &str, refs: &Map<String, Value>, have: &[String]) -> Result<Vec<u8>, String> {
    let names: Vec<String> = refs.keys().map(|n| format!("refs/heads/{n}")).collect();
    let mut range: Vec<&str> = names.iter().map(String::as_str).collect();
    let have: Vec<&str> = have.iter().map(String::as_str).filter(|s| has_commit(repo, s)).collect();
    if !have.is_empty() {
        range.push("--not");
        range.extend(&have);
    }
    if names.is_empty() || git(repo, &[&["rev-list", "--count"], range.as_slice()].concat())? == "0" {
        return Ok(Vec::new());
    }
    let file = temp_file();
    let made = git(repo, &[&["bundle", "create", "--quiet", &file], range.as_slice()].concat()).and_then(|_| std::fs::read(&file).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&file);
    made
}
/// 꾸러미의 커밋을 넣고 refs를 그 커밋으로 맞춘다. 이름은 부르는 쪽이 이미 확인했다.
pub fn unbundle(repo: &str, bytes: &[u8], refs: &Map<String, Value>) -> Result<(), String> {
    if !bytes.is_empty() {
        let file = temp_file();
        std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
        let done = git(repo, &["bundle", "unbundle", &file]);
        let _ = std::fs::remove_file(&file);
        done?;
    }
    for (name, sha) in refs {
        let sha = sha.as_str().filter(|s| has_commit(repo, s)).ok_or_else(|| format!("브랜치 {name}의 커밋을 받지 못했습니다."))?;
        git(repo, &["update-ref", &format!("refs/heads/{name}"), sha])?;
    }
    Ok(())
}
fn temp_file() -> String {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    std::env::temp_dir().join(format!("terrarium-{}-{n}.bundle", std::process::id())).to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_and_refs_of_the_handoff_are_taken() {
        for bad in ["", "/a", "../a", "a/../b", "C:/a", "a\\b", "a//b", "a:b", "a/.", "a./b"] {
            assert!(!is_safe_rel(bad), "{bad}");
        }
        assert!(is_safe_rel("settings-work.json") && is_safe_rel("worker/한글 1.log"));
        assert!(!is_record("remote.json", 1) && !is_record("merge.lock", 1) && !is_record("a.jsonl", MAX_FILE + 1) && is_record("workers.jsonl", 1));
        assert!(is_handoff_ref("h3/issue-12", "h3") && is_handoff_ref("integration/h3", "h3"));
        for bad in ["main", "h4/issue-1", "integration/h4", "h3/issue-", "h3/issue-1x", "h3/x"] {
            assert!(!is_handoff_ref(bad, "h3"), "{bad}");
        }
    }

    #[test]
    fn commits_travel_in_a_bundle_and_an_unchanged_branch_needs_none() {
        let dir = std::env::temp_dir().join(format!("terrarium-bundle-{}", std::process::id()));
        let at = |n: &str| dir.join(n).to_string_lossy().replace('\\', "/");
        let (a, b) = (at("a"), at("b"));
        for r in [&a, &b] {
            std::fs::create_dir_all(r).unwrap();
            git(r, &["init", "-q", "-b", "idle"]).unwrap();
        }
        let commit = |m: &str| {
            git(&a, &["-c", "user.name=t", "-c", "user.email=t@localhost", "commit", "-q", "--allow-empty", "-m", m]).unwrap();
            git(&a, &["rev-parse", "HEAD"]).unwrap()
        };
        let first = commit("1");
        git(&a, &["branch", "main"]).unwrap();
        let main: Map<String, Value> = [("main".to_string(), json!(first))].into_iter().collect();
        unbundle(&b, &bundle(&a, &main, &[]).unwrap(), &main).unwrap();
        assert_eq!(git(&b, &["rev-parse", "refs/heads/main"]).unwrap(), first);

        let second = commit("2");
        git(&a, &["branch", "h1/issue-1", &second]).unwrap();
        git(&a, &["branch", "h1/issue-2", &first]).unwrap();
        let refs = handoff_refs(&a, "h1").unwrap();
        unbundle(&b, &bundle(&a, &refs, &[first.clone()]).unwrap(), &refs).unwrap();
        assert_eq!(handoff_refs(&b, "h1").unwrap(), refs);
        assert!(bundle(&a, &main, &[first]).unwrap().is_empty());
        let missing: Map<String, Value> = [("h1/issue-3".to_string(), json!("0".repeat(40)))].into_iter().collect();
        assert!(unbundle(&b, &[], &missing).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
