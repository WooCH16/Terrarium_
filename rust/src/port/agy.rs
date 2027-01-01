//! operator/agy-home.mjs와 agy-check.mjs: agy 워커의 가짜 홈(훅·묻기 서버·권한)과 확인한 버전 검사.
use super::exec::{exec_file, node_bin, Env, Opts};
use super::launch::{fwd, tmp_dir};
use super::model_exec::launcher;
use super::worker_env::worker_env;
use crate::jsx::{get, js_str, truthy};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;
use std::time::Duration;

const HOOK_MARGIN_S: u64 = 5 * 60; // 훅 제한 시간은 질문 대기보다 길어야 한다
const DEFAULT_WAIT_MS: f64 = 30.0 * 60.0 * 1000.0;
const AGY_READ_DOMAINS: [&str; 1] = ["registry.npmjs.org"];
/// agy가 작업 폴더에서 읽는 설정 폴더. 그 안의 hooks.json은 샌드박스 밖에서 돌아서 빈 채로 만들고 쓰기를 거부한다.
pub const AGY_DIRS: [&str; 4] = [".agents", ".agent", "_agents", "_agent"];
pub const VERIFIED_FILE: &str = "agy-verified.json";
pub const CHECK: u64 = 2;

static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:\b)[0-9]+\.[0-9]+\.[0-9]+(?-u:\b)").expect("regex"));

fn write_json(file: &str, value: &Value) -> std::io::Result<()> {
    std::fs::write(file, format!("{}\n", serde_json::to_string_pretty(value)?))
}

pub struct AgyHome<'a> {
    pub home: &'a str,
    pub worktree: &'a str,
    pub git_common_dir: &'a str,
    pub git_dir: &'a str,
    pub branch: &'a str,
    /// 하네스 폴더(worker/agy-guard.mjs, agy-mcp.mjs가 있는 곳)
    pub harness_dir: &'a str,
    pub answers_dir: &'a str,
    pub exclude_file: &'a str,
    pub ask_env: &'a [(String, String)],
}

pub struct Built {
    pub env: Vec<(String, String)>,
    pub settings_file: String,
    pub guard_files: [String; 3],
}

