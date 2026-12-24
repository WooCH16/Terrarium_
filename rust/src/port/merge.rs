//! operator/merge-adapter.mjs: 허용 이슈 수집, 의존 처리, local-sequential·github-queue 어댑터, 반영 흐름의 git.
//! main은 land에서 허용된 40자리 해시의 커밋만 바뀐다. 이슈 본문·댓글·라벨은 신뢰하지 않는 데이터다.
use super::exec::{env_get, exec_file, node_bin, set_env, Env, ExecError, Opts};
use super::gh_deps::date_parse;
use super::handoff::handoff_names;
use super::host::{Host, HostError};
use super::issue_body::{parse_depends_on, plain_lines};
use super::launch::{assert_plain, fwd, real_path};
use super::model_exec::kill_tree;
use super::protocol::{ALLOWED_COMMIT, REPORT_HEAD, VERDICT_ALLOW, VERDICT_REJECT};
use super::sys;
use super::worker_env::worker_env;
use crate::jsx::{get, is_js_ws, js_str, js_trim, js_trim_end, str_or_empty, truthy, JS_WS_CLASS};
use regex::Regex;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug)]
pub enum Error {
    Usage(String),
    Config(String),
    Integrity(String),
    Stopped,
    Harness(String),
    /// git·gh 실행 실패
    Exec(ExecError),
    /// 파일 시스템 등. 코드는 Node의 e.code 또는 e.name
    Other(String),
    /// 시험이 넣은 가짜가 던진 것
    Thrown(HostError),
}
impl From<ExecError> for Error {
    fn from(e: ExecError) -> Error {
        Error::Exec(e)
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        let code = match e.kind() {
            std::io::ErrorKind::NotFound => "ENOENT",
            std::io::ErrorKind::PermissionDenied => "EPERM",
            std::io::ErrorKind::AlreadyExists => "EEXIST",
            _ => "Error",
        };
        Error::Other(code.into())
    }
}
impl From<HostError> for Error {
    fn from(e: HostError) -> Error {
        Error::Thrown(e)
    }
}
impl Error {
    pub fn timed_out(&self) -> bool {
        matches!(self, Error::Exec(e) if e.code == Some("ETIMEDOUT"))
    }
}
fn integrity<T>(m: impl Into<String>) -> Result<T, Error> {
    Err(Error::Integrity(m.into()))
}
fn harness<T>(m: impl Into<String>) -> Result<T, Error> {
    Err(Error::Harness(m.into()))
}

const EXCLUDED_LABELS: [&str; 6] = ["거부목록", "미완료", "막힘", "보류", "대기", "결정대기"];
const REJECT_LABELS: [&str; 3] = ["미완료", "거부목록", "막힘"];
const ZERO_SHA: &str = "0000000000000000000000000000000000000000";
const DEFAULT_TEST_TIMEOUT_MS: f64 = 5.0 * 60.0 * 1000.0;
const DEFAULT_BUDGET_MS: f64 = 60.0 * 60.0 * 1000.0;
const DEFAULT_OUTPUT_CAP: f64 = 8.0 * 1024.0 * 1024.0;
const DEFAULT_GIT_TIMEOUT_MS: f64 = 120.0 * 1000.0;
const DEFAULT_CLONE_TIMEOUT_MS: f64 = 10.0 * 60.0 * 1000.0;
/// 빈 트리: --attr-source로 주면 작업 트리·index의 .gitattributes를 읽지 않는다
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const SINK: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };
const HOOKS_SINK: &str = if cfg!(windows) { r"\\.\NUL" } else { "/dev/null" };

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new(&$pattern).expect("regex"));
    };
}
re!(FULL_SHA, r"^[0-9a-f]{40}$");
re!(HANDOFF, r"^h[1-9][0-9]{0,8}$");
re!(INTEGRATION, r"^integration/h[1-9][0-9]{0,8}$");
re!(REVIEW_URL, r"^https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/issues/[1-9][0-9]{0,9}#issuecomment-[0-9]{1,20}$");
re!(REPO, r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$");
re!(LOGIN, r"^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$");
re!(FORMAT_CHARS, r"\p{Cf}");
re!(VERDICT_SHAPE, format!(r"^[{JS_WS_CLASS}]*#{{1,6}}[{JS_WS_CLASS}]*리뷰어[{JS_WS_CLASS}]*판정"));
re!(HASH_LINE, r"^커밋 해시: ([0-9a-f]{40})[ \t]*$");
re!(ALLOWED_LINE, r"^허용된 커밋: ([0-9a-f]{40})[ \t]*$");
re!(TEST_ENV_DROP, r"(?i)^(HARNESS_|GH_|GITHUB_|GIT_|NODE_TEST_CONTEXT$)");
re!(GIT_ENV_DROP, r"(?i)^(GIT_|NODE_TEST_CONTEXT$)");
re!(EXTENSIONS_WORKTREE, r"(?i)^extensions\.worktreeconfig$");
re!(FALSEY, r"(?i)^(false|no|off|0|)$");
re!(RESERVED_NAME, "(?i)^(con|prn|aux|nul|com[0-9\u{b9}\u{b2}\u{b3}]|lpt[0-9\u{b9}\u{b2}\u{b3}]|conin\\$|conout\\$)$");
re!(PR_URL, r"(https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/pull/[1-9][0-9]{0,9})");
re!(DANGEROUS_KEY, r"(?i)^(merge\..+\.(driver|recursive)|filter\..+\.|diff\..+\.(textconv|command)|core\.(pager|sshcommand|hookspath|fsmonitor|attributesfile|editor|askpass|gitproxy)|include\.|includeif\.|url\..+\.(insteadof|pushinsteadof)|credential\.)");

// ---------- 신뢰하지 않는 텍스트 ----------

fn lines(text: &str) -> Vec<&str> {
    let parts: Vec<&str> = text.split('\n').collect();
    let last = parts.len() - 1;
    parts.into_iter().enumerate().map(|(i, l)| if i < last { l.strip_suffix('\r').unwrap_or(l) } else { l }).collect()
}
fn array<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    get(v, key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}
pub fn label_names(labels: Option<&Value>) -> Vec<String> {
    labels
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|l| if l.is_string() { l.as_str() } else { get(l, "name").and_then(Value::as_str) })
        .map(str::to_string)
        .collect()
}
/// 판정처럼 보이는 줄을 느슨하게 알아본다: 형식 문자를 지우고 NFKC.
fn loose(line: &str) -> String {
    FORMAT_CHARS.replace_all(line, "").nfkc().collect()
}
fn body_of(c: &Value) -> Option<&str> {
    get(c, "body").and_then(Value::as_str)
}
fn first_line(c: &Value) -> &str {
    body_of(c).map(|b| lines(b)[0]).unwrap_or("")
}
fn looks_like_verdict(c: &Value) -> bool {
    let lead = body_of(c).and_then(|b| lines(b).into_iter().find(|l| !js_trim(&loose(l)).is_empty())).unwrap_or("");
    VERDICT_SHAPE.is_match(&loose(lead))
}
fn login_of(c: &Value) -> String {
    let login = get(c, "author").and_then(|a| get(a, "login")).filter(|v| !v.is_null());
    login.map(|v| js_str(Some(v))).unwrap_or_default().to_lowercase()
}
fn number_of(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}
/// createdAt이 모두 유효하면 시간순(같으면 id, 목록 순서).
fn in_order<'a>(comments: &'a [Value]) -> Vec<&'a Value> {
    let times: Vec<Option<i64>> = comments.iter().map(|c| date_parse(get(c, "createdAt"))).collect();
    let mut out: Vec<(usize, &Value)> = comments.iter().enumerate().collect();
    if times.iter().all(Option::is_some) {
        out.sort_by(|a, b| {
            times[a.0].cmp(&times[b.0]).then_with(|| {
                let d = number_of(get(a.1, "id")) - number_of(get(b.1, "id"));
                d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
            })
        });
    }
    out.into_iter().map(|x| x.1).collect()
}
fn reviewer(login: Option<&str>) -> Option<String> {
    login.filter(|l| LOGIN.is_match(l)).map(str::to_lowercase)
}
fn safe_issue(v: Option<&Value>) -> Option<u64> {
    let f = v.and_then(Value::as_f64)?;
    (f.fract() == 0.0 && f > 0.0 && f <= 9_007_199_254_740_991.0).then_some(f as u64)
}

