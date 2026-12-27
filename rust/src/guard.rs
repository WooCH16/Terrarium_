//! harness/guard.mjs의 이식: PreToolUse 훅 진입점. 허용 → 종료 0, 거부·오류 → stderr 사유 + 종료 2(닫힌 실패).
//! 인자·환경 변수·로그 모양은 Node 판과 같다. 오류 메시지의 꼬리 부분(JSON·입출력 오류 문구)만 V8과 다를 수 있다.
use crate::jsx::*;
use crate::policy::{decide, Deps};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CACHE_MS: u128 = 10 * 60 * 1000;
const ROLES: [&str; 5] = ["operator-work", "operator-research", "operator-reflect", "worker", "advisor-escalation"];
const ROLE_ARGS: [&str; 5] = ["--role", "--handoff", "--issue", "--worktree", "--base-handoff"];

static LOOKALIKE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^-{1,2}(role|handoff|issue|worktree|base)").unwrap());
static HANDOFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h[1-9][0-9]*$").unwrap());
static ISSUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[1-9][0-9]{0,8}$").unwrap());
static ABS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([a-zA-Z]:[\\/]|/)").unwrap());
static UNC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\\/]{2}").unwrap());
static SCRIPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(mjs|js)$").unwrap());

/// `--name` 다음 값(없으면 None). 자바스크립트의 `argv.indexOf(name)` 다음 칸과 같다.
fn arg<'a>(argv: &'a [String], name: &str) -> Option<&'a str> {
    let i = argv.iter().position(|a| a == name)?;
    argv.get(i + 1).map(|s| s.as_str())
}

pub struct RoleOverride {
    pub role: String,
    pub handoff: String,
    pub base_handoff: Option<String>,
    pub issue: Option<u64>,
    pub worktree: Option<String>,
}

/// 역할 인자를 검사해 설정에 합칠 값을 만든다. 잘못되면 Err(사유). 인자가 없으면 Ok(None).
pub fn role_overrides(argv: &[String], require_role: bool) -> Result<Option<RoleOverride>, String> {
    if let Some(l) = argv.iter().find(|t| LOOKALIKE.is_match(t) && !ROLE_ARGS.contains(&t.as_str())) {
        return Err(format!("알 수 없는 역할 인자 모양({l}). --role <값>처럼 정확한 플래그와 별도 값으로만 준다"));
    }
    if let Some(d) = ROLE_ARGS.iter().find(|n| argv.iter().filter(|t| t == n).count() > 1) {
        return Err(format!("{d} 인자가 두 번 이상 있다"));
    }
    let given = ROLE_ARGS.iter().any(|n| argv.iter().any(|t| t == n));
    if !given {
        if require_role {
            return Err("HARNESS_REQUIRE_ROLE=1인 세션에 --role 인자가 없어 코디네이터로 열 수 없다".to_string());
        }
        return Ok(None);
    }
    let has = |n: &str| argv.iter().any(|t| t == n);
    let role = arg(argv, "--role");
    let handoff = arg(argv, "--handoff");
    let issue = arg(argv, "--issue");
    let worktree = arg(argv, "--worktree");
    let base_handoff = arg(argv, "--base-handoff");
    let Some(role) = role.filter(|_| has("--role")) else {
        return Err("--role 없이 --handoff·--issue·--worktree만 줄 수 없고, --role에는 값이 필요하다".to_string());
    };
    if !ROLES.contains(&role) {
        return Err(format!("알 수 없는 --role 값({role})"));
    }
    let Some(handoff) = handoff.filter(|h| HANDOFF.is_match(h)) else {
        return Err("--handoff가 없거나 h<번호> 모양이 아니다".to_string());
    };
    if has("--issue") && !issue.map(|i| ISSUE.is_match(i)).unwrap_or(false) {
        return Err("--issue는 양의 정수여야 한다".to_string());
    }
    if role == "operator-research" && issue.is_none() {
        return Err("operator-research에는 --issue(조사 이슈 번호)가 필요하다".to_string());
    }
    if role == "advisor-escalation" && issue.is_none() {
        return Err("advisor-escalation에는 --issue(질문이 걸린 이슈 번호)가 필요하다".to_string());
    }
    if has("--worktree") && !worktree.map(|w| ABS.is_match(w) && !UNC.is_match(w)).unwrap_or(false) {
        return Err("--worktree는 절대 경로여야 한다".to_string());
    }
    if role == "worker" && worktree.is_none() {
        return Err("worker에는 --worktree(절대 경로)가 필요하다".to_string());
    }
    if has("--base-handoff") && !(role == "operator-work" && base_handoff.map(|b| HANDOFF.is_match(b) && b != handoff).unwrap_or(false)) {
        return Err("--base-handoff는 operator-work에만, 자기 하달이 아닌 h<번호>로 준다".to_string());
    }
    Ok(Some(RoleOverride {
        role: role.to_string(),
        handoff: handoff.to_string(),
        base_handoff: base_handoff.map(|s| s.to_string()),
        issue: issue.map(|i| i.parse::<u64>().unwrap_or(0)),
        worktree: worktree.map(|s| s.to_string()),
    }))
}

