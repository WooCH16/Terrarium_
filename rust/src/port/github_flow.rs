//! operator/github-flow.mjs: 대상 저장소의 GitHub Actions와 주고받는 공통 도우미. gh·git 호출 모양을 여기서 고정한다.
use super::exec::{env_get, exec_file, script_aware, ExecError, Opts};
pub use super::exec::Env;
use crate::jsx::{js_str, js_trim, JS_WS_CLASS};
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

pub const WORKFLOW_ISSUE: &str = "harness-issue-pr.yml";
pub const WORKFLOW_HANDOFF: &str = "harness-handoff-pr.yml";
pub const WORKFLOW_TRAIN: &str = "harness-train.yml";

static CONTROL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Zl}\p{Zp}]").expect("regex"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("[{JS_WS_CLASS}]+")).expect("regex"));
static REPO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("regex"));
static BAD_REMOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"[{JS_WS_CLASS}\x00]")).expect("regex"));

pub fn fwd(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_string()
}
/// 제어 문자를 지운 한 줄(300 UTF-16 단위까지).
pub fn one_line(text: &str) -> String {
    let t = CONTROL.replace_all(text, " ");
    let t = SPACES.replace_all(&t, " ");
    crate::jsx::utf16_prefix(js_trim(&t), 300)
}
pub fn is_repo(s: &str) -> bool {
    REPO.is_match(s)
}