/// 허용된 이슈: {issue, sha, reviewUrl, dependsOn}. 최신 판정이 정확히 허용이고 보고서의 해시와 묶인 것만.
pub fn collect_allowed(issues: &[Value], reviewer_login: Option<&str>) -> Vec<Value> {
    let who = reviewer(reviewer_login);
    let mut out = Vec::new();
    for issue in issues {
        let Some(number) = safe_issue(get(issue, "number")) else { continue };
        if label_names(get(issue, "labels")).iter().any(|n| EXCLUDED_LABELS.contains(&n.as_str())) {
            continue;
        }
        let comments = in_order(array(issue, "comments"));
        let mut verdict_at = None;
        for (i, c) in comments.iter().enumerate() {
            if looks_like_verdict(c) && who.as_ref().is_none_or(|w| &login_of(c) == w) {
                verdict_at = Some(i);
            }
        }
        let Some(verdict_at) = verdict_at else { continue };
        if js_trim_end(first_line(comments[verdict_at])) != VERDICT_ALLOW {
            continue;
        }
        // 판정 뒤에 새 결과 보고서가 있으면 그 판정은 지난 결과의 것이다
        if comments[verdict_at + 1..].iter().any(|c| first_line(c).starts_with(REPORT_HEAD)) {
            continue;
        }
        let verdict = comments[verdict_at];
        let Some(url) = get(verdict, "url").and_then(Value::as_str).filter(|u| REVIEW_URL.is_match(u)) else { continue };
        let Some(report_at) = (0..verdict_at).rev().find(|&i| first_line(comments[i]).starts_with(REPORT_HEAD)) else { continue };
        let hash_lines: Vec<String> = plain_lines(body_of(comments[report_at]).unwrap_or("")).into_iter().filter(|l| l.starts_with("커밋 해시:")).collect();
        if hash_lines.len() != 1 {
            continue;
        }
        let Some(sha) = HASH_LINE.captures(&hash_lines[0]).map(|m| m[1].to_string()) else { continue };
        let bound: Vec<String> = plain_lines(body_of(verdict).unwrap_or("")).into_iter().filter(|l| l.starts_with(ALLOWED_COMMIT)).collect();
        if !(bound.len() == 1 && ALLOWED_LINE.captures(&bound[0]).is_some_and(|m| m[1] == sha)) {
            continue;
        }
        // 보고서·판정이 수정됐거나 시각을 읽을 수 없으면 제외한다
        let edited = [comments[report_at], verdict].iter().any(|c| match (date_parse(get(c, "createdAt")), date_parse(get(c, "updatedAt"))) {
            (Some(created), Some(updated)) => updated > created,
            _ => true,
        });
        if edited {
            continue;
        }
        let Some(depends) = parse_depends_on(&str_or_empty(get(issue, "body"))) else { continue };
        out.push(json!({ "issue": number, "sha": sha, "reviewUrl": url, "dependsOn": depends }));
    }
    out
}

/// 반려 표시(거부 판정, 미완료·거부목록·막힘 라벨). 판정 전이면 None.
pub fn rejection_of(issue: &Value, reviewer_login: Option<&str>) -> Option<String> {
    let labels = label_names(get(issue, "labels"));
    if let Some(l) = REJECT_LABELS.iter().find(|x| labels.iter().any(|l| l == *x)) {
        return Some(format!("상태가 {l}"));
    }
    let who = reviewer(reviewer_login);
    let comments = in_order(array(issue, "comments"));
    let last = comments.iter().filter(|c| looks_like_verdict(c) && who.as_ref().is_none_or(|w| &login_of(c) == w)).next_back()?;
    let head = lines(&js_str(get(last, "body"))).first().map(|l| l.to_string()).unwrap_or_default();
    (js_trim_end(&head) == VERDICT_REJECT).then(|| "리뷰어 거부".to_string())
}

/// 의존 순서를 다루는 항목.
pub trait Node {
    fn issue(&self) -> u64;
    fn depends(&self) -> Vec<u64>;
}
impl Node for Value {
    fn issue(&self) -> u64 {
        safe_issue(get(self, "issue")).unwrap_or(0)
    }
    fn depends(&self) -> Vec<u64> {
        array(self, "dependsOn").iter().filter_map(Value::as_u64).collect()
    }
}

/// 막힌 이슈에 (연쇄로) 의존하는 이슈를 뺀다.
pub fn exclude_dependents<T: Node + Clone>(allowed: &[T], blocked: &[u64]) -> Vec<T> {
    let mut dead: HashSet<u64> = blocked.iter().copied().collect();
    let mut changed = true;
    while changed {
        changed = false;
        for item in allowed {
            if !dead.contains(&item.issue()) && item.depends().iter().any(|d| dead.contains(d)) {
                dead.insert(item.issue());
                changed = true;
            }
        }
    }
    allowed.iter().filter(|x| !dead.contains(&x.issue())).cloned().collect()
}

/// 의존 순서(번호순 안정). 순환에 든 이슈와 그에 의존하는 이슈는 둘째 목록.
pub fn order_allowed<T: Node + Clone>(allowed: &[T]) -> (Vec<T>, Vec<T>) {
    let numbers: HashSet<u64> = allowed.iter().map(Node::issue).collect();
    let mut done: HashSet<u64> = HashSet::new();
    let mut ordered = Vec::new();
    let mut rest: Vec<T> = allowed.to_vec();
    rest.sort_by_key(Node::issue);
    let mut progress = true;
    while progress {
        progress = false;
        for item in &rest {
            if done.contains(&item.issue()) {
                continue;
            }
            if item.depends().iter().all(|d| !numbers.contains(d) || done.contains(d)) {
                done.insert(item.issue());
                ordered.push(item.clone());
                progress = true;
            }
        }
    }
    let cyclic = rest.into_iter().filter(|x| !done.contains(&x.issue())).collect();
    (ordered, cyclic)
}

// ---------- git ----------

fn drop_keys(env: &mut Env, pattern: &Regex) {
    env.retain(|k, _| !pattern.is_match(k));
}
/// Windows의 환경 변수 이름은 대소문자를 구별하지 않는다: 같은 이름을 지우고 넣는다.
fn set_var(env: &mut Env, name: &str, value: &str) {
    if cfg!(windows) {
        env.retain(|k, _| !k.eq_ignore_ascii_case(name));
    }
    env.insert(name.into(), value.into());
}
fn git_env(base: &Env) -> Env {
    let mut env = base.clone();
    drop_keys(&mut env, &GIT_ENV_DROP);
    for (k, v) in [
        ("GIT_NO_REPLACE_OBJECTS", "1"), ("GIT_TERMINAL_PROMPT", "0"), ("GIT_EDITOR", "true"), ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", SINK), ("GIT_GRAFT_FILE", SINK), ("GIT_ATTR_NOSYSTEM", "1"),
        ("GIT_AUTHOR_NAME", "terrarium-operator"), ("GIT_AUTHOR_EMAIL", "operator@localhost"),
        ("GIT_COMMITTER_NAME", "terrarium-operator"), ("GIT_COMMITTER_EMAIL", "operator@localhost"),
    ] {
        set_var(&mut env, k, v);
    }
    env
}
/// 검토 전 워커 코드가 도는 시험 자식의 환경: 워커와 같은 허용 목록에서 하네스·GitHub·git 것을 뺀다.
fn test_env(base: &Env) -> Env {
    let map: Map<String, Value> = base.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let mut env: Env = worker_env(&map).into_iter().map(|(k, v)| (k, js_str(Some(&v)))).collect();
    drop_keys(&mut env, &TEST_ENV_DROP);
    env
}