/// 설정 파일 내용에 역할 인자를 합친 설정. 인자가 주어지면 설정 파일 안의 role·handoff·issue·worktree·baseHandoff는 쓰지 않는다(인자만 믿는다).
pub fn merge_config(file_config: &Value, o: &RoleOverride) -> Value {
    let mut m = file_config.as_object().cloned().unwrap_or_default();
    for k in ["role", "handoff", "issue", "worktree", "baseHandoff"] {
        m.remove(k);
    }
    m.insert("role".into(), Value::String(o.role.clone()));
    m.insert("handoff".into(), Value::String(o.handoff.clone()));
    if let Some(b) = &o.base_handoff {
        m.insert("baseHandoff".into(), Value::String(b.clone()));
    }
    if let Some(i) = o.issue {
        m.insert("issue".into(), json!(i));
    }
    if let Some(w) = &o.worktree {
        m.insert("worktree".into(), Value::String(w.clone()));
    }
    Value::Object(m)
}
// ---- Windows 경로(path.win32.resolve의 필요한 부분) ----
fn win_resolve(p: &str) -> (String, Vec<String>) {
    let s = p.replace('/', "\\");
    let cwd = std::env::current_dir().map(|c| c.to_string_lossy().replace('/', "\\")).unwrap_or_else(|_| "C:\\".to_string());
    let (croot, crest) = split_root(&cwd);
    let (root, rest) = split_root(&s);
    // 상대 경로·드라이브 상대·드라이브 없는 루트는 현재 폴더(드라이브)를 기준으로 푼다
    let (root, path) = if root.is_empty() {
        (croot, format!("{crest}\\{rest}"))
    } else if root == "\\" {
        (croot, rest)
    } else if root.len() == 2 && root.ends_with(':') {
        if croot.to_lowercase().starts_with(&root.to_lowercase()) { (croot, format!("{crest}\\{rest}")) } else { (format!("{root}\\"), rest) }
    } else {
        (root, rest)
    };
    let mut segs: Vec<String> = Vec::new();
    for seg in path.split('\\') {
        match seg {
            "" | "." => {}
            ".." => {
                segs.pop();
            }
            other => segs.push(other.to_string()),
        }
    }
    (root, segs)
}
/// (루트, 나머지). 루트는 `C:\`, `\\server\share\`, `\`(드라이브 없음), `C:`(드라이브 상대), 빈 문자열.
fn split_root(s: &str) -> (String, String) {
    let b: Vec<char> = s.chars().collect();
    if b.len() >= 2 && b[1] == ':' && b[0].is_ascii_alphabetic() {
        if b.len() >= 3 && b[2] == '\\' {
            return (format!("{}:\\", b[0]), b[3..].iter().collect());
        }
        return (format!("{}:", b[0]), b[2..].iter().collect());
    }
    if s.starts_with("\\\\") {
        let parts: Vec<&str> = s[2..].splitn(3, '\\').collect();
        if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
            let rest = parts.get(2).copied().unwrap_or("");
            return (format!("\\\\{}\\{}\\", parts[0], parts[1]), rest.to_string());
        }
    }
    if s.starts_with('\\') {
        return ("\\".to_string(), s[1..].to_string());
    }
    (String::new(), s.to_string())
}

fn join_resolved(root: &str, segs: &[String]) -> String {
    format!("{root}{}", segs.join("\\"))
}