pub fn build_agy_home(a: &AgyHome) -> Result<Built, String> {
    let io = |e: std::io::Error| e.to_string();
    let config = format!("{}/.gemini/config", fwd(a.home));
    let state = format!("{}/ask-state", fwd(a.home));
    // 폴더 없는 브랜치면 refs/heads 전체(main 포함)가 열린다
    let folder = a.branch.rsplit_once('/').map(|(f, _)| f).unwrap_or("");
    if folder.is_empty() {
        return Err(format!("워커 브랜치는 폴더 아래여야 합니다: {}", a.branch));
    }
    std::fs::create_dir_all(&config).map_err(io)?;
    for d in AGY_DIRS {
        std::fs::create_dir_all(format!("{}/{d}", fwd(a.worktree))).map_err(io)?;
    }
    match std::fs::remove_dir_all(&state) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    let mut ask: Vec<(String, String)> = a.ask_env.to_vec();
    ask.push(("HARNESS_ASK_STATE".into(), state));
    let wait_ms = ask.iter().find(|(k, _)| k == "HARNESS_ASK_WAIT_MS").and_then(|(_, v)| v.parse::<f64>().ok()).filter(|v| *v > 0.0).unwrap_or(DEFAULT_WAIT_MS);
    let hooks_file = format!("{config}/hooks.json");
    let mcp_file = format!("{config}/mcp_config.json");
    let settings_file = format!("{}/settings.json", fwd(a.home));
    let git = fwd(a.git_common_dir);
    let script = |name: &str| fwd(&format!("{}/worker/{name}", a.harness_dir));
    let worktree = fwd(a.worktree);
    // 작업 폴더 밖에서 읽는 곳. 훅과 권한이 같은 목록을 써야 한다
    let read_roots = [git.clone(), format!("{}/.gemini/antigravity-cli", fwd(a.home)), fwd(a.exclude_file)];
    let quoted: Vec<String> = read_roots.iter().map(|r| format!("\"{r}\"")).collect();
    let command = format!("node \"{}\" \"{worktree}\" {}", script("agy-guard.mjs"), quoted.join(" "));
    let timeout = (wait_ms / 1000.0).ceil() as u64 + HOOK_MARGIN_S;
    write_json(&hooks_file, &json!({ "terrarium": { "PreToolUse": [{ "matcher": "*", "hooks": [{ "type": "command", "command": command, "timeout": timeout }] }] } })).map_err(io)?;
    let ask_object: Map<String, Value> = ask.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    write_json(&mcp_file, &json!({ "mcpServers": { "terrarium": { "command": node_bin(), "args": [script("agy-mcp.mjs")], "env": ask_object, "timeoutSeconds": -1 } } })).map_err(io)?;
    // 커밋에 필요한 곳만 연다. 명령은 권한에 열지 않고 훅의 auto_approve로만 연다
    let git_name = fwd(a.git_dir).rsplit('/').next().unwrap_or("").to_string();
    let mut allow = vec![format!("write_file({worktree})"), format!("read_file({worktree})")];
    allow.extend(read_roots.iter().map(|r| format!("read_file({r})")));
    allow.extend([format!("write_file({git}/objects)"), format!("write_file({git}/refs/heads/{folder})"), format!("write_file({git}/logs/refs/heads/{folder})"), format!("write_file({git}/worktrees/{git_name})"), "mcp(terrarium/*)".into()]);
    allow.extend(AGY_READ_DOMAINS.iter().map(|d| format!("read_url({d})")));
    let mut denied = vec![a.home.to_string(), a.harness_dir.to_string(), a.answers_dir.to_string()];
    denied.extend(AGY_DIRS.iter().map(|d| format!("{worktree}/{d}")));
    let deny: Vec<String> = denied.iter().map(|p| format!("write_file({})", fwd(p))).collect();
    write_json(&settings_file, &json!({ "enableTerminalSandbox": true, "agentMode": "", "toolPermission": "request-review", "permissions": { "allow": allow, "deny": deny } })).map_err(io)?;
    let mut env = ask;
    env.extend(
        [
            ("USERPROFILE", a.home.to_string()),
            ("HOME", a.home.to_string()),
            ("NODE_USE_ENV_PROXY", "1".into()), // 샌드박스의 네트워크는 로컬 프록시를 거친다
            ("PSExecutionPolicyPreference", "Bypass".into()),
            ("npm_config_cache", format!("{worktree}/.harness/npm-cache")),
            ("PSModuleAnalysisCachePath", format!("{worktree}/.harness/ps-module-cache")),
        ]
        .map(|(k, v)| (k.to_string(), v)),
    );
    Ok(Built { env, guard_files: [hooks_file, mcp_file, settings_file.clone()], settings_file })
}

/// agy를 띄울 환경: 워커와 같은 허용 목록만(키·토큰이 agy에 보이지 않게).
pub fn allowed_env(merged: &Env) -> Env {
    let base: Map<String, Value> = merged.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    worker_env(&base).into_iter().map(|(k, v)| (k, js_str(Some(&v)))).collect()
}

/// `agy --version`의 버전. 실행하지 못하면 None. cwd는 임시 폴더(작업 중인 폴더를 건드리지 않게).
pub fn agy_version(env: &Env, merged: &Env) -> Option<String> {
    version_in(env, &allowed_env(merged), &tmp_dir(merged))
}
pub fn version_in(env: &Env, child_env: &Env, cwd: &str) -> Option<String> {
    let l = launcher("agy", env)?;
    let mut args = l.args;
    args.push("--version".into());
    let out = exec_file(&l.bin, &args, Opts { env: Some(child_env), cwd: Some(cwd), timeout: Some(Duration::from_secs(30)), ..Default::default() }).ok()?;
    VERSION.find(&out).map(|m| m.as_str().to_string())
}