/// 믿는 git: 빈 설정 sink, 훅·attributes 끔, 시간 제한, 출력 상한.
pub struct Git {
    bin: String,
    env: Env,
    timeout: Duration,
}
impl Git {
    pub fn open(env: &Env, bin: Option<String>, timeout_ms: Option<f64>) -> Git {
        Git { bin: bin.unwrap_or_else(|| "git".into()), env: git_env(env), timeout: Duration::from_millis(timeout_ms.unwrap_or(DEFAULT_GIT_TIMEOUT_MS) as u64) }
    }
    pub fn run_with(&self, cwd: &str, args: &[&str], attr_source: Option<&str>, timeout: Option<Duration>) -> Result<String, Error> {
        let attr = format!("--attr-source={}", attr_source.unwrap_or(EMPTY_TREE));
        let hooks = format!("core.hooksPath={HOOKS_SINK}");
        let attributes = format!("core.attributesFile={SINK}");
        let mut full: Vec<String> = ["-C", cwd, &attr, "-c", &hooks, "-c", &attributes, "-c", "core.fsmonitor=false", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false", "-c", "advice.graftFileDeprecated=false"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        full.extend(args.iter().map(|s| s.to_string()));
        let lower = self.bin.to_ascii_lowercase();
        let file = if lower.ends_with(".mjs") || lower.ends_with(".js") {
            full.insert(0, self.bin.clone());
            node_bin()
        } else {
            self.bin.clone()
        };
        let out = exec_file(&file, &full, Opts { env: Some(&self.env), timeout: Some(timeout.unwrap_or(self.timeout)), max_buffer: 64 * 1024 * 1024, ..Default::default() })?;
        Ok(js_trim(&out).to_string())
    }
    pub fn run(&self, cwd: &str, args: &[&str]) -> Result<String, Error> {
        self.run_with(cwd, args, None, None)
    }
    /// 실패하면 None. 시간 초과는 던진다.
    fn attempt(&self, cwd: &str, args: &[&str]) -> Result<Option<String>, Error> {
        match self.run(cwd, args) {
            Ok(o) => Ok(Some(o)),
            Err(e) if e.timed_out() => Err(e),
            Err(_) => Ok(None),
        }
    }
    /// a가 b의 조상인가. 종료 코드 1만 "아니오"다.
    pub fn is_ancestor(&self, cwd: &str, a: &str, b: &str) -> Result<bool, Error> {
        match self.run(cwd, &["merge-base", "--is-ancestor", a, b]) {
            Ok(_) => Ok(true),
            Err(Error::Exec(e)) if e.code.is_none() && e.status == Some(1) => Ok(false),
            Err(e) => Err(e),
        }
    }
    fn ref_of(&self, cwd: &str, name: &str) -> Result<Option<String>, Error> {
        Ok(self.attempt(cwd, &["rev-parse", "--verify", "--quiet", name])?.filter(|s| !s.is_empty()))
    }
}

/// 저장소 설정에 병합 드라이버·필터·훅 경로 등이 있으면 시작하지 않는다.
fn verify_repo_config(git: &Git, memo: &str) -> Result<(), Error> {
    let out = git.run(memo, &["config", "--list", "--show-origin", "--show-scope", "-z"])?;
    let tokens: Vec<&str> = out.split('\0').collect();
    for chunk in tokens.chunks_exact(3) {
        if !chunk[1].starts_with("file:") {
            continue;
        }
        let (key, value) = match chunk[2].split_once('\n') {
            Some((k, v)) => (k, Some(v)),
            None => (chunk[2], None),
        };
        if DANGEROUS_KEY.is_match(key) {
            return integrity("저장소 설정에 믿는 실행에서 쓸 수 없는 설정(병합 드라이버·필터·pager·훅 경로·include 등)이 있어 시작하지 않았습니다.");
        }
        if EXTENSIONS_WORKTREE.is_match(key) && !value.is_some_and(|v| FALSEY.is_match(js_trim(v))) {
            return integrity("extensions.worktreeConfig가 켜진 저장소는 worktree 설정(config.worktree)을 믿을 수 없어 시작하지 않았습니다.");
        }
    }
    Ok(())
}

fn worktree_blocks(out: &str) -> Vec<Vec<&str>> {
    let mut blocks: Vec<Vec<&str>> = vec![Vec::new()];
    for l in lines(out) {
        if l.is_empty() {
            blocks.push(Vec::new());
        } else {
            blocks.last_mut().expect("블록").push(l);
        }
    }
    blocks
}

/// 브랜치를 old에서 next로 앞으로만 옮긴다(update-ref compare-and-set).
pub fn advance_branch(git: &Git, memo: &str, branch: &str, next: &str, old: Option<&str>, allow_primary: bool) -> Result<(), Error> {
    if !FULL_SHA.is_match(next) {
        return integrity("옮길 커밋 해시가 40자리가 아닙니다.");
    }
    let r = format!("refs/heads/{branch}");
    let moved = || Error::Integrity(format!("{branch} 브랜치가 작업 도중 움직였습니다. 아무것도 바꾸지 않았습니다."));
    if git.ref_of(memo, &r)?.as_deref() != old {
        return Err(moved());
    }
    if let Some(old) = old {
        if !git.is_ancestor(memo, old, next)? {
            return integrity(format!("{branch} 브랜치를 앞으로만 옮길 수 있습니다."));
        }
    }
    // 그 브랜치가 memo 말고 다른 작업 폴더에 열려 있으면 옮기기 전에 거부한다
    let norm = |p: &str| fwd(&real_path(p).unwrap_or_else(|_| p.to_string())).to_lowercase();
    let mine = norm(memo);
    let branch_line = format!("branch {r}");
    for block in worktree_blocks(&git.run(memo, &["worktree", "list", "--porcelain"])?) {
        let path = block.iter().find_map(|l| l.strip_prefix("worktree "));
        if let Some(path) = path {
            if block.iter().any(|l| *l == branch_line) && norm(path) != mine {
                return harness(format!("{branch} 브랜치가 다른 작업 폴더에 체크아웃되어 있어 옮기지 않았습니다."));
            }
        }
    }
    let here = git.attempt(memo, &["symbolic-ref", "-q", "HEAD"])?.as_deref() == Some(r.as_str());
    if here {
        if !allow_primary {
            return harness(format!("{branch} 브랜치가 대상 프로젝트의 체크아웃에 열려 있어 옮기지 않았습니다."));
        }
        let attr = Some(old.unwrap_or(EMPTY_TREE));
        if !git.run_with(memo, &["status", "--porcelain", "--untracked-files=no"], attr, None)?.is_empty() {
            return harness(format!("{branch}가 체크아웃된 폴더에 커밋하지 않은 변경이 있어 옮기지 않았습니다."));
        }
        if !git.run_with(memo, &["status", "--porcelain", "--untracked-files=all", "--", ".gitattributes", ":(glob)**/.gitattributes"], attr, None)?.is_empty() {
            return harness(format!("{branch}가 체크아웃된 폴더에 추적되지 않았거나 바뀐 .gitattributes가 있어 옮기지 않았습니다."));
        }
        if Some(git.run(memo, &["rev-parse", "HEAD"])?.as_str()) != old {
            return Err(moved());
        }
    }
    git.run(memo, &["update-ref", "-m", "terrarium merge adapter", &r, next, old.unwrap_or(ZERO_SHA)])?;
    if here {
        let old = old.expect("체크아웃된 브랜치에는 옛 끝이 있다");
        if let Err(e) = git.run_with(memo, &["read-tree", "-m", "-u", old, next], Some(next), None) {
            let _ = git.run(memo, &["update-ref", &r, old, next]);
            if e.timed_out() {
                return Err(e);
            }
            return harness(format!("{branch} 작업 트리를 새 커밋에 맞추지 못해 되돌렸습니다."));
        }
    }
    Ok(())
}

/// 다시 만든 통합 브랜치만 앞으로가 아닌 곳으로 옮긴다.
pub fn replace_integration(git: &Git, memo: &str, branch: &str, next: &str, old: &str) -> Result<(), Error> {
    if !INTEGRATION.is_match(branch) {
        return integrity("다시 만들어 옮기는 브랜치는 integration/h<N> 모양뿐입니다.");
    }
    if !FULL_SHA.is_match(next) || !FULL_SHA.is_match(old) {
        return integrity("옮길 커밋 해시가 40자리가 아닙니다.");
    }
    let r = format!("refs/heads/{branch}");
    let branch_line = format!("branch {r}");
    if worktree_blocks(&git.run(memo, &["worktree", "list", "--porcelain"])?).iter().any(|b| b.iter().any(|l| *l == branch_line)) {
        return harness(format!("{branch} 브랜치가 작업 폴더에 체크아웃되어 있어 다시 만들지 않았습니다."));
    }
    git.run(memo, &["update-ref", "-m", "terrarium push-branch rebuild (8-35)", &r, next, old])?;
    Ok(())
}

// ---------- 시험 실행 ----------

/// 합치기 한 번의 바깥 세계. 시험의 가짜(isStopped, runTests, afterTest, beforeFinal, now)는 host를 거친다.
pub struct Ctx<'a, 'h> {
    pub memo: String,
    pub run: String,
    pub handoff: String,
    /// 원본의 deps.env ?? process.env
    pub env: Env,
    pub git_bin: Option<String>,
    pub git_timeout_ms: Option<f64>,
    pub clone_timeout_ms: Option<f64>,
    pub test_timeout_ms: Option<f64>,
    pub budget_ms: Option<f64>,
    pub output_cap: Option<f64>,
    /// isStopped가 주입되지 않았을 때 stopped.json을 본다
    pub default_stopped: bool,
    pub host: &'a RefCell<&'h mut dyn Host>,
}
impl Ctx<'_, '_> {
    pub fn session(&self) -> Git {
        Git::open(&self.env, self.git_bin.clone(), self.git_timeout_ms)
    }
    fn fake(&self, name: &str, args: Value) -> Result<Option<Value>, Error> {
        let mut host = self.host.borrow_mut();
        if !host.injected(name) {
            return Ok(None);
        }
        Ok(Some(host.call(name, args)?))
    }
    pub fn check_stop(&self) -> Result<(), Error> {
        let stopped = match self.fake("isStopped", json!([]))? {
            Some(v) => truthy(Some(&v)),
            None => self.default_stopped && super::launch::is_stopped(&self.run, &self.handoff),
        };
        if stopped {
            return Err(Error::Stopped);
        }
        Ok(())
    }
    fn now(&self) -> Result<f64, Error> {
        Ok(self.fake("now", json!([]))?.and_then(|v| v.as_f64()).unwrap_or_else(|| sys::now_ms() as f64))
    }
    fn names(&self, issue: Option<u64>) -> Result<Value, Error> {
        handoff_names(Some(&json!(self.handoff)), issue.map(|i| json!(i)).as_ref(), Some(&json!(self.run))).map_err(Error::Harness)
    }
    pub fn issue_branch(&self, issue: u64) -> Result<String, Error> {
        Ok(js_str(self.names(Some(issue))?.get("issueBranch")))
    }
    pub fn integration_branch(&self) -> Result<String, Error> {
        Ok(js_str(self.names(None)?.get("integrationBranch")))
    }
}

pub struct TestRun {
    pub ok: bool,
    pub timed_out: bool,
    pub over_cap: bool,
}

static SEQUENCE: AtomicU64 = AtomicU64::new(0);
/// 겹치지 않는 이름 조각(randomUUID·randomBytes 대신).
pub fn unique() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let mut x = now ^ (u64::from(std::process::id()) << 32) ^ SEQUENCE.fetch_add(1, Ordering::SeqCst).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for _ in 0..3 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
    }
    format!("{x:016x}")
}