/// path.win32.resolve(p)
pub fn resolve(p: &str) -> String {
    let (root, segs) = win_resolve(p);
    join_resolved(&root, &segs)
}
/// path.win32.resolve(base, p)
pub fn resolve_from(base: &str, p: &str) -> String {
    let s = p.replace('/', "\\");
    let (root, rest) = split_root(&s);
    let (broot, _) = win_resolve(base);
    if root.is_empty() {
        return resolve(&format!("{}\\{s}", resolve(base)));
    }
    if root == "\\" {
        return resolve(&format!("{broot}{rest}"));
    }
    if root.len() == 2 && root.ends_with(':') && broot.to_lowercase().starts_with(&root.to_lowercase()) {
        return resolve(&format!("{}\\{rest}", resolve(base)));
    }
    resolve(&s)
}
/// path.win32.relative(from, to): 드라이브가 다르면 to의 절대 경로.
pub fn relative(from: &str, to: &str) -> String {
    let (froot, fsegs) = win_resolve(from);
    let (troot, tsegs) = win_resolve(to);
    if froot.to_lowercase() != troot.to_lowercase() {
        return join_resolved(&troot, &tsegs);
    }
    let common = fsegs.iter().zip(&tsegs).take_while(|(a, b)| a.to_lowercase() == b.to_lowercase()).count();
    let mut out: Vec<String> = vec!["..".to_string(); fsegs.len() - common];
    out.extend_from_slice(&tsegs[common..]);
    out.join("\\")
}
/// (상위 폴더, 마지막 이름). 루트면 None.
pub fn split_parent(p: &str) -> Option<(String, String)> {
    let (root, mut segs) = win_resolve(p);
    let name = segs.pop()?;
    Some((join_resolved(&root, &segs), name))
}
/// path.win32.isAbsolute
pub fn is_rooted(p: &str) -> bool {
    let b = p.as_bytes();
    matches!(b.first(), Some(b'\\' | b'/')) || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/'))
}

fn strip_verbatim(p: PathBuf) -> String {
    let s = p.to_string_lossy().to_string();
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{r}")
    } else if let Some(r) = s.strip_prefix(r"\\?\") {
        r.to_string()
    } else {
        s
    }
}

/// 아직 없는 파일이면 가장 깊은 기존 상위 폴더를 실제 경로로 풀고 나머지를 붙인다(링크·정션 우회 방지). guard.mjs의 realpath와 같다.
pub fn realpath(p: &str) -> String {
    let (root, mut segs) = win_resolve(p);
    let mut rest: Vec<String> = Vec::new();
    loop {
        let cur = join_resolved(&root, &segs);
        if Path::new(&cur).exists() {
            let real = std::fs::canonicalize(&cur).map(strip_verbatim).unwrap_or(cur);
            let mut out = real.trim_end_matches('\\').to_string();
            if out.len() == 2 && out.ends_with(':') {
                out.push('\\');
            }
            for r in rest {
                if !out.ends_with('\\') {
                    out.push('\\');
                }
                out.push_str(&r);
            }
            return out;
        }
        match segs.pop() {
            None => return p.to_string(),
            Some(last) => rest.insert(0, last),
        }
    }
}

pub struct RealDeps<'a> {
    pub config: &'a Value,
    pub visibility_stub: Option<String>,
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// `new Date().toISOString()`
pub fn iso_now() -> String {
    let ms = now_ms() as i64;
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3_600_000, rem % 3_600_000 / 60_000, rem % 60_000 / 1000, rem % 1000)
}

fn run_gh(repo: &str) -> Result<String, String> {
    let custom = std::env::var("HARNESS_GH_BIN").ok().filter(|s| !s.is_empty());
    let gh_args = ["repo", "view", repo, "--json", "visibility", "-q", ".visibility"];
    let timeout_ms = std::env::var("HARNESS_GH_TIMEOUT_MS").ok().and_then(|s| s.trim().parse::<f64>().ok()).filter(|n| *n > 0.0).unwrap_or(30000.0);
    let script = custom.as_deref().map(|c| SCRIPT.is_match(c)).unwrap_or(false);
    let mut cmd = match (&custom, script) {
        (Some(c), true) => {
            let mut c2 = std::process::Command::new("node");
            c2.arg(c);
            c2
        }
        (Some(c), false) => std::process::Command::new(c),
        (None, _) => std::process::Command::new("gh"),
    };
    cmd.args(gh_args);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::inherit());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| format!("spawnSync gh {e}"))?;
    let mut stdout = child.stdout.take().ok_or_else(|| "stdout 없음".to_string())?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if start.elapsed() >= Duration::from_millis(timeout_ms as u64) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("spawnSync gh ETIMEDOUT".to_string());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(format!("spawnSync gh {e}")),
        }
    };
    let out = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("Command failed: gh repo view (종료 {})", status.code().map(|c| c.to_string()).unwrap_or_else(|| "신호".to_string())));
    }
    Ok(String::from_utf8_lossy(&out).trim_matches(is_js_ws).to_string())
}