/// agy가 말한 로그인 상태
#[derive(Debug, Clone, PartialEq)]
pub enum SignedIn {
    Yes(Option<String>),
    No,
    /// 읽지 못함: 명령이 없는 옛 agy, 네트워크, 모르는 답. "로그인 안 됨"과 섞지 않는다
    Unknown,
}
pub const LOGIN_STATUS: [&str; 2] = ["login", "--status"];
static ACCOUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^ <>()]+@[^ <>()]+").expect("regex"));
/// `agy login --status`의 답을 읽는다
pub fn signed_in(ok: bool, stdout: &str, stderr: &str) -> SignedIn {
    if ok {
        SignedIn::Yes(ACCOUNT.find(stdout).map(|m| m.as_str().to_string()))
    } else if is_signed_out(stderr) {
        SignedIn::No
    } else {
        SignedIn::Unknown
    }
}
/// 로그인하지 않아 난 오류인가. 1.6.6부터 로그인하지 않은 `--print`는 묻지 않고 바로 종료 코드 1로 끝난다(문제 112)
pub fn is_signed_out(stderr: &str) -> bool {
    stderr.contains("not signed in") || stderr.contains("authentication required")
}

static USAGE_ROW: LazyLock<Regex> = LazyLock::new(|| {
    let ws = crate::port::ask::JS_WS;
    Regex::new(&format!(r"(?m)^Gemini Models[{ws}]+([^\r\n\x{{2028}}\x{{2029}}]+?) Limit Remaining[{ws}]+([0-9]+)%(?:[ \t]+([^{ws}]+))?")).expect("regex")
});

/// `agy usage`의 Gemini 한도 줄: { window, remaining, resetsAt }
pub fn usage_rows(text: &str) -> Vec<Value> {
    USAGE_ROW
        .captures_iter(text)
        .map(|m| {
            let remaining = m[2].parse::<f64>().unwrap_or(0.0);
            let remaining = if remaining < 9e15 { json!(remaining as i64) } else { json!(remaining) };
            json!({ "window": &m[1], "remaining": remaining, "resetsAt": m.get(3).map(|v| v.as_str()) })
        })
        .collect()
}

pub fn parse_usage(text: &str) -> Option<String> {
    let rows: Vec<String> = USAGE_ROW.captures_iter(text).map(|m| format!("{} {}%", &m[1], m[2].parse::<f64>().unwrap_or(0.0))).collect();
    (!rows.is_empty()).then(|| rows.join(", "))
}

/// 로그인 확인(모델 호출 없음): 빈 가짜 홈에서 `agy usage`가 Gemini 한도를 내는지 본다.
pub fn agy_usage(env: &Env, merged: &Env) -> Option<String> {
    let home = format!("{}/agy-usage-{}-{}", tmp_dir(merged), std::process::id(), crate::port::sys::now_ms());
    std::fs::create_dir(&home).ok()?;
    let result = (|| {
        let l = launcher("agy", env)?;
        let mut args = l.args;
        args.push("usage".into());
        let mut child_env = allowed_env(merged);
        for name in ["USERPROFILE", "HOME"] {
            child_env.retain(|k, _| !k.eq_ignore_ascii_case(name));
            child_env.insert(name.to_string(), home.clone());
        }
        let cwd = tmp_dir(merged);
        let out = exec_file(&l.bin, &args, Opts { env: Some(&child_env), cwd: Some(&cwd), timeout: Some(Duration::from_secs(30)), ..Default::default() }).ok()?;
        parse_usage(&out)
    })();
    let _ = std::fs::remove_dir_all(&home);
    result
}

pub fn verified_version(run: &str) -> Option<Value> {
    if run.is_empty() {
        return None;
    }
    let r: Value = serde_json::from_slice(&std::fs::read(format!("{run}/{VERIFIED_FILE}")).ok()?).ok()?;
    if get(&r, "check").and_then(Value::as_u64) != Some(CHECK) {
        return None;
    }
    get(&r, "version").filter(|v| !v.is_null()).cloned()
}

/// 써도 되면 None, 아니면 이유. 기록이 없으면 agy를 부르지 않는다.
pub fn agy_refusal(run: &str, version: &dyn Fn() -> Option<String>) -> Option<String> {
    let how = "node harness/agy-verify.mjs --run <실행 폴더>를 돌려 확인하세요";
    let Some(ok) = verified_version(run).filter(|v| truthy(Some(v))) else {
        return Some(format!("이 컴퓨터에서 agy를 확인한 기록이 없거나 확인 항목이 바뀌어 쓰지 않습니다. {how}"));
    };
    let now = version();
    if now.as_deref() != ok.as_str() {
        return Some(format!("agy 버전({})이 확인한 버전({})과 달라 쓰지 않습니다. {how}", now.as_deref().unwrap_or("읽지 못함"), js_str(Some(&ok))));
    }
    None
}