/// 시험이 끝난 뒤 남은 자손을 정리한다(Windows): 시험 시작 뒤에 생겼고 root의 자손인 프로세스.
#[cfg(windows)]
fn sweep(root_pid: u32, started_ms: i64) {
    let script = format!(
        "$r={root_pid};$s=[DateTimeOffset]::FromUnixTimeMilliseconds({}).UtcDateTime;$all=@(Get-CimInstance Win32_Process | Where-Object {{ $_.CreationDate -ge $s.ToLocalTime() }});$kill=New-Object System.Collections.ArrayList;$q=New-Object System.Collections.Queue;$q.Enqueue($r);while($q.Count -gt 0){{$p=$q.Dequeue();foreach($c in $all){{if($c.ParentProcessId -eq $p -and -not $kill.Contains([int]$c.ProcessId)){{[void]$kill.Add([int]$c.ProcessId);$q.Enqueue([int]$c.ProcessId)}}}}}}foreach($k in $kill){{Stop-Process -Id $k -Force -ErrorAction SilentlyContinue}}",
        started_ms - 2000
    );
    let system_root = std::env::var("SystemRoot").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "C:\\Windows".into());
    let args: Vec<String> = ["-NoProfile", "-NonInteractive", "-Command", &script].iter().map(|s| s.to_string()).collect();
    let _ = exec_file(&format!("{system_root}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"), &args, Opts { timeout: Some(Duration::from_secs(20)), ..Default::default() });
}
#[cfg(not(windows))]
fn sweep(_root_pid: u32, _started_ms: i64) {}

/// process.allowedNodeEnvironmentFlags.has('--test-isolation'): 쓰는 Node에게 묻는다.
fn isolation_supported() -> bool {
    let args: Vec<String> = ["-p", "process.allowedNodeEnvironmentFlags.has('--test-isolation')"].iter().map(|s| s.to_string()).collect();
    exec_file(&node_bin(), &args, Opts::default()).is_ok_and(|o| js_trim(&o) == "true")
}

/// node --test를 시간 제한과 출력 상한을 두고 돌린다. 시험용 HOME·TEMP, 토큰류 환경 변수는 넘기지 않는다(샌드박스는 아니다).
pub fn run_node_tests(cwd: &str, timeout_ms: f64, max_bytes: f64, base_env: &Env) -> TestRun {
    let failed = || TestRun { ok: false, timed_out: false, over_cap: false };
    let started_ms = sys::now_ms();
    let marker = unique();
    let parent = fwd(cwd).rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_else(|| ".".into());
    let home = format!("{parent}/testhome-{}", &unique()[..6]);
    let remove_home = || remove_dir(&home);
    if std::fs::create_dir(&home).and_then(|()| std::fs::create_dir(format!("{home}/tmp"))).and_then(|()| std::fs::write(format!("{home}/gitconfig"), "")).is_err() {
        let _ = remove_home();
        return failed();
    }
    let mut env = test_env(base_env);
    let tmp = format!("{home}/tmp");
    let gitconfig = format!("{home}/gitconfig");
    for (k, v) in [("HOME", &home), ("USERPROFILE", &home), ("XDG_CONFIG_HOME", &home), ("APPDATA", &home), ("LOCALAPPDATA", &home), ("TEMP", &tmp), ("TMP", &tmp), ("TMPDIR", &tmp), ("GIT_CONFIG_GLOBAL", &gitconfig)] {
        set_var(&mut env, k, v);
    }
    set_var(&mut env, "GIT_CONFIG_NOSYSTEM", "1");
    set_var(&mut env, "TERRARIUM_TEST_SWEEP", &marker);
    let mut command = std::process::Command::new(node_bin());
    set_env(&mut command, &env);
    command.arg("--test");
    if isolation_supported() {
        command.arg("--test-isolation=none");
    }
    command.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let Ok(mut child) = command.spawn() else {
        let _ = remove_home();
        return failed();
    };
    crate::job::tie_to_parent(&child);
    let pid = child.id();
    let bytes = Arc::new(AtomicU64::new(0));
    let drain = |r: Box<dyn Read + Send>| {
        let bytes = bytes.clone();
        std::thread::spawn(move || {
            let mut r = r;
            let mut buf = [0u8; 8192];
            while let Ok(n) = r.read(&mut buf) {
                if n == 0 {
                    break;
                }
                bytes.fetch_add(n as u64, Ordering::SeqCst);
            }
        })
    };
    let readers = [drain(Box::new(child.stdout.take().expect("stdout"))), drain(Box::new(child.stderr.take().expect("stderr")))];
    let started = Instant::now();
    let (mut timed_out, mut over_cap) = (false, false);
    let mut killed_at: Option<Instant> = None;
    let mut status = None;
    let forced = loop {
        if status.is_none() {
            status = child.try_wait().ok().flatten();
        }
        if status.is_some() && readers.iter().all(std::thread::JoinHandle::is_finished) {
            break false;
        }
        if !over_cap && bytes.load(Ordering::SeqCst) as f64 > max_bytes {
            over_cap = true;
            kill_tree(pid);
            let _ = child.kill();
            killed_at.get_or_insert_with(Instant::now);
        }
        if !timed_out && timeout_ms > 0.0 && started.elapsed() >= Duration::from_millis(timeout_ms as u64) {
            timed_out = true;
            kill_tree(pid);
            let _ = child.kill();
            killed_at.get_or_insert_with(Instant::now);
        }
        if killed_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(2)) {
            break true;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // 마지막으로 읽은 것까지 상한을 본다
    over_cap |= bytes.load(Ordering::SeqCst) as f64 > max_bytes;
    sweep(pid, started_ms);
    let _ = remove_home();
    let code_ok = !forced && status.and_then(|s| s.code()) == Some(0);
    TestRun { ok: code_ok && !timed_out && !over_cap, timed_out, over_cap }
}

fn remove_dir(folder: &str) -> std::io::Result<()> {
    for attempt in 0..5 {
        match std::fs::remove_dir_all(folder) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if attempt == 4 => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(100 * (attempt + 1))),
        }
    }
    Ok(())
}

fn ensure_namespace(run: &str, handoff: &str) -> Result<(String, String), Error> {
    let real = real_path(run)?;
    let wt = format!("{run}/worktrees");
    let root = format!("{wt}/{handoff}");
    let check = || -> Result<(), Error> {
        assert_plain(&wt, &format!("{real}/worktrees"), "worktrees").map_err(Error::Harness)?;
        assert_plain(&root, &format!("{real}/worktrees/{handoff}"), &format!("worktrees/{handoff}")).map_err(Error::Harness)?;
        Ok(())
    };
    check()?;
    std::fs::create_dir_all(&root)?;
    check()?;
    Ok((real, root))
}