impl Deps for RealDeps<'_> {
    fn has_visibility(&self) -> bool {
        true
    }
    fn has_read_file(&self) -> bool {
        true
    }
    fn has_realpath(&self) -> bool {
        true
    }
    fn visibility(&self, repo: &Value) -> Result<Option<Value>, String> {
        if truthy(get(self.config, "visibilityOverride")) {
            return Ok(get(self.config, "visibilityOverride").cloned());
        }
        if let Some(stub) = self.visibility_stub.as_ref().filter(|s| !s.is_empty()) {
            return Ok(Some(Value::String(stub.clone())));
        }
        let repo_s = js_str(Some(repo));
        let cache_file = format!("{}/.visibility-cache.json", cs_dir(self.config));
        if let Ok(text) = std::fs::read_to_string(&cache_file) {
            if let Ok(c) = serde_json::from_str::<Value>(&text) {
                let fresh = get(&c, "at").and_then(|a| a.as_f64()).map(|at| (now_ms() as f64) - at < CACHE_MS as f64).unwrap_or(false);
                if eq_str(get(&c, "repo"), &repo_s) && fresh {
                    return Ok(get(&c, "visibility").cloned());
                }
            }
        }
        let out = run_gh(&repo_s)?;
        let rec = json!({ "repo": repo_s, "visibility": out, "at": now_ms() as u64 });
        std::fs::write(&cache_file, rec.to_string()).map_err(|e| format!("EACCES: {e}"))?;
        Ok(Some(Value::String(out)))
    }
    fn read_file(&self, path: &Value) -> Result<Option<Value>, String> {
        let p = js_str(Some(path));
        let bytes = std::fs::read(&p).map_err(|e| format!("ENOENT: {e}, open '{p}'"))?;
        Ok(Some(Value::String(String::from_utf8_lossy(&bytes).to_string())))
    }
    fn realpath(&self, path: &Value) -> Result<Option<Value>, String> {
        Ok(Some(Value::String(realpath(&js_str(Some(path))))))
    }
}

fn log_path(run_dir: &str, parts: &[&str]) -> String {
    let tail = parts.join("/");
    if run_dir.is_empty() { tail } else { format!("{}/{tail}", run_dir.replace('\\', "/").trim_end_matches('/')) }
}

fn cs_dir(config: &Value) -> String {
    js_str(get(config, "runDir")).replace('\\', "/")
}

fn write_log(file: &str, input: &Value, allow: bool, reason: &str) {
    let ti = get(input, "tool_input");
    let pick = ti.and_then(|t| get(t, "command").filter(|v| !v.is_null()).or_else(|| get(t, "file_path").filter(|v| !v.is_null())).or_else(|| get(t, "description")));
    let summary = utf16_prefix(&str_or_empty(pick), 200);
    let mut rec = Map::new();
    rec.insert("time".into(), Value::String(iso_now()));
    rec.insert("agent_type".into(), get(input, "agent_type").filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null));
    if let Some(t) = get(input, "tool_name") {
        rec.insert("tool_name".into(), t.clone());
    }
    // Pi로 도는 세션의 모델(관제탑의 이름표)
    if let Some(m) = get(input, "terrarium_model").filter(|m| m.is_string()) {
        rec.insert("model".into(), m.clone());
    }
    rec.insert("allow".into(), Value::Bool(allow));
    rec.insert("reason".into(), Value::String(reason.to_string()));
    rec.insert("summary".into(), Value::String(summary));
    let line = format!("{}\n", Value::Object(rec));
    let _ = (|| -> std::io::Result<()> {
        if let Some(dir) = Path::new(file).parent() {
            std::fs::create_dir_all(dir)?;
        }
        use std::io::Write;
        std::fs::OpenOptions::new().create(true).append(true).open(file)?.write_all(line.as_bytes())
    })();
}

pub struct Outcome {
    pub code: i32,
    pub stderr: String,
}

fn denied(reason: &str) -> Outcome {
    Outcome { code: 2, stderr: format!("[하네스 가드] 거부: {reason}\n") }
}