/// 실행 폴더의 harness.json. (실행 폴더, 설정)
pub fn read_run(env: &Env) -> Result<(String, Value), String> {
    let dir = env_get(env, "HARNESS_RUN_DIR").filter(|d| !d.is_empty()).cloned().unwrap_or_else(|| ".".into());
    let abs = std::path::absolute(Path::new(&dir)).map_err(|e| e.to_string())?;
    let run = fwd(&abs.to_string_lossy());
    let file = format!("{run}/harness.json");
    if !Path::new(&file).exists() {
        return Err("실행 폴더에 harness.json이 없습니다.".into());
    }
    let config: Value = serde_json::from_str(&std::fs::read_to_string(&file).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let text = |k: &str| config.get(k).and_then(Value::as_str);
    if text("harnessDir").is_none() || text("targetProject").is_none() || !text("designatedRepo").is_some_and(is_repo) {
        return Err("harness.json에 harnessDir·targetProject·designatedRepo(owner/name)가 필요합니다.".into());
    }
    Ok((run, config))
}

/// 대상 원격 (repo, remote). 없거나 모양이 틀리면 None(로컬 흐름).
pub fn target_of(config: &Value) -> Option<(String, String)> {
    let repo = config.get("targetRepo").and_then(Value::as_str)?;
    let remote = config.get("targetRemote").and_then(Value::as_str)?;
    if !is_repo(repo) || repo.to_ascii_lowercase().ends_with(".git") {
        return None;
    }
    if js_trim(remote).is_empty() || BAD_REMOTE.is_match(remote) || remote.starts_with('-') {
        return None;
    }
    Some((repo.to_string(), remote.to_string()))
}

/// gh 실행(HARNESS_GH_BIN은 시험용 가짜 gh). ok_codes에 든 종료 코드는 stdout을 돌려준다.
pub struct Gh {
    env: Env,
    timeout: Duration,
}
impl Gh {
    pub fn new(env: Env, timeout: Duration) -> Gh {
        Gh { env, timeout }
    }
    pub fn run(&self, args: &[&str], ok_codes: &[i32]) -> Result<String, ExecError> {
        let (bin, mut full) = match env_get(&self.env, "HARNESS_GH_BIN").filter(|b| !b.is_empty()) {
            Some(custom) => script_aware(custom),
            None => ("gh".to_string(), Vec::new()),
        };
        full.extend(args.iter().map(|s| s.to_string()));
        match exec_file(&bin, &full, Opts { env: Some(&self.env), timeout: Some(self.timeout), max_buffer: 32 * 1024 * 1024, ..Default::default() }) {
            Err(e) if e.code.is_none() && e.status.is_some_and(|s| ok_codes.contains(&s)) => Ok(e.stdout),
            other => other,
        }
    }
}

/// 원격과 주고받는 git. 사용자의 git 설정은 쓰되 훅과 fsmonitor는 막는다.
pub struct RemoteGit {
    env: Env,
    timeout: Duration,
}
impl RemoteGit {
    pub fn new(mut env: Env, timeout: Duration) -> RemoteGit {
        env.insert("GIT_TERMINAL_PROMPT".into(), "0".into());
        let drop: [&str; 5] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_CONFIG_PARAMETERS"];
        env.retain(|k, _| !drop.iter().any(|d| k.eq_ignore_ascii_case(d)));
        RemoteGit { env, timeout }
    }
    pub fn run(&self, cwd: &str, args: &[&str]) -> Result<String, ExecError> {
        let hooks = if cfg!(windows) { r"\\.\NUL" } else { "/dev/null" };
        let mut full: Vec<String> = ["-C", cwd, "-c", &format!("core.hooksPath={hooks}"), "-c", "core.fsmonitor=false"].iter().map(|s| s.to_string()).collect();
        full.extend(args.iter().map(|s| s.to_string()));
        exec_file("git", &full, Opts { env: Some(&self.env), timeout: Some(self.timeout), max_buffer: 16 * 1024 * 1024, ..Default::default() }).map(|o| js_trim(&o).to_string())
    }
}

/// 원격 브랜치의 끝 해시. 없으면 None.
pub fn remote_sha(rgit: &RemoteGit, memo: &str, remote: &str, branch: &str) -> Result<Option<String>, ExecError> {
    let out = rgit.run(memo, &["ls-remote", remote, &format!("refs/heads/{branch}")])?;
    Ok(sha_from_ls_remote(&out, branch))
}
fn sha_from_ls_remote(out: &str, branch: &str) -> Option<String> {
    let suffix = format!("\trefs/heads/{branch}");
    let line = out.split('\n').map(js_trim).find(|l| l.ends_with(&suffix))?;
    let sha = line.split('\t').next()?;
    (sha.len() == 40 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then(|| sha.to_string())
}

pub fn has_workflow(gh: &Gh, repo: &str, file: &str) -> bool {
    gh.run(&["api", &format!("repos/{repo}/contents/.github/workflows/{file}?ref=main"), "--jq", ".path"], &[0]).is_ok()
}

/// head·base가 맞고 머리 커밋이 sha인 PR. 없으면 None. 읽기만 한다.
pub fn find_pr(gh: &Gh, repo: &str, head: &str, base: &str, sha: Option<&str>, state: &str) -> Result<Option<Value>, String> {
    let out = gh.run(&["pr", "list", "--repo", repo, "--head", head, "--base", base, "--state", state, "--json", "number,url,headRefOid,state,baseRefName,headRefName"], &[0]).map_err(describe)?;
    let list: Value = serde_json::from_str(if out.is_empty() { "[]" } else { &out }).map_err(|e| e.to_string())?;
    let Some(list) = list.as_array() else { return Ok(None) };
    let eq = |p: &Value, k: &str, v: &str| p.get(k).and_then(Value::as_str) == Some(v);
    let pr = list.iter().find(|p| eq(p, "headRefName", head) && eq(p, "baseRefName", base) && sha.is_none_or(|s| eq(p, "headRefOid", s)));
    Ok(pr.map(|p| json!({ "number": p.get("number"), "url": js_str(p.get("url")), "state": p.get("state"), "headRefOid": p.get("headRefOid") })))
}

pub fn describe(e: ExecError) -> String {
    let first = e.stderr.split('\n').map(str::trim).find(|l| !l.is_empty()).map(str::to_string);
    one_line(&first.or_else(|| e.code.map(str::to_string)).unwrap_or_else(|| format!("종료 코드 {}", e.status.map_or("없음".into(), |s| s.to_string()))))
}

/// `gh pr checks` 출력 → { state: pass|fail|pending, checks }
pub fn checks_from(out: &str) -> Value {
    let pending = || json!({ "state": "pending", "checks": [] });
    let Ok(list) = serde_json::from_str::<Value>(if out.is_empty() { "[]" } else { out }) else { return pending() };
    let Some(list) = list.as_array().filter(|l| !l.is_empty()) else { return pending() };
    let checks: Vec<Value> = list
        .iter()
        .map(|c| {
            let name = crate::jsx::str_or_empty(c.get("name"));
            json!({
                "name": crate::jsx::utf16_prefix(&one_line(&name), 100),
                "bucket": crate::jsx::str_or_empty(c.get("bucket")).to_lowercase(),
                "link": c.get("link").and_then(Value::as_str).map(|l| crate::jsx::utf16_prefix(l, 300)).unwrap_or_default(),
            })
        })
        .collect();
    let any = |b: &[&str]| checks.iter().any(|c| b.contains(&c["bucket"].as_str().unwrap_or("")));
    let state = if any(&["fail", "cancel"]) { "fail" } else if any(&["pending", ""]) { "pending" } else { "pass" };
    json!({ "state": state, "checks": checks })
}
pub fn read_checks(gh: &Gh, repo: &str, number: u64) -> Result<Value, String> {
    match gh.run(&["pr", "checks", &number.to_string(), "--repo", repo, "--json", "name,bucket,state,link"], &[0, 1, 8]) {
        Ok(out) => Ok(checks_from(&out)),
        Err(e) if e.stderr.to_ascii_lowercase().contains("no checks reported") => Ok(json!({ "state": "pending", "checks": [] })),
        Err(e) => Err(describe(e)),
    }
}

/// f가 값을 낼 때까지 poll마다 부른다. wait가 지나면 None.
pub fn poll<T, E>(mut f: impl FnMut() -> Result<Option<T>, E>, wait: Duration, interval: Duration) -> Result<Option<T>, E> {
    let started = Instant::now();
    loop {
        if let Some(v) = f()? {
            return Ok(Some(v));
        }
        if started.elapsed() >= wait {
            return Ok(None);
        }
        std::thread::sleep(interval);
    }
}

fn num(v: Option<&String>, default: u64) -> Duration {
    // Number(v): 빈 문자열은 0, 숫자가 아니면 기본값
    let n = v.and_then(|s| {
        let t = js_trim(s);
        if t.is_empty() { Some(0.0) } else { t.parse::<f64>().ok() }
    });
    let ms = n.filter(|n| n.is_finite() && *n >= 0.0).unwrap_or(default as f64);
    Duration::from_secs_f64(ms.min(1e12) / 1000.0)
}
/// (기다림 한도, 간격)
pub fn ci_wait(env: &Env) -> (Duration, Duration) {
    (num(env_get(env, "HARNESS_CI_WAIT_MS"), 30 * 60 * 1000), num(env_get(env, "HARNESS_CI_POLL_MS"), 15000))
}
pub fn train_wait(env: &Env) -> (Duration, Duration) {
    (num(env_get(env, "HARNESS_TRAIN_WAIT_MS"), 60 * 60 * 1000), num(env_get(env, "HARNESS_CI_POLL_MS"), 15000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_of_rejects_shapes_the_original_rejects() {
        let t = |repo: &str, remote: &str| target_of(&json!({ "targetRepo": repo, "targetRemote": remote }));
        assert!(t("o/r", "https://github.com/o/r.git").is_some());
        for (repo, remote) in [("o/r.git", "u"), ("o", "u"), ("o/r", ""), ("o/r", "  "), ("o/r", "-x"), ("o/r", "a b"), ("o/r", "a\u{0}b"), ("o/r/x", "u")] {
            assert!(t(repo, remote).is_none(), "{repo} {remote:?}");
        }
        assert!(target_of(&json!({})).is_none());
    }

    #[test]
    fn a_failure_without_words_shows_the_plain_exit_code() {
        let e = |status, code| ExecError { code, status, stdout: String::new(), stderr: "\n".into() };
        assert_eq!(describe(e(Some(1), None)), "종료 코드 1");
        assert_eq!(describe(e(None, None)), "종료 코드 없음");
        assert_eq!(describe(e(None, Some("ETIMEDOUT"))), "ETIMEDOUT");
    }

    #[test]
    fn checks_state_follows_buckets() {
        assert_eq!(checks_from("")["state"], "pending");
        assert_eq!(checks_from("x")["state"], "pending");
        assert_eq!(checks_from(r#"[{"name":"a","bucket":"pass"}]"#)["state"], "pass");
        assert_eq!(checks_from(r#"[{"name":"a","bucket":"pass"},{"bucket":"pending"}]"#)["state"], "pending");
        assert_eq!(checks_from(r#"[{"bucket":"pending"},{"bucket":"CANCEL"}]"#)["state"], "fail");
        assert_eq!(checks_from(r#"[{"name":"a\nb"}]"#)["checks"][0]["name"], "a b");
    }

    #[test]
    fn ls_remote_takes_the_exact_branch_only() {
        let sha = "a".repeat(40);
        let out = format!("{sha}\trefs/heads/h1/issue-7\n{}\trefs/heads/h1/issue-70", "b".repeat(40));
        assert_eq!(sha_from_ls_remote(&out, "h1/issue-7"), Some(sha));
        assert_eq!(sha_from_ls_remote("short\trefs/heads/x", "x"), None);
    }
}