enum CloneError {
    Checkout,
    Other(Error),
}
impl From<Error> for CloneError {
    fn from(e: Error) -> CloneError {
        CloneError::Other(e)
    }
}

/// 검토 전 코드를 돌릴 일회용 클론. 끝나면 지운다.
fn with_test_clone<T>(git: &Git, ctx: &Ctx, commit: &str, f: impl FnOnce(&str) -> Result<T, Error>) -> Result<T, CloneError> {
    let (real, root) = ensure_namespace(&ctx.run, &ctx.handoff)?;
    let folder = format!("{root}/testclone");
    let expected = format!("{real}/worktrees/{}/testclone", ctx.handoff);
    let shown = format!("worktrees/{}/testclone", ctx.handoff);
    let remove = || -> Result<(), Error> {
        if assert_plain(&folder, &expected, &shown).map_err(Error::Harness)? {
            remove_dir(&folder)?;
        }
        Ok(())
    };
    remove()?;
    let result = (|| -> Result<T, CloneError> {
        let timeout = Duration::from_millis(ctx.clone_timeout_ms.unwrap_or(DEFAULT_CLONE_TIMEOUT_MS) as u64);
        git.run_with(&ctx.memo, &["clone", "--local", "--no-hardlinks", "--no-checkout", "-q", "--", &ctx.memo, &folder], None, Some(timeout))?;
        assert_plain(&folder, &expected, &shown).map_err(Error::Harness)?;
        if let Err(e) = git.run_with(&folder, &["checkout", "-q", "--detach", commit], Some(commit), None) {
            return Err(if e.timed_out() { CloneError::Other(e) } else { CloneError::Checkout });
        }
        git.run(&folder, &["remote", "remove", "origin"])?;
        Ok(f(&folder)?)
    })();
    let failed = result.is_err();
    if remove().is_err() && !failed {
        return Err(CloneError::Other(Error::Harness("시험용 클론 폴더를 지우지 못했습니다.".into())));
    }
    if !failed && Path::new(&folder).exists() {
        return Err(CloneError::Other(Error::Harness("시험용 클론 폴더가 남아 있습니다.".into())));
    }
    result
}