/// 훅 한 번. 입력은 표준입력 본문, 반환은 종료 코드와 stderr.
pub fn run(argv: &[String], stdin_text: &str, require_role_env: bool) -> Outcome {
    let blocked = |msg: String, log: Option<&str>, input: Option<&Value>| -> Outcome {
        let reason = format!("가드 오류로 막음: {msg}");
        if let Some(l) = log {
            write_log(l, input.unwrap_or(&json!({ "tool_name": null })), false, &reason);
        }
        denied(&reason)
    };
    let Some(cfg_path) = arg(argv, "--config") else {
        return blocked("The \"path\" argument must be of type string or an instance of Buffer or URL. Received undefined".into(), None, None);
    };
    let cfg_text = match std::fs::read(cfg_path) {
        Ok(b) => String::from_utf8_lossy(&b).to_string(),
        Err(e) => return blocked(format!("ENOENT: {e}, open '{cfg_path}'"), None, None),
    };
    let file_config: Value = match serde_json::from_str(&cfg_text) {
        Ok(v) => v,
        Err(e) => return blocked(e.to_string(), None, None),
    };
    let run_dir: Option<String> = match get(&file_config, "runDir") {
        Some(Value::String(r)) => Some(r.clone()),
        _ => None,
    };
    let default_log: Option<String> = run_dir.as_ref().map(|r| log_path(r, &["guard.log"]));
    // 입력을 읽다 난 오류는 runDir이 비어 있지 않을 때만 기록한다(Node 판과 같다)
    let error_log: Option<String> = run_dir.as_ref().filter(|r| !r.is_empty()).map(|r| log_path(r, &["guard.log"]));
    let input: Value = match serde_json::from_str(stdin_text) {
        Ok(v) => v,
        Err(e) => return blocked(e.to_string(), error_log.as_deref(), None),
    };
    let ov = role_overrides(argv, require_role_env);
    // 자바스크립트는 역할 인자를 본 직후 `join(runDir, 'guard.log')`를 계산하므로 runDir이 문자열이 아니면 여기서 던져 막는다
    let Some(default_log) = default_log else {
        return blocked("The \"path\" argument must be of type string. Received undefined".into(), error_log.as_deref(), Some(&input));
    };
    let ov = match ov {
        Ok(o) => o,
        Err(e) => {
            write_log(&default_log, &input, false, &e);
            return denied(&e);
        }
    };
    let mut config: Value = match &ov {
        None => file_config.clone(),
        Some(o) => merge_config(&file_config, o),
    };
    // 외부 회사의 모델이 도는 세션(ADR 0023): 읽기도 정해진 폴더 안만. 인자만 믿는다
    if let Some(c) = config.as_object_mut() {
        c.remove("confined");
        if argv.iter().any(|a| a == "--confined") {
            c.insert("confined".into(), json!(true));
        }
    }
    let deps = RealDeps { config: &config, visibility_stub: arg(argv, "--visibility-stub").map(|s| s.to_string()) };
    let result = if input.is_null() {
        Err("Cannot read properties of null (reading 'tool_name')".to_string())
    } else {
        decide(&input, &config, &deps)
    };
    let (allow, reason) = match result {
        Ok(d) => (d.allow, d.reason),
        Err(e) => (false, format!("판정 중 오류: {e}")),
    };
    let log_file = match &ov {
        Some(o) => log_path(&run_dir.clone().unwrap_or_default(), &["logs", &o.handoff, "guard.log"]),
        None => default_log.clone(),
    };
    if !input.is_null() {
        write_log(&log_file, &input, allow, &reason);
    }
    if allow {
        Outcome { code: 0, stderr: String::new() }
    } else {
        denied(&reason)
    }
}

pub fn main_entry() -> ! {
    main_with(std::env::args().skip(1).collect())
}

/// 인자를 받아 훅 한 번을 돌리고 끝낸다. 하네스 실행 파일의 `guard` 명령(harness/guard.mjs가 넘긴다)도 여기로 온다.
pub fn main_with(argv: Vec<String>) -> ! {
    let require = std::env::var("HARNESS_REQUIRE_ROLE").map(|v| v == "1").unwrap_or(false);
    let code = std::panic::catch_unwind(|| {
        let mut buf = Vec::new();
        let read_ok = std::io::stdin().read_to_end(&mut buf).is_ok();
        let text = String::from_utf8_lossy(&buf).to_string();
        if !read_ok {
            return Outcome { code: 2, stderr: "[하네스 가드] 거부: 가드 오류로 막음: 입력을 읽을 수 없다\n".to_string() };
        }
        run(&argv, &text, require)
    })
    .unwrap_or_else(|_| Outcome { code: 2, stderr: "[하네스 가드] 거부: 가드 오류로 막음: 내부 오류(panic)\n".to_string() });
    if !code.stderr.is_empty() {
        use std::io::Write;
        let _ = std::io::stderr().write_all(code.stderr.as_bytes());
    }
    std::process::exit(code.code)
}