/// 사용자 저장소의 중요한 상태(ref, HEAD, config·hooks·info 등)가 실행 중 바뀌지 않았는지.
struct Guard {
    common: String,
    before: String,
}
fn signature(path: &str) -> String {
    let Ok(st) = std::fs::symlink_metadata(path) else { return "null".into() };
    if st.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else { return "null".into() };
        let mut names: Vec<String> = entries.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        return names.iter().map(|n| format!("{n}:{}", signature(&format!("{path}/{n}")))).collect::<Vec<_>>().join(",");
    }
    match std::fs::read(path) {
        Ok(bytes) => Sha1::digest(bytes).iter().map(|b| format!("{b:02x}")).collect(),
        Err(_) => "null".into(),
    }
}
fn snapshot(git: &Git, ctx: &Ctx, common: &str) -> Result<String, Error> {
    // 다른 하달의 이슈·통합 브랜치는 동시에 움직일 수 있어 뺀다
    let mine = |name: &str| {
        let handoff = name.strip_prefix("refs/heads/").and_then(|rest| match rest.strip_prefix("integration/") {
            Some(h) => HANDOFF.is_match(h).then_some(h),
            None => rest.split_once('/').map(|(h, _)| h).filter(|h| h.starts_with('h') && h.len() > 1 && h[1..].bytes().all(|b| b.is_ascii_digit())),
        });
        handoff.is_none_or(|h| h == ctx.handoff)
    };
    let refs: Vec<String> = git.run(&ctx.memo, &["for-each-ref", "--format=%(refname) %(objectname)"])?.split('\n').filter(|l| mine(l.split(' ').next().unwrap_or(""))).map(str::to_string).collect();
    let head = git.attempt(&ctx.memo, &["symbolic-ref", "-q", "HEAD"])?;
    let worktrees = std::fs::read_dir(format!("{common}/worktrees"))
        .map(|entries| {
            let mut names: Vec<String> = entries.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
                .iter()
                .map(|n| ["gitdir", "commondir", "config.worktree", "locked"].map(|x| format!("{n}/{x}:{}", signature(&format!("{common}/worktrees/{n}/{x}")))).join(";"))
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_else(|_| "null".into());
    let sig = |name: &str| signature(&format!("{common}/{name}"));
    Ok(json!({ "refs": refs, "head": head, "config": sig("config"), "configWorktree": sig("config.worktree"), "worktrees": worktrees, "hooks": sig("hooks"), "info": sig("info"), "shallow": sig("shallow"), "objectsInfo": sig("objects/info") }).to_string())
}
impl Guard {
    fn new(git: &Git, ctx: &Ctx) -> Result<Guard, Error> {
        let common = fwd(&git.run(&ctx.memo, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?);
        let before = snapshot(git, ctx, &common)?;
        Ok(Guard { common, before })
    }
    fn check(&self, git: &Git, ctx: &Ctx) -> Result<(), Error> {
        if snapshot(git, ctx, &self.common)? != self.before {
            return integrity("실행 중 사용자 저장소의 ref·설정·훅·info·grafts가 바뀌어 중단했습니다.");
        }
        Ok(())
    }
}

/// 서로를 품은 항목은 품긴 것을 앞으로.
pub fn order_by_ancestry<T: Clone>(git: &Git, memo: &str, items: &[T], sha: impl Fn(&T) -> Option<String>) -> Result<Vec<T>, Error> {
    let mut cache: HashMap<(String, String), bool> = HashMap::new();
    let mut left: Vec<T> = items.to_vec();
    let mut out = Vec::new();
    while !left.is_empty() {
        let shas: Vec<Option<String>> = left.iter().map(&sha).collect();
        let mut picked = None;
        'candidate: for (k, x) in shas.iter().enumerate() {
            for (j, y) in shas.iter().enumerate() {
                if j == k {
                    continue;
                }
                if let (Some(a), Some(b)) = (y, x) {
                    if a != b {
                        let key = (a.clone(), b.clone());
                        let contains = match cache.get(&key) {
                            Some(v) => *v,
                            None => {
                                let v = git.is_ancestor(memo, a, b)?;
                                cache.insert(key, v);
                                v
                            }
                        };
                        if contains {
                            continue 'candidate;
                        }
                    }
                }
            }
            picked = Some(k);
            break;
        }
        out.push(left.remove(picked.unwrap_or(0)));
    }
    Ok(out)
}

fn is_reserved_path(p: &str) -> bool {
    p.split('/').any(|seg| RESERVED_NAME.is_match(seg.split('.').next().unwrap_or("")) || seg.ends_with('.') || seg.ends_with(' ') || seg.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || c <= '\u{1f}'))
}

#[derive(Clone)]
pub struct Merge {
    pub commit: String,
    pub tree: String,
    pub parents: [String; 2],
    pub sha: String,
}

/// prev에 sha를 합친 병합 커밋을 배관으로 만든다. 충돌이면 None.
pub fn build_merge(git: &Git, memo: &str, prev: &str, sha: &str, message: &str) -> Result<Option<Merge>, Error> {
    let out = match git.run(memo, &["merge-tree", "--write-tree", "--no-messages", prev, sha]) {
        Ok(o) => o,
        Err(Error::Exec(e)) if e.code.is_none() && e.status == Some(1) => return Ok(None),
        Err(e) => return Err(e),
    };
    let tree = js_trim(out.split('\n').next().unwrap_or("")).to_string();
    if !FULL_SHA.is_match(&tree) {
        return integrity("병합 결과 트리를 읽지 못했습니다.");
    }
    let commit = git.run(memo, &["commit-tree", &tree, "-p", prev, "-p", sha, "-m", message])?;
    if !FULL_SHA.is_match(&commit) {
        return integrity("병합 커밋 해시를 읽지 못했습니다.");
    }
    Ok(Some(Merge { commit, tree, parents: [prev.into(), sha.into()], sha: sha.into() }))
}

pub fn verify_chain(git: &Git, cwd: &str, base: &str, built: &[Merge]) -> Result<String, Error> {
    let mut parent = base.to_string();
    for b in built {
        let out = git.run(cwd, &["rev-list", "--parents", "-n", "1", &b.commit])?;
        let line: Vec<&str> = out.split(' ').collect();
        if line[0] != b.commit || line.len() != 3 || line[1] != parent || line[2] != b.sha || line[1] != b.parents[0] || line[2] != b.parents[1] {
            return integrity("병합 커밋 사슬이 기록과 달라 중단했습니다.");
        }
        if git.run(cwd, &["rev-parse", &format!("{}^{{tree}}", b.commit)])? != b.tree {
            return integrity("병합 커밋의 트리가 기록과 달라 중단했습니다.");
        }
        parent.clone_from(&b.commit);
    }
    Ok(parent)
}

enum Merged {
    Already(String),
    New(Merge),
    Rejected(String),
}

struct Budget {
    deadline: f64,
}
impl Budget {
    fn new(ctx: &Ctx) -> Result<Budget, Error> {
        Ok(Budget { deadline: ctx.now()? + ctx.budget_ms.unwrap_or(DEFAULT_BUDGET_MS) })
    }
    fn expired(&self, ctx: &Ctx) -> Result<bool, Error> {
        Ok(ctx.now()? >= self.deadline)
    }
    fn test_ms(&self, ctx: &Ctx) -> Result<f64, Error> {
        Ok(ctx.test_timeout_ms.unwrap_or(DEFAULT_TEST_TIMEOUT_MS).min(self.deadline - ctx.now()?).max(1.0))
    }
}

/// 이슈 하나를 prev 위에 합치고 일회용 클론에서 시험한다. 통과하지 못하면 prev는 그대로다.
fn merge_and_test(git: &Git, ctx: &Ctx, prev: &str, sha: &str, message: &str, clock: &Budget, guard: &Guard) -> Result<Merged, Error> {
    if git.is_ancestor(&ctx.memo, sha, prev)? {
        return Ok(Merged::Already(prev.into()));
    }
    let Some(built) = build_merge(git, &ctx.memo, prev, sha, message)? else { return Ok(Merged::Rejected("충돌로 합치지 못했습니다".into())) };
    if cfg!(windows) {
        let names = |out: String| out.split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect::<Vec<_>>();
        let paths = names(git.run(&ctx.memo, &["diff-tree", "-r", "-z", "--name-only", "--no-renames", prev, &built.commit])?);
        if paths.iter().any(|p| is_reserved_path(p)) {
            return Ok(Merged::Rejected("윈도우에서 만들 수 없는 경로 이름이 있습니다".into()));
        }
        // 대소문자만 다른 경로를 더하면 시험한 트리와 합쳐지는 트리가 달라진다
        let added = names(git.run(&ctx.memo, &["diff-tree", "-r", "-z", "--name-only", "--no-renames", "--diff-filter=A", prev, &built.commit])?);
        if !added.is_empty() {
            let fold = |p: &str| p.nfc().collect::<String>().to_lowercase();
            let mut seen: HashMap<String, BTreeSet<String>> = HashMap::new();
            for p in names(git.run(&ctx.memo, &["ls-tree", "-r", "-z", "--name-only", &built.commit])?) {
                seen.entry(fold(&p)).or_default().insert(p);
            }
            if added.iter().any(|p| seen.get(&fold(p)).is_some_and(|s| s.len() > 1)) {
                return Ok(Merged::Rejected("기존 경로와 대소문자만 다른 경로를 더합니다(윈도우에서 같은 파일이 됩니다)".into()));
            }
        }
    }
    let outcome = with_test_clone(git, ctx, &built.commit, |clone| {
        let (timeout, cap) = (clock.test_ms(ctx)?, ctx.output_cap.unwrap_or(DEFAULT_OUTPUT_CAP));
        match ctx.fake("runTests", json!([clone, { "timeoutMs": timeout, "maxBytes": cap }]))? {
            Some(r) => Ok(TestRun { ok: truthy(get(&r, "ok")), timed_out: truthy(get(&r, "timedOut")), over_cap: truthy(get(&r, "overCap")) }),
            None => Ok(run_node_tests(clone, timeout, cap, &ctx.env)),
        }
    });
    let run = match outcome {
        Ok(r) => r,
        Err(CloneError::Checkout) => {
            // 이 이슈 탓인지 확인한다: prev의 체크아웃이 성공할 때만 이 이슈를 거부한다
            return match with_test_clone(git, ctx, prev, |_| Ok(())) {
                Ok(()) => Ok(Merged::Rejected("이 컴퓨터에서 체크아웃할 수 없는 파일 이름이 있습니다".into())),
                Err(CloneError::Other(e)) if e.timed_out() => Err(e),
                Err(_) => harness("시험용 클론 체크아웃이 이 이슈와 무관하게 실패해 전체를 중단했습니다(기준 커밋의 파일 이름이나 디스크·권한 문제일 수 있습니다)."),
            };
        }
        Err(CloneError::Other(e)) => return Err(e),
    };
    ctx.fake("afterTest", json!([]))?;
    guard.check(git, ctx)?;
    if !run.ok {
        return Ok(Merged::Rejected(if run.timed_out { "테스트 시간 초과" } else if run.over_cap { "테스트 출력이 상한을 넘음" } else { "테스트 실패" }.into()));
    }
    Ok(Merged::New(built))
}

// ---------- local-sequential ----------

/// 통합 브랜치(없으면 main) 위에 이슈 브랜치를 차례로 합치고 시험한다. 통과분만 옮긴다.
pub fn local_enqueue(items: &[u64], ctx: &Ctx) -> Result<Vec<Value>, Error> {
    let git = ctx.session();
    verify_repo_config(&git, &ctx.memo)?;
    let integration = ctx.integration_branch()?;
    let main = git.run(&ctx.memo, &["rev-parse", "--verify", "refs/heads/main"])?;
    let old_integration = git.ref_of(&ctx.memo, &format!("refs/heads/{integration}"))?;
    let base = old_integration.clone().unwrap_or_else(|| main.clone());
    let clock = Budget::new(ctx)?;
    let guard = Guard::new(&git, ctx)?;
    let mut results = Vec::new();
    let mut built: Vec<Merge> = Vec::new();
    let mut rejected: Vec<String> = Vec::new();
    let mut resolved: Vec<(u64, Option<String>)> = Vec::new();
    for &issue in items {
        let branch = ctx.issue_branch(issue)?;
        let sha = git.ref_of(&ctx.memo, &format!("refs/heads/{branch}^{{commit}}"))?.filter(|s| FULL_SHA.is_match(s));
        resolved.push((issue, sha));
    }
    let mut tip = base.clone();
    for (issue, sha) in order_by_ancestry(&git, &ctx.memo, &resolved, |x| x.1.clone())? {
        ctx.check_stop()?;
        let mut push = |status: &str, reason: &str| results.push(json!({ "issue": issue, "status": status, "reason": reason }));
        if clock.expired(ctx)? {
            push("skipped", "전체 제한 시간 초과");
            continue;
        }
        let Some(sha) = sha else {
            push("rejected", "이슈 브랜치가 없습니다");
            continue;
        };
        if git.is_ancestor(&ctx.memo, &sha, &main)? {
            push("rejected", "이슈 브랜치에 새 커밋이 없습니다");
            rejected.push(sha);
            continue;
        }
        let mut embeds = false;
        for r in &rejected {
            if git.is_ancestor(&ctx.memo, r, &sha)? {
                embeds = true;
                break;
            }
        }
        if embeds {
            push("rejected", "앞서 반려된 이슈의 커밋을 품고 있습니다");
            rejected.push(sha);
            continue;
        }
        match merge_and_test(&git, ctx, &tip, &sha, &format!("통합: 이슈 #{issue}"), &clock, &guard)? {
            Merged::Rejected(reason) => {
                rejected.push(sha);
                results.push(json!({ "issue": issue, "status": "rejected", "reason": reason }));
            }
            Merged::Already(_) => results.push(json!({ "issue": issue, "status": "merged" })),
            Merged::New(m) => {
                tip.clone_from(&m.commit);
                built.push(m);
                results.push(json!({ "issue": issue, "status": "merged" }));
            }
        }
    }
    ctx.fake("beforeFinal", json!([]))?;
    verify_chain(&git, &ctx.memo, &base, &built)?;
    ctx.check_stop()?;
    guard.check(&git, ctx)?;
    if tip != base {
        advance_branch(&git, &ctx.memo, &integration, &tip, old_integration.as_deref(), false)?;
    }
    Ok(results)
}

/// 허용된 40자리 해시와 정확히 같은 브랜치 끝만 main에 합친다.
pub fn local_land(allowed: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let git = ctx.session();
    verify_repo_config(&git, &ctx.memo)?;
    let Some(allowed) = allowed.as_array() else { return integrity("허용 목록 모양이 올바르지 않습니다.") };
    let main_before = git.run(&ctx.memo, &["rev-parse", "--verify", "refs/heads/main"])?;
    let mut seen = HashSet::new();
    let mut checked: Vec<Value> = Vec::new();
    for a in allowed {
        let issue = safe_issue(get(a, "issue"));
        let sha = get(a, "sha").and_then(Value::as_str).filter(|s| FULL_SHA.is_match(s));
        let url_ok = get(a, "reviewUrl").and_then(Value::as_str).is_some_and(|u| REVIEW_URL.is_match(u));
        let (Some(issue), Some(sha), true, true) = (issue, sha, url_ok, get(a, "dependsOn").is_some_and(Value::is_array)) else {
            return integrity("허용 항목의 이슈 번호·해시(40자리)·리뷰어 댓글 URL 모양이 올바르지 않습니다.");
        };
        if !seen.insert(issue) {
            return integrity("허용 목록에 같은 이슈가 두 번 있습니다.");
        }
        let branch = ctx.issue_branch(issue)?;
        if git.ref_of(&ctx.memo, &format!("refs/heads/{branch}^{{commit}}"))?.as_deref() != Some(sha) {
            return integrity(format!("이슈 #{issue}의 브랜치 끝이 허용된 해시와 다릅니다. 아무것도 합치지 않았습니다."));
        }
        checked.push(a.clone());
    }
    let sha_of = |a: &Value| js_str(get(a, "sha"));
    let mut shas = HashSet::new();
    if checked.iter().any(|a| !shas.insert(sha_of(a))) {
        return integrity("두 이슈가 같은 커밋을 허용받았습니다. 아무것도 합치지 않았습니다.");
    }
    let checked = order_by_ancestry(&git, &ctx.memo, &checked, |a| Some(sha_of(a)))?;
    // 허용 범위(sha ^main)에는 병합 커밋이 없어야 하고, 합쳐지지 않는 다른 이슈 브랜치를 품고 있으면 안 된다
    let listed: HashSet<u64> = checked.iter().map(Node::issue).collect();
    let refs = git.run(&ctx.memo, &["for-each-ref", "--format=%(refname:lstrip=2) %(objectname)", &format!("refs/heads/{}/", ctx.handoff)])?;
    let others: Vec<String> = tips_in(&refs, &ctx.handoff).into_iter().filter(|(n, _)| !listed.contains(n)).map(|(_, sha)| sha).collect();
    for a in &checked {
        let (issue, sha) = (a.issue(), sha_of(a));
        let range = git.run(&ctx.memo, &["rev-list", "--parents", &sha, &format!("^{main_before}")])?;
        if range.split('\n').filter(|l| !l.is_empty()).any(|l| l.split(' ').count() > 2) {
            return integrity(format!("이슈 #{issue}의 범위에 병합 커밋이 있습니다. 아무것도 합치지 않았습니다."));
        }
        for other in &others {
            if git.is_ancestor(&ctx.memo, other, &main_before)? {
                continue;
            }
            if git.is_ancestor(&ctx.memo, other, &sha)? {
                return integrity(format!("이슈 #{issue}가 합쳐지지 않는 다른 이슈의 커밋을 품고 있습니다. 아무것도 합치지 않았습니다."));
            }
        }
    }

    let clock = Budget::new(ctx)?;
    let mut results = Vec::new();
    let mut refused: HashSet<u64> = HashSet::new();
    let mut refused_shas: Vec<String> = Vec::new();
    let mut built: Vec<Merge> = Vec::new();
    let guard = Guard::new(&git, ctx)?;
    let mut tip = main_before.clone();
    for a in &checked {
        ctx.check_stop()?;
        let (issue, sha) = (a.issue(), sha_of(a));
        let mut deny_reason = None;
        if a.depends().iter().any(|d| refused.contains(d)) {
            deny_reason = Some("의존하는 이슈가 합쳐지지 않았습니다".to_string());
        }
        if deny_reason.is_none() {
            // 선언한 의존이 없어도 합쳐지지 않은 이슈의 커밋을 품으면 합치지 않는다
            for r in &refused_shas {
                if git.is_ancestor(&ctx.memo, r, &sha)? {
                    deny_reason = Some("합쳐지지 않은 이슈의 커밋을 품고 있습니다".into());
                    break;
                }
            }
        }
        if deny_reason.is_none() && clock.expired(ctx)? {
            deny_reason = Some("전체 제한 시간 초과".into());
        }
        if deny_reason.is_none() {
            let url = js_str(get(a, "reviewUrl"));
            let message = format!("병합: 이슈 #{issue}\n\n이슈 #{issue}\n{ALLOWED_COMMIT}: {sha}\n리뷰어 댓글: {url}\n");
            match merge_and_test(&git, ctx, &tip, &sha, &message, &clock, &guard)? {
                Merged::Rejected(reason) => deny_reason = Some(reason),
                Merged::Already(commit) => results.push(json!({ "issue": issue, "status": "already", "sha": sha, "commit": commit })),
                Merged::New(m) => {
                    tip.clone_from(&m.commit);
                    results.push(json!({ "issue": issue, "status": "merged", "sha": sha, "commit": m.commit }));
                    built.push(m);
                }
            }
        }
        if let Some(reason) = deny_reason {
            refused.insert(issue);
            refused_shas.push(sha);
            results.push(json!({ "issue": issue, "status": "refused", "reason": reason }));
        }
    }
    verify_chain(&git, &ctx.memo, &main_before, &built)?;
    ctx.check_stop()?;
    guard.check(&git, ctx)?;
    if tip != main_before {
        // main이 작업 도중 움직였으면 advance_branch가 거부한다
        advance_branch(&git, &ctx.memo, "main", &tip, Some(&main_before), true)?;
    }
    let main_after = git.run(&ctx.memo, &["rev-parse", "--verify", "refs/heads/main"])?;
    Ok(json!({ "results": results, "mainBefore": main_before, "mainAfter": main_after }))
}

// ---------- github-queue ----------

pub type GhFn<'a> = &'a dyn Fn(&[&str]) -> Result<String, Error>;

fn pr_url(out: &str) -> Result<String, Error> {
    PR_URL.captures(out).map(|m| m[1].to_string()).ok_or_else(|| Error::Harness("gh pr create가 PR 주소를 돌려주지 않았습니다.".into()))
}
pub fn check_queue_repo(repo: &str) -> Result<(), Error> {
    if !REPO.is_match(repo) {
        return Err(Error::Config("github-queue 어댑터의 저장소 이름이 올바르지 않습니다.".into()));
    }
    Ok(())
}
pub fn queue_enqueue(items: &[u64], ctx: &Ctx, gh: GhFn, repo: &str) -> Result<Vec<Value>, Error> {
    let mut results = Vec::new();
    for &issue in items {
        ctx.check_stop()?;
        let head = ctx.issue_branch(issue)?;
        let base = ctx.integration_branch()?;
        let title = format!("이슈 #{issue} 통합");
        let body = format!("이슈 #{issue}");
        let url = pr_url(&gh(&["pr", "create", "--repo", repo, "--base", &base, "--head", &head, "--title", &title, "--body", &body])?)?;
        gh(&["pr", "merge", &url, "--repo", repo, "--auto", "--merge"])?;
        results.push(json!({ "issue": issue, "status": "queued", "reason": "큐에 넣음(CI 결과는 아직 없음)" }));
    }
    Ok(results)
}
pub fn queue_land(allowed: &[Value], ctx: &Ctx, gh: GhFn, repo: &str) -> Result<Value, Error> {
    let mut results = Vec::new();
    for a in allowed {
        ctx.check_stop()?;
        let sha = str_or_empty(get(a, "sha"));
        let review = str_or_empty(get(a, "reviewUrl"));
        if !FULL_SHA.is_match(&sha) || !REVIEW_URL.is_match(&review) {
            return integrity("허용 항목의 해시(40자리)나 리뷰어 댓글 URL 모양이 올바르지 않습니다.");
        }
        let issue = a.issue();
        let head = ctx.issue_branch(issue)?;
        let title = format!("병합: 이슈 #{issue}");
        let body = format!("이슈 #{issue}\n{ALLOWED_COMMIT}: {sha}\n리뷰어 댓글: {review}\n");
        let url = pr_url(&gh(&["pr", "create", "--repo", repo, "--base", "main", "--head", &head, "--title", &title, "--body", &body])?)?;
        let oid = gh(&["pr", "view", &url, "--repo", repo, "--json", "headRefOid"])
            .ok()
            .and_then(|o| serde_json::from_str::<Value>(&o).ok())
            .map(|v| js_str(v.get("headRefOid")))
            .ok_or_else(|| Error::Integrity("PR의 머리 커밋을 읽지 못했습니다.".into()))?;
        if oid != sha {
            return integrity(format!("이슈 #{issue}의 PR 머리 커밋이 허용된 해시와 다릅니다."));
        }
        gh(&["pr", "merge", &url, "--repo", repo, "--auto", "--merge", "--match-head-commit", &sha, "--subject", &title, "--body", &body])?;
        results.push(json!({ "issue": issue, "status": "queued", "sha": sha }));
    }
    Ok(json!({ "results": results }))
}

// ---------- 스크립트가 쓰는 것 ----------

fn tips_in(out: &str, handoff: &str) -> Vec<(u64, String)> {
    let re = Regex::new(&format!(r"^{}/issue-([1-9][0-9]{{0,8}}) ([0-9a-f]{{40}})$", regex::escape(handoff))).expect("regex");
    out.split('\n').filter_map(|l| re.captures(js_trim(l))).filter_map(|m| Some((m[1].parse().ok()?, m[2].to_string()))).collect()
}
/// 이 하달의 이슈 브랜치(번호순)와 끝 해시.
pub fn discover_tips(git: &Git, memo: &str, handoff: &str) -> Result<Vec<(u64, String)>, Error> {
    let out = git.run(memo, &["for-each-ref", "--format=%(refname:lstrip=2) %(objectname)", &format!("refs/heads/{handoff}/")])?;
    let mut tips = tips_in(&out, handoff);
    tips.sort_by_key(|t| t.0);
    Ok(tips)
}

re!(ISSUE_REF, r"^h([1-9][0-9]{0,8})/issue-([1-9][0-9]{0,8}) ([0-9a-f]{40})$");
/// 더 뒤 하달에 브랜치가 있는 이슈, 앞선 하달의 이슈 브랜치 끝.
pub fn other_handoffs(git: &Git, memo: &str, handoff: &str) -> Result<(HashSet<u64>, HashMap<u64, HashSet<String>>), Error> {
    let mine: u64 = handoff[1..].parse().unwrap_or(0);
    let out = git.run(memo, &["for-each-ref", "--format=%(refname:lstrip=2) %(objectname)", "refs/heads/"])?;
    let mut later = HashSet::new();
    let mut earlier: HashMap<u64, HashSet<String>> = HashMap::new();
    for line in out.split('\n') {
        let Some(m) = ISSUE_REF.captures(js_trim(line)) else { continue };
        let (Ok(h), Ok(n)) = (m[1].parse::<u64>(), m[2].parse::<u64>()) else { continue };
        if h > mine {
            later.insert(n);
        } else if h < mine {
            earlier.entry(n).or_default().insert(m[3].to_string());
        }
    }
    Ok((later, earlier))
}

re!(WORKER_BASE, r"^(h[1-9][0-9]{0,8})/issue-[1-9][0-9]{0,8}$");
/// 다른 하달의 결과 위에서 시작한 하달은 그 하달이 먼저 main에 들어가야 한다(결정 8-31). 문제가 없으면 None.
pub fn base_order_problem(git: &Git, memo: &str, run: &str, handoff: &str, tips: &[(u64, String)], ahead: &HashSet<String>) -> Result<Option<String>, Error> {
    let on_main = |sha: &str| git.is_ancestor(memo, sha, "refs/heads/main");
    let embeds = |sha: &str| -> Result<bool, Error> {
        for t in tips {
            if git.is_ancestor(memo, sha, &t.1)? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let refuse = |h: &str, n: Option<u64>| {
        let issue = n.map(|n| format!("(#{n})")).unwrap_or_default();
        format!("{handoff}은 {h}의 결과{issue} 위에서 시작했고 그 결과가 아직 main에 없습니다. {h}부터 반영하세요. 아무것도 합치지 않았습니다.")
    };
    let text = |p: String| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    let base = text(format!("{run}/handoffs/{handoff}/dispatch.json"))
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|d| d.get("base").and_then(Value::as_str).map(str::to_string))
        .filter(|b| HANDOFF.is_match(b) && b != handoff);
    if let Some(base) = base.filter(|b| !ahead.contains(b)) {
        for t in discover_tips(git, memo, &base)? {
            if !on_main(&t.1)? && embeds(&t.1)? {
                return Ok(Some(refuse(&base, Some(t.0))));
            }
        }
    }
    let log = text(format!("{run}/handoffs/{handoff}/workers.jsonl")).unwrap_or_default();
    for line in lines(&log).into_iter().filter(|l| !l.is_empty()) {
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        let base = str_or_empty(e.get("base"));
        let commit = str_or_empty(e.get("baseCommit"));
        let Some(m) = WORKER_BASE.captures(&base) else { continue };
        if e.get("event").and_then(Value::as_str) != Some("start") || &m[1] == handoff || ahead.contains(&m[1]) || !FULL_SHA.is_match(&commit) {
            continue;
        }
        if !on_main(&commit)? && embeds(&commit)? {
            return Ok(Some(refuse(&m[1], None)));
        }
    }
    Ok(None)
}

// ---------- 잠금 ----------

fn read_lock(path: &str) -> Option<Value> {
    serde_json::from_slice::<Value>(&std::fs::read(path).ok()?).ok().filter(|v| v.is_object() || v.is_array())
}
fn live_pid(v: Option<&Value>) -> bool {
    safe_issue(v.and_then(|m| m.get("pid"))).is_some_and(|p| u32::try_from(p).is_ok_and(crate::job::process_alive))
}
fn token_of(v: Option<&Value>) -> Value {
    v.and_then(|m| m.get("token")).cloned().unwrap_or(Value::Null)
}
fn busy() -> Error {
    Error::Harness("같은 하달의 다른 합치기가 진행 중입니다.".into())
}
/// link로 원자적으로 만든다. 이미 있으면 false.
fn create_exclusive(path: &str, content: &str) -> Result<bool, Error> {
    let tmp = format!("{path}.new-{}", unique());
    std::fs::write(&tmp, content)?;
    let linked = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e.into()),
    }
}
/// 토큰이 expected인 파일만 지운다: 고유 이름으로 옮긴 뒤 확인하고, 다르면 돌려놓는다.
fn remove_if_token(path: &str, expected: &Value) -> Result<(), Error> {
    let tmp = format!("{path}.away-{}", unique());
    if std::fs::rename(path, &tmp).is_err() {
        return Ok(());
    }
    if &token_of(read_lock(&tmp).as_ref()) != expected && std::fs::hard_link(&tmp, path).is_err() {
        return harness("잠금 파일 상태가 일관되지 않아 중단했습니다(옮겨 둔 파일은 지우지 않았습니다).");
    }
    let _ = std::fs::remove_file(&tmp);
    Ok(())
}
fn lock_body(token: &str) -> String {
    json!({ "pid": std::process::id(), "token": token, "createdAt": sys::iso_from_ms(sys::now_ms()) }).to_string()
}
pub fn with_mutex<T>(file: &str, f: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    let mutex = format!("{file}.mutex");
    let token = unique();
    let deadline = Instant::now() + Duration::from_millis(5000);
    loop {
        if create_exclusive(&mutex, &lock_body(&token))? {
            break;
        }
        let held = read_lock(&mutex);
        if !live_pid(held.as_ref()) {
            remove_if_token(&mutex, &token_of(held.as_ref()))?;
            continue;
        }
        if Instant::now() > deadline {
            return Err(busy());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let result = f();
    remove_if_token(&mutex, &json!(token))?;
    result
}

/// 같은 하달에서 합치기 둘이 동시에 돌지 않게 하는 잠금. 떨어질 때 푼다.
pub struct Lock {
    file: String,
    token: String,
}
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = with_mutex(&self.file, || {
            if token_of(read_lock(&self.file).as_ref()) == json!(self.token) {
                let _ = std::fs::remove_file(&self.file);
            }
            Ok(())
        });
    }
}
pub fn acquire_lock(file: &str) -> Result<Lock, Error> {
    let token = unique();
    with_mutex(file, || {
        if live_pid(read_lock(file).as_ref()) {
            return Err(busy());
        }
        let again = read_lock(file);
        if live_pid(again.as_ref()) {
            return Err(busy());
        }
        if Path::new(file).exists() {
            remove_if_token(file, &token_of(again.as_ref()))?;
        }
        if !create_exclusive(file, &lock_body(&token))? {
            return Err(busy());
        }
        Ok(())
    })?;
    Ok(Lock { file: file.into(), token })
}

/// 진입 파일에서 온 환경 변수가 있으면 그 값(빈 문자열은 없는 것).
pub fn set_of<'a>(env: &'a Env, name: &str) -> Option<&'a String> {
    env_get(env, name).filter(|v| !v.is_empty())
}
/// 첫 줄의 공백(원본의 trim과 같은 글자 집합)
pub fn is_space(c: char) -> bool {
    is_js_ws(c)
}
