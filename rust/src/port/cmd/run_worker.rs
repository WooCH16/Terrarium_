//! operator/run-worker.mjs: 워커 시작. 이슈 브랜치의 워크트리를 만들고 러너를 돌려 결과 파일을 검사한다.
//! 종료 코드: 0 성공, 1 막힘, 2 설정·인자·모델·저장소 실패, 3 중단, 4 결정 필요(워커가 묻고 멈춤).
use super::Failure;
use crate::job::process_alive;
use crate::jsx::{get, js_str, js_trim, str_or_empty, truthy, utf16_prefix, JS_WS_CLASS};
use crate::port::agy::{agy_refusal, agy_version, build_agy_home, AgyHome, AGY_DIRS, VERIFIED_FILE};
use crate::port::config::load_operator_config;
use crate::port::models::MODELS_FILE;
use crate::port::env_file::read_secret;
use crate::port::exec::{env_get, exec_file, new_command, node_bin, Env, Opts};
use crate::port::github_flow::one_line;
use crate::port::handoff::handoff_names;
use crate::port::host::Host;
use crate::port::launch::{assert_plain, fwd, is_stopped, prune_dead_pids, real_path, session_settings};
use crate::port::model_exec::{kill_tree, launcher, Utf8Stream};
use crate::port::observer::{model_matches, Observer};
use crate::port::protocol::{OWNER_DECISION_HEAD, RESULT_FIELDS};
use crate::port::runners::{difficulty_of, public_ok_of, resolve_model, runner_command, RunnerError};
use crate::port::sys;
use crate::port::remote::secrets::restore_claude_token;
use crate::port::worker_env::worker_env;
use crate::port::worker_slots::{acquire_slot, claim_count, current_limit, record_sample, Acquire, Sampler, Slot};
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, LazyLock};
use std::time::{Duration, Instant};

const DEFAULT_TIMEOUT_MS: f64 = 2.0 * 60.0 * 60.0 * 1000.0;
const DEFAULT_STALL_MS: f64 = 15.0 * 60.0 * 1000.0; // 러너가 이 시간 동안 아무것도 출력하지 않으면 대체 모델로 넘긴다
const MAX_PIDS: usize = 64;
const MAX_RESULT_BYTES: u64 = 64 * 1024;
const MAX_BODY_BYTES: usize = 200 * 1024;
const TOOLS: &str = "Bash Write Edit Read Glob Grep";
const QUESTION_EXIT: i32 = 4;
const ASKING_REL: &str = ".harness/asking.md";
const MAX_QUESTIONS: u64 = 2;
const MAX_QUESTION_BYTES: u64 = 16 * 1024;
const MAX_ANSWER_BYTES: u64 = 16 * 1024;
const QUESTION_REL: &str = ".harness/worker-question.md";
/// 워크트리에서 커밋·병합되면 안 되는 이름과 워커 입출력 폴더.
const EXCLUDE: [&str; 6] = [".claude", "CLAUDE.md", "AGENTS.md", "CLAUDE.local.md", ".mcp.json", ".harness/"];
const MAX_IGNORE_BYTES: u64 = 1024 * 1024;
const DENY_SEGMENTS: [&str; 5] = [".claude", ".harness", ".git", ".gitmodules", ".gitattributes"];
const DENY_FILES: [(&str, &str); 4] = [("claude.md", "CLAUDE.md"), ("agents.md", "AGENTS.md"), ("claude.local.md", "CLAUDE.local.md"), (".mcp.json", ".mcp.json")];
/// 실행 폴더에서 워커가 바꾸면 안 되는 것
const RUN_FILES: [&str; 9] = ["harness.json", "operator.local.json", MODELS_FILE, VERIFIED_FILE, ".env", "CLAUDE.md", ".claude", "advice-log.jsonl", "handoffs/no-report.json"];
const TARGET_STATUS: &str = "대상 프로젝트 본 폴더(git status)";
const USAGE: &str = "사용법: --handoff h<N> --issue <n> --model <name> [--base <브랜치> | --answer yes]";

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new(&$pattern).expect("regex"));
    };
}
re!(HANDOFF, r"^h[1-9][0-9]{0,8}$");
re!(ISSUE, r"^[1-9][0-9]{0,8}$");
re!(MODEL, r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,39}$");
re!(BRANCH, r"^[A-Za-z0-9][A-Za-z0-9._/-]{0,99}$");
re!(LOCK_PART, r"\.lock(/|$)");
re!(ASK_ID, format!(r"## 질문 번호\r?\n([0-9]{{1,10}}-[0-9]{{1,4}})[{JS_WS_CLASS}]*(?:\r?\n|$)"));
re!(ASK_KIND, format!(r"## 종류\r?\n(질문|허용 여부)[{JS_WS_CLASS}]*(?:\r?\n|$)"));
re!(SECTION, format!(r"^##[{JS_WS_CLASS}]+([^\n\r\x{{2028}}\x{{2029}}]+?)[{JS_WS_CLASS}]*$"));
re!(COMMIT40, r"^[0-9a-f]{40}$");
re!(HASH_SHAPE, r"^[0-9a-fA-F]{7,40}$");
re!(SHORT_NAME, r"~[0-9]");
re!(CONFIG_COUNT, r"^[0-9]{1,3}$");
re!(DIGITS, r"^[0-9]+$");
re!(EXE_EXT, r"(?i)^\.(exe|com)$");
re!(SPLIT_WS, format!(r"[{JS_WS_CLASS}]+"));

fn lines(text: &str) -> Vec<&str> {
    let parts: Vec<&str> = text.split('\n').collect();
    let last = parts.len() - 1;
    parts.into_iter().enumerate().map(|(i, l)| if i < last { l.strip_suffix('\r').unwrap_or(l) } else { l }).collect()
}
fn lossy(path: &str) -> std::io::Result<String> {
    Ok(String::from_utf8_lossy(&std::fs::read(path)?).into_owned())
}
fn sha256_file(path: &str) -> std::io::Result<String> {
    Ok(Sha256::digest(std::fs::read(path)?).iter().map(|b| format!("{b:02x}")).collect())
}
fn now_iso() -> String {
    sys::iso_from_ms(sys::now_ms())
}
fn other(e: impl ToString) -> Failure {
    Failure::Other(e.to_string())
}

// ---- 인자 ----
struct Args {
    handoff: String,
    issue: u64,
    model: String,
    base: String,
    answer: bool,
}
fn parse_args(argv: &[String]) -> Result<Args, Failure> {
    let usage = |m: String| Failure::Usage(m);
    let mut seen: std::collections::HashMap<&str, &str> = Default::default();
    for pair in argv.chunks(2) {
        let flag = pair[0].as_str();
        if !["--handoff", "--issue", "--model", "--base", "--answer"].contains(&flag) {
            let shown = utf16_prefix(&serde_json::to_string(flag).expect("string"), 40);
            return Err(usage(format!("알 수 없는 인자입니다: {shown}. {USAGE}")));
        }
        if seen.contains_key(flag) {
            return Err(usage(format!("인자 {flag}가 두 번 이상 있습니다.")));
        }
        let Some(value) = pair.get(1) else { return Err(usage(format!("인자 {flag}에 값이 필요합니다."))) };
        seen.insert(flag, value);
    }
    for flag in ["--handoff", "--issue", "--model"] {
        if !seen.contains_key(flag) {
            return Err(usage(format!("인자 {flag}가 필요합니다.")));
        }
    }
    if !HANDOFF.is_match(seen["--handoff"]) {
        return Err(usage("--handoff는 h<번호> 모양이어야 합니다(예: h1).".into()));
    }
    if !ISSUE.is_match(seen["--issue"]) {
        return Err(usage("--issue는 양의 정수 이슈 번호여야 합니다(예: 7).".into()));
    }
    if !MODEL.is_match(seen["--model"]) {
        return Err(usage("--model은 영문·숫자·._:-로 된 모델 이름이어야 합니다.".into()));
    }
    let base = seen.get("--base").copied().unwrap_or("main");
    if !BRANCH.is_match(base) || base.contains("..") || base.contains("//") || base.ends_with('/') || base.ends_with('.') || LOCK_PART.is_match(base) {
        return Err(usage("--base는 안전한 브랜치 이름이어야 합니다(앞에 -, .., 공백·제어 문자, 끝의 / . .lock 불가).".into()));
    }
    if seen.get("--answer").is_some_and(|a| *a != "yes") {
        return Err(usage("--answer는 yes만 받습니다.".into()));
    }
    let answer = seen.get("--answer") == Some(&"yes");
    // 이어 하기의 시작점은 질문 기록에 있다
    if answer && seen.contains_key("--base") {
        return Err(usage("--answer yes는 --base와 함께 쓰지 않습니다(시작점은 질문 기록을 따릅니다).".into()));
    }
    Ok(Args { handoff: seen["--handoff"].into(), issue: seen["--issue"].parse().expect("확인한 숫자"), model: seen["--model"].into(), base: base.into(), answer })
}

// ---- 질문·결과 파일 ----
/// 확장이 쓴 살아 있는 질문의 번호와 종류.
fn read_asking(file: &str) -> Option<(String, String)> {
    let t = lossy(file).ok()?;
    Some((ASK_ID.captures(&t)?[1].to_string(), ASK_KIND.captures(&t)?[1].to_string()))
}

fn sections(text: &str) -> std::collections::HashMap<String, String> {
    let mut out: std::collections::HashMap<String, String> = Default::default();
    let mut name: Option<String> = None;
    for line in lines(text) {
        if let Some(m) = SECTION.captures(line) {
            name = Some(m[1].to_string());
            out.insert(m[1].to_string(), String::new());
        } else if let Some(n) = &name {
            let body = out.get_mut(n).expect("방금 넣음");
            body.push_str(line);
            body.push('\n');
        }
    }
    out
}

fn question_record(file: &str, issue: u64) -> Option<Value> {
    let r: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    let ok = get(&r, "issue").and_then(Value::as_f64) == Some(issue as f64)
        && get(&r, "requestedModel").is_some_and(Value::is_string)
        && get(&r, "base").is_some_and(Value::is_string)
        && COMMIT40.is_match(&str_or_empty(get(&r, "baseCommit")))
        && get(&r, "rounds").and_then(Value::as_f64).is_some_and(|n| n.fract() == 0.0 && n.abs() <= 9007199254740991.0);
    ok.then_some(r)
}

/// 워커의 질문 파일. 없으면 None, 모양이 틀리면 Err(이유), 맞으면 질문 칸.
fn read_question(worktree: &str, issue: u64) -> Result<Option<Result<String, String>>, Failure> {
    let file = format!("{worktree}/{QUESTION_REL}");
    let Ok(st) = std::fs::symlink_metadata(&file) else { return Ok(None) };
    if !st.is_file() || st.len() > MAX_QUESTION_BYTES {
        return Ok(Some(Err("질문 파일(.harness/worker-question.md)이 일반 파일이 아니거나 너무 큽니다.".into())));
    }
    let s = sections(&lossy(&file).map_err(other)?);
    let number = js_trim(s.get("이슈 번호").map(String::as_str).unwrap_or(""));
    if number.strip_prefix('#').unwrap_or(number) != issue.to_string() {
        return Ok(Some(Err(format!("질문 파일의 이슈 번호가 이 이슈({issue})와 다릅니다."))));
    }
    let text = js_trim(s.get("질문").map(String::as_str).unwrap_or(""));
    if text.is_empty() {
        return Ok(Some(Err("질문 파일에 ## 질문 칸이 없거나 비어 있습니다.".into())));
    }
    Ok(Some(Ok(text.to_string())))
}

/// 걸린 규칙 이름. 경로 자체는 워커가 고른 문자열이라 이유에 쓰지 않는다.
fn forbidden_rule(path: &str) -> Option<&'static str> {
    let segments: Vec<String> = path
        .split(['\\', '/'])
        .map(|s| {
            let s = s.split(':').next().unwrap_or("");
            s.trim_end_matches(|c: char| c == '.' || crate::jsx::is_js_ws(c)).to_lowercase()
        })
        .collect();
    for (i, s) in segments.iter().enumerate() {
        if let Some(found) = DENY_SEGMENTS.iter().find(|d| *d == s) {
            return Some(found);
        }
        if SHORT_NAME.is_match(s) {
            return Some("8.3 짧은 이름(~숫자)");
        }
        if i == segments.len() - 1 {
            if let Some((_, shown)) = DENY_FILES.iter().find(|(name, _)| name == s) {
                return Some(shown);
            }
        }
    }
    None
}

// ---- 바깥 세계 ----
/// git -C <cwd> …. env가 None이면 이 프로세스의 환경. 출력은 다듬지 않는다.
fn git(host: &mut dyn Host, cwd: &str, args: &[&str], env: Option<&Env>) -> Result<String, String> {
    if host.injected("git") {
        return host.call("git", json!([cwd, args, env])).map(|v| str_or_empty(Some(&v))).map_err(String::from);
    }
    let mut full = vec!["-C".to_string(), cwd.to_string()];
    full.extend(args.iter().map(|a| a.to_string()));
    exec_file("git", &full, Opts { env, ..Default::default() }).map_err(|e| format!("Command failed: git {}\n{}", full.join(" "), e.stderr))
}

// ---- session.json ----
fn read_session(file: &str) -> Result<Option<Value>, Failure> {
    let raw = match lossy(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(other(format!("session.json을 읽을 수 없습니다({})", e.raw_os_error().map(|c| c.to_string()).unwrap_or_else(|| "읽기 오류".into())))),
    };
    let data: Value = serde_json::from_str(&raw).map_err(|_| other("session.json이 올바른 JSON이 아닙니다. 시작하지 않습니다."))?;
    if !data.is_object() {
        return Err(other("session.json 형식이 올바르지 않습니다. 시작하지 않습니다."));
    }
    if data.get("pids").is_some_and(|p| !p.is_array()) {
        return Err(other("session.json의 pids가 배열이 아닙니다. 시작하지 않습니다."));
    }
    Ok(Some(data))
}
/// 같은 하달의 워커들이 한 파일을 함께 고치므로 쓴 뒤 다시 읽어 확인한다.
fn update_session(file: &str, me: u32, mutate: &mut dyn FnMut(Option<Value>) -> Result<Value, Failure>, confirm: &dyn Fn(Option<&Value>) -> bool) -> Result<(), Failure> {
    for _ in 0..8 {
        let next = mutate(read_session(file)?)?;
        let tmp = format!("{file}.{me}.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&next).map_err(other)?).map_err(other)?;
        std::fs::rename(&tmp, file).map_err(other)?;
        if confirm(read_session(file)?.as_ref()) {
            return Ok(());
        }
    }
    Err(other("session.json에 pid를 기록하지 못했습니다(동시 갱신 충돌)."))
}
fn pid_list(v: Option<&Value>) -> Vec<Value> {
    v.and_then(|d| d.get("pids")).and_then(Value::as_array).cloned().unwrap_or_default()
}
fn has_pid(v: Option<&Value>, pid: u32) -> bool {
    pid_list(v).iter().any(|p| p.as_f64() == Some(f64::from(pid)))
}
fn register_pid(file: &str, pid: u32, me: u32, alive: &dyn Fn(u32) -> bool) -> Result<(), Failure> {
    update_session(
        file,
        me,
        &mut |cur| {
            // 끝난 세션의 기록은 새 기록으로 바꾼다. 살아 있는 워커 pid는 남긴다
            let live = cur.as_ref().is_some_and(|c| !truthy(c.get("endedAt")) && !truthy(c.get("stoppedAt")));
            let before = pid_list(cur.as_ref());
            let base = if live { cur.expect("live") } else { json!({ "startedAt": now_iso(), "mode": "worker", "driverPid": me }) };
            let kept = if live { before } else { prune_dead_pids(&before, alive) };
            let mut pids: Vec<Value> = Vec::new();
            for p in kept.into_iter().chain([json!(pid)]) {
                if !pids.iter().any(|q| q.as_f64().is_some() && q.as_f64() == p.as_f64() || *q == p) {
                    pids.push(p);
                }
            }
            if pids.len() > MAX_PIDS {
                return Err(other(format!("session.json의 pid가 {MAX_PIDS}개를 넘습니다.")));
            }
            let mut next = base;
            next["pids"] = Value::Array(pids);
            Ok(next)
        },
        &|d| has_pid(d, pid) && !d.is_some_and(|d| truthy(d.get("endedAt"))),
    )
}
/// 기록 실패는 결과를 바꾸지 않는다.
fn release_pid(file: &str, pid: u32, me: u32) {
    let _ = update_session(
        file,
        me,
        &mut |cur| {
            let Some(cur) = cur else { return Ok(json!({ "startedAt": now_iso(), "mode": "worker", "pids": [], "endedAt": now_iso() })) };
            let pids: Vec<Value> = pid_list(Some(&cur)).into_iter().filter(|p| p.as_f64() != Some(f64::from(pid))).collect();
            let empty = pids.is_empty();
            let mut next = cur.clone();
            next["pids"] = Value::Array(pids);
            if empty && cur.get("pid").is_none_or(Value::is_null) && !truthy(cur.get("endedAt")) {
                next["endedAt"] = json!(now_iso());
            }
            Ok(next)
        },
        &|d| !has_pid(d, pid),
    );
}

// ---- 워커 기록(handoffs/h<N>/workers.jsonl) ----
pub(crate) fn log_worker(run: &str, handoff: &str, mut entry: Value) {
    entry["time"] = json!(now_iso());
    let file = format!("{run}/handoffs/{handoff}/workers.jsonl");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = f.write_all(format!("{entry}\n").as_bytes());
    }
}

// ---- 워크트리 ----
fn ensure_worktree_parents(run: &str, handoff: &str) -> Result<(), Failure> {
    let real = real_path(run).map_err(other)?;
    let wt = format!("{run}/worktrees");
    let root = format!("{wt}/{handoff}");
    let check = || -> Result<(), Failure> {
        assert_plain(&wt, &format!("{real}/worktrees"), "worktrees")?;
        assert_plain(&root, &format!("{real}/worktrees/{handoff}"), &format!("worktrees/{handoff}"))?;
        Ok(())
    };
    check()?;
    std::fs::create_dir_all(&root).map_err(other)?;
    check()
}
fn read_capped(file: &str) -> String {
    match std::fs::metadata(file) {
        Ok(m) if m.len() <= MAX_IGNORE_BYTES => lossy(file).unwrap_or_default(),
        _ => String::new(),
    }
}
/// 사용자의 실제 ignore(대상 저장소 info/exclude, 전역 ignore). env의 core.excludesFile이 덮어쓰므로 앞에 붙인다.
fn user_ignore_text(host: &mut dyn Host, memo: &str, env: &Env) -> String {
    let mut parts = Vec::new();
    let mut try_git = |args: &[&str]| git(&mut *host, memo, args, None).map(|o| js_trim(&o).to_string()).unwrap_or_default();
    let repo = try_git(&["rev-parse", "--path-format=absolute", "--git-path", "info/exclude"]);
    let mut global = try_git(&["config", "--path", "--get", "core.excludesFile"]);
    if !repo.is_empty() {
        parts.push(read_capped(&repo));
    }
    if global.is_empty() {
        let set = |k: &str| env_get(env, k).filter(|v| !v.is_empty()).cloned();
        let home = set("HOME").or_else(|| set("USERPROFILE"));
        if let Some(xdg) = set("XDG_CONFIG_HOME").or_else(|| home.map(|h| format!("{h}/.config"))) {
            global = format!("{xdg}/git/ignore");
        }
    }
    if !global.is_empty() {
        parts.push(read_capped(&global));
    }
    parts.join("\n")
}
fn with_exclude_env(mut base: Env, file: &str) -> Env {
    let n: u32 = env_get(&base, "GIT_CONFIG_COUNT").filter(|v| CONFIG_COUNT.is_match(v)).and_then(|v| v.parse().ok()).unwrap_or(0);
    base.insert("GIT_CONFIG_COUNT".into(), (n + 1).to_string());
    base.insert(format!("GIT_CONFIG_KEY_{n}"), "core.excludesFile".into());
    base.insert(format!("GIT_CONFIG_VALUE_{n}"), file.into());
    base
}
fn worker_environment(merged: &Env) -> Env {
    let base: Map<String, Value> = merged.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    worker_env(&base).into_iter().map(|(k, v)| (k, js_str(Some(&v)))).collect()
}

// ---- 워커에게 주는 글 ----
fn worker_doc(harness: &str) -> Result<String, Failure> {
    let doc = lossy(&format!("{harness}/worker/AGENT.md")).map_err(other)?;
    let skill = lossy(&format!("{harness}/worker/skills/worker-issue/SKILL.md")).map_err(other)?;
    let body = crate::port::launch::strip_frontmatter(&skill);
    Ok(format!("{}\n\n{}", crate::jsx::js_trim_end(&doc), crate::jsx::js_trim_end(body)))
}
fn owner_decisions_of(comments: &Value) -> Vec<String> {
    comments
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| get(c, "body").and_then(Value::as_str))
        .filter_map(|b| b.strip_prefix(OWNER_DECISION_HEAD))
        .map(|b| js_trim(b).to_string())
        .filter(|b| !b.is_empty())
        .collect()
}
fn input_text(doc: &str, issue: u64, worktree: &str, body: &str, failures: &[String], decisions: &[Value], owner: &[String]) -> String {
    let mut parts: Vec<String> = vec![crate::jsx::js_trim_end(doc).to_string(), String::new(), format!("# 워커 입력 (이슈 #{issue})"), String::new(), "## 이슈 번호".into(), issue.to_string(), String::new(), "## 워크트리".into(), worktree.into(), String::new(), "## 이슈 본문".into(), body.into()];
    if !owner.is_empty() {
        parts.extend([String::new(), "## 소유자 결정".into(), "이 이슈의 소유자가 정한 것이다. 본문과 어긋나면 이 결정을 따른다.".into()]);
        parts.extend(owner.iter().flat_map(|d| [String::new(), d.clone()]));
    }
    for d in decisions {
        parts.extend([String::new(), "## 앞서 한 질문".into(), js_str(d.get("question")), String::new(), "## 오퍼레이터 결정".into(), js_str(d.get("answer"))]);
    }
    if !failures.is_empty() {
        parts.extend([String::new(), "## 이전 실패 이유".into()]);
        parts.extend(failures.iter().map(|f| format!("- {f}")));
    }
    parts.push(String::new());
    parts.join("\n")
}

/// 결과 파일 검사. 통과하면 None, 아니면 이유.
fn check_result(host: &mut dyn Host, worktree: &str, issue: u64, base_commit: &str, branch_ref: &str, env: &Env) -> Result<Option<String>, Failure> {
    let file = format!("{worktree}/.harness/worker-result.md");
    let Ok(st) = std::fs::symlink_metadata(&file) else { return Ok(Some("결과 파일(.harness/worker-result.md)이 없습니다.".into())) };
    if !st.is_file() || st.len() > MAX_RESULT_BYTES {
        return Ok(Some("결과 파일(.harness/worker-result.md)이 일반 파일이 아니거나 너무 큽니다.".into()));
    }
    let s = sections(&lossy(&file).map_err(other)?);
    let field = |name: &str| js_trim(s.get(name).map(String::as_str).unwrap_or("")).to_string();
    let missing: Vec<&str> = RESULT_FIELDS.iter().copied().filter(|f| field(f).is_empty()).collect();
    if !missing.is_empty() {
        return Ok(Some(format!("결과 파일에 칸이 없거나 비어 있습니다: {}", missing.join(", "))));
    }
    let number = field(RESULT_FIELDS[0]);
    if number.strip_prefix('#').unwrap_or(&number) != issue.to_string() {
        return Ok(Some(format!("결과 파일의 이슈 번호가 이 이슈({issue})와 다릅니다.")));
    }
    let commit = field(RESULT_FIELDS[3]);
    let hash = SPLIT_WS.split(&commit).next().unwrap_or("");
    if !HASH_SHAPE.is_match(hash) {
        return Ok(Some("결과 파일의 커밋 해시 모양이 올바르지 않습니다.".into()));
    }
    let listed = git(host, worktree, &["rev-parse", "--verify", &format!("{hash}^{{commit}}")], Some(env)).and_then(|full| {
        let fresh = git(host, worktree, &["rev-list", &format!("{base_commit}..{branch_ref}")], Some(env))?;
        Ok((js_trim(&full).to_string(), fresh.split('\n').map(|x| js_trim(x).to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>()))
    });
    let Ok((full, fresh)) = listed else { return Ok(Some("결과 파일의 커밋 해시가 이 저장소의 커밋이 아닙니다.".into())) };
    // 이슈 브랜치(HEAD가 아님)에 기준 커밋 이후 새로 생긴 커밋이어야 한다
    if fresh.is_empty() {
        return Ok(Some("이슈 브랜치에 기준 커밋 이후의 새 커밋이 없습니다.".into()));
    }
    if !fresh.contains(&full) {
        return Ok(Some("결과 파일의 커밋 해시가 이슈 브랜치의 새 커밋이 아닙니다(옛 커밋이거나 다른 브랜치의 커밋).".into()));
    }
    let mut rules: Vec<&str> = Vec::new();
    for tip in [full.as_str(), branch_ref] {
        let Ok(out) = git(host, worktree, &["diff", "--name-only", "--no-renames", "-z", base_commit, tip], Some(env)) else { return Ok(Some("변경 파일 목록을 확인하지 못했습니다.".into())) };
        for f in out.split('\0').filter(|f| !f.is_empty()) {
            if let Some(rule) = forbidden_rule(f) {
                if !rules.contains(&rule) {
                    rules.push(rule);
                }
            }
        }
    }
    Ok((!rules.is_empty()).then(|| format!("금지 경로를 바꿨습니다(규칙: {})", rules.join(", "))))
}

// ---- 작업 폴더 밖 보호 대상 ----
fn hash_tree(path: &str, out: &mut BTreeMap<String, String>, label: String, depth: u32) -> Result<(), Failure> {
    let Ok(st) = std::fs::symlink_metadata(path) else {
        out.insert(label, "없음".into());
        return Ok(());
    };
    if st.file_type().is_symlink() {
        out.insert(label, "링크".into());
        return Ok(());
    }
    if st.is_dir() {
        if depth > 8 {
            return Ok(());
        }
        let mut names: Vec<String> = std::fs::read_dir(path).map_err(other)?.map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned())).collect::<std::io::Result<_>>().map_err(other)?;
        names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        for name in names.iter().filter(|n| *n != ".git" && *n != "node_modules") {
            hash_tree(&format!("{path}/{name}"), out, format!("{label}/{name}"), depth + 1)?;
        }
        return Ok(());
    }
    out.insert(label, sha256_file(path).map_err(other)?);
    Ok(())
}
fn protected_snapshot(host: &mut dyn Host, run: &str, harness_dir: &str, memo: &str) -> Result<BTreeMap<String, String>, Failure> {
    let mut out = BTreeMap::new();
    for f in RUN_FILES {
        hash_tree(&format!("{run}/{f}"), &mut out, format!("실행 폴더/{f}"), 0)?;
    }
    if !harness_dir.is_empty() {
        hash_tree(harness_dir, &mut out, "하네스".into(), 0)?;
    }
    let status = git(host, memo, &["status", "--porcelain=v1", "--untracked-files=all"], None).map(|o| js_trim(&o).to_string()).unwrap_or_else(|_| "읽지 못함".into());
    out.insert(TARGET_STATUS.into(), status);
    Ok(out)
}
fn protected_changes(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<String> {
    let mut names: Vec<&String> = before.keys().chain(after.keys()).collect::<HashSet<_>>().into_iter().filter(|k| before.get(*k) != after.get(*k)).collect();
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    names.into_iter().cloned().collect()
}

// ---- agy 설정 폴더 ----
/// 폴더가 아니거나 무언가 들어 있으면 심긴 것이다.
fn agy_dirs_in(dir: &str) -> Vec<&'static str> {
    AGY_DIRS
        .into_iter()
        .filter(|d| {
            let path = format!("{dir}/{d}");
            match std::fs::symlink_metadata(&path) {
                Ok(st) if !st.is_dir() => true,
                Ok(_) => std::fs::read_dir(&path).is_ok_and(|mut e| e.next().is_some()),
                Err(_) => false,
            }
        })
        .collect()
}
fn as_stream_json(args: &[String]) -> Vec<String> {
    let mut out = args.to_vec();
    match out.iter().position(|a| a == "--output-format") {
        None => out.extend(["--output-format".to_string(), "stream-json".into()]),
        Some(i) if i + 1 < out.len() => out[i + 1] = "stream-json".into(),
        Some(_) => out.push("stream-json".into()),
    }
    out
}

// ---- 러너 실행 ----
static SIGNAL_ARMED: AtomicBool = AtomicBool::new(false);
static SIGNALED: AtomicBool = AtomicBool::new(false);

/// 러너가 도는 동안의 Ctrl+C·Ctrl+Break: 러너를 끝내고 pid 기록을 지운 뒤 종료 코드 130.
#[cfg(windows)]
fn watch_signals() {
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }
    unsafe extern "system" fn handle(_kind: u32) -> i32 {
        if SIGNAL_ARMED.load(Ordering::SeqCst) {
            SIGNALED.store(true, Ordering::SeqCst);
            return 1;
        }
        0
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        SetConsoleCtrlHandler(Some(handle), 1);
    });
}
#[cfg(not(windows))]
fn watch_signals() {}

struct Runner<'a> {
    bin: &'a str,
    args: &'a [String],
    cwd: &'a str,
    env: &'a Env,
    prompt: &'a str,
    timeout_ms: f64,
    stall_ms: f64,
    ask_file: &'a str,
}
#[derive(Default)]
struct Ran {
    spawn_error: Option<String>,
    code: i32,
    timed_out: bool,
    stalled: bool,
}
/// 러너가 도는 동안 하는 일.
trait Hooks {
    fn on_pid(&mut self, pid: u32) -> Result<(), Failure>;
    fn on_tick(&mut self);
    fn on_signal(&mut self, pid: u32);
}

fn pump(mut r: impl Read + Send + 'static, tx: mpsc::Sender<Option<Vec<u8>>>, keep: bool) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = r.read(&mut buf) {
            // stderr는 읽어서 버린다
            if n == 0 || (keep && tx.send(Some(buf[..n].to_vec())).is_err()) {
                break;
            }
        }
    });
}

fn run_runner(spec: Runner, observer: &mut Observer, hooks: &mut dyn Hooks) -> Ran {
    let spawn_fail = |m: String| Ran { spawn_error: Some(m), ..Default::default() };
    let mut cmd = match new_command(spec.bin) {
        Ok(c) => c,
        Err(code) => return spawn_fail(format!("spawn {code}")),
    };
    crate::port::exec::set_env(&mut cmd, spec.env);
    cmd.args(spec.args).current_dir(spec.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return spawn_fail(format!("spawn {} {}", spec.bin, if e.kind() == std::io::ErrorKind::NotFound { "ENOENT".to_string() } else { e.to_string() })),
    };
    crate::job::tie_to_parent(&child);
    let pid = child.id();
    let (tx, rx) = mpsc::channel();
    // 두 파이프가 모두 닫혀야 close다: stderr 쪽 보내는 끝을 스레드가 끝날 때까지 쥔다
    let stderr = child.stderr.take().expect("stderr");
    let held = tx.clone();
    std::thread::spawn(move || {
        let mut r = stderr;
        let _ = std::io::copy(&mut r, &mut std::io::sink());
        drop(held);
    });
    pump(child.stdout.take().expect("stdout"), tx, true);
    let mut stdin = child.stdin.take().expect("stdin");
    let input = spec.prompt.to_string();
    std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let kill = |child: &mut std::process::Child| {
        kill_tree(pid);
        let _ = child.kill();
    };
    watch_signals();
    SIGNAL_ARMED.store(true, Ordering::SeqCst);
    let done = |ran: Ran| {
        SIGNAL_ARMED.store(false, Ordering::SeqCst);
        ran
    };
    if let Err(e) = hooks.on_pid(pid) {
        kill(&mut child);
        let _ = child.wait();
        return done(spawn_fail(one_line(&e.reason())));
    }
    let started = Instant::now();
    let stall = (spec.stall_ms > 0.0).then(|| Duration::from_millis(spec.stall_ms as u64));
    let mut idle_from = Instant::now();
    let mut out = Utf8Stream::default();
    let mut status = None;
    let mut open = true;
    let mut killed_at: Option<Instant> = None;
    let (mut timed_out, mut stalled) = (false, false);
    let forced = loop {
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(Some(b)) => {
                idle_from = Instant::now();
                observer.write(&out.push(&b));
            }
            Ok(None) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                open = false;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if status.is_none() {
            status = child.try_wait().ok().flatten();
        }
        if status.is_some() && !open {
            break false;
        }
        if SIGNALED.load(Ordering::SeqCst) {
            kill(&mut child);
            hooks.on_signal(pid);
            std::process::exit(130);
        }
        hooks.on_tick();
        if !stalled && stall.is_some_and(|s| idle_from.elapsed() >= s) {
            // 워커가 오퍼레이터의 답을 기다리는 중이면 출력이 없는 것이 정상이다
            if Path::new(spec.ask_file).exists() {
                idle_from = Instant::now();
            } else {
                stalled = true;
                kill(&mut child);
                killed_at.get_or_insert_with(Instant::now);
            }
        }
        if !timed_out && spec.timeout_ms > 0.0 && started.elapsed() >= Duration::from_millis(spec.timeout_ms as u64) {
            timed_out = true;
            kill(&mut child);
            killed_at.get_or_insert_with(Instant::now);
        }
        // close가 오지 않으면 잠시 뒤 강제로 마무리한다
        if killed_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(2)) {
            break true;
        }
    };
    let tail = out.finish();
    if !tail.is_empty() {
        observer.write(&tail);
    }
    let code = if forced { 1 } else { status.and_then(|s| s.code()).unwrap_or(1) };
    done(Ran { spawn_error: None, code, timed_out, stalled })
}

struct WorkerHooks<'a, 'h> {
    host: &'a RefCell<&'h mut dyn Host>,
    session_file: &'a str,
    run: &'a str,
    handoff: &'a str,
    ask_file: &'a str,
    ask_rel: String,
    answer_prefix: &'a str,
    issue: u64,
    me: u32,
    ask_poll: Duration,
    ask_at: Instant,
    announced: Option<String>,
    asked_count: &'a mut u32,
    sampler: Option<&'a mut Sampler>,
    sample_every: Duration,
    sample_at: &'a mut Instant,
}
impl WorkerHooks<'_, '_> {
    fn alive(&self, pid: u32) -> bool {
        let mut host = self.host.borrow_mut();
        if host.injected("probe") {
            return host.call("probe", json!([pid])).is_ok_and(|v| truthy(Some(&v)));
        }
        process_alive(pid)
    }
    /// 살아 있는 질문(결정 8-39): 확장이 질문 파일을 쓰면 알리고, 지워지면 끝을 알린다.
    fn watch_ask(&mut self) {
        match read_asking(self.ask_file) {
            Some((id, kind)) if self.announced.as_deref() != Some(id.as_str()) => {
                self.announced = Some(id.clone());
                *self.asked_count += 1;
                let info = json!({ "id": id, "kind": kind, "issue": self.issue, "question": self.ask_rel, "answer": format!("{}{id}.md", self.answer_prefix) });
                self.host.borrow_mut().on_ask(info);
            }
            None if self.announced.is_some() => {
                self.announced = None;
                self.host.borrow_mut().on_answered();
            }
            _ => {}
        }
    }
}
impl Hooks for WorkerHooks<'_, '_> {
    fn on_pid(&mut self, pid: u32) -> Result<(), Failure> {
        register_pid(self.session_file, pid, self.me, &|p| self.alive(p))?;
        // stop-operator가 방금 표시를 썼다면(시작 틈) 스스로 종료한다
        if is_stopped(self.run, self.handoff) {
            kill_tree(pid);
        }
        Ok(())
    }
    fn on_tick(&mut self) {
        if self.ask_at.elapsed() >= self.ask_poll {
            self.ask_at = Instant::now();
            self.watch_ask();
        }
        if let Some(sampler) = self.sampler.as_deref_mut() {
            if self.sample_at.elapsed() >= self.sample_every {
                *self.sample_at = Instant::now();
                sampler.tick(claim_count(self.run) as i64);
            }
        }
    }
    fn on_signal(&mut self, pid: u32) {
        release_pid(self.session_file, pid, self.me);
    }
}

// ---- 모델 하나의 실행 준비 ----
struct Prepared {
    chosen: Value,
    model: String,
    cli: String,
    runner: Value,
    bin: String,
    args: Vec<String>,
    env: Env,
    model_id: Option<Value>,
    prompt: String,
}
struct Plan<'a> {
    cfg: &'a Value,
    env: &'a Env,
    merged: &'a Env,
    run: &'a str,
    handoff: &'a str,
    issue: u64,
    /// harness.json의 하네스 폴더
    harness_dir: &'a str,
    /// 이 실행 파일이 속한 하네스 폴더
    home: &'a str,
    worktree: &'a str,
    prompt_file: &'a str,
    log_file: &'a str,
    difficulty: Option<&'static str>,
    exclude_file: &'a str,
    ask_env: &'a [(String, String)],
}

fn cli_of(cfg: &Value, model: &str) -> Option<String> {
    match cfg.get("runners").and_then(|r| r.get(model)).and_then(|r| r.get("cli")).filter(|v| !v.is_null()) {
        Some(v) => Some(js_str(Some(v))),
        None => match model {
            "gemini" => Some("agy".into()),
            "claude" => Some("claude".into()),
            _ => None,
        },
    }
}
fn command_of(cfg: &Value, model: &str) -> Option<String> {
    cfg.get("runners")?.get(model)?.get("command")?.as_array()?.first().map(|v| js_str(Some(v)))
}
/// 러너가 쓸 비밀값. 하나라도 없으면 None. 값은 러너의 환경 변수로만 넘긴다.
fn secrets_for(cfg: &Value, model: &str, merged: &Env, run: &str, harness_dir: &str) -> Result<Option<Vec<(String, String)>>, Failure> {
    let names = cfg.get("runners").and_then(|r| r.get(model)).and_then(|r| r.get("secretEnv")).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for name in names.iter().map(|n| js_str(Some(n))) {
        let Some(secret) = read_secret(&name, merged, Some(run), Some(harness_dir))? else { return Ok(None) };
        out.push((name, secret.value));
    }
    Ok(Some(out))
}
/// 비밀값이 없어 쓸 수 없는 모델이면 그 까닭(이름만, 값은 다루지 않는다).
fn missing_secrets(cfg: &Value, model: &str, merged: &Env, run: &str, harness_dir: &str) -> Option<String> {
    let names = cfg.get("runners").and_then(|r| r.get(model)).and_then(|r| r.get("secretEnv")).and_then(Value::as_array)?;
    let missing: Vec<String> = names.iter().map(|n| js_str(Some(n))).filter(|n| matches!(read_secret(n, merged, Some(run), Some(harness_dir)), Ok(None))).collect();
    (!missing.is_empty()).then(|| format!("비밀값 {} 없음", missing.join("·")))
}
/// 러너를 띄울 수 있는가(비밀값, 실행 파일).
fn default_available(p: &Plan, model: &str) -> bool {
    if !matches!(secrets_for(p.cfg, model, p.merged, p.run, p.harness_dir), Ok(Some(_))) {
        return false;
    }
    let cli = p.cfg.get("runners").and_then(|r| r.get(model)).and_then(|r| r.get("cli")).map(|v| js_str(Some(v))).filter(|c| !c.is_empty());
    let command = command_of(p.cfg, model);
    if let Some(cli) = &cli {
        if command.as_ref() == Some(cli) {
            return launcher(cli, p.env).is_some();
        }
    }
    let bin = env_get(p.env, "HARNESS_CLAUDE_BIN").filter(|b| !b.is_empty() && cli_of(p.cfg, model).as_deref() == Some("claude")).cloned().or(command);
    let Some(bin) = bin.filter(|b| !b.is_empty()) else { return false };
    if Path::new(&bin).is_absolute() || bin.contains(['\\', '/']) {
        return Path::new(&bin).exists();
    }
    // 러너는 셸 없이 띄우므로 .EXE·.COM만 찾은 것으로 본다
    let mut exts = vec![String::new()];
    if cfg!(windows) {
        let listed = env_get(p.env, "PATHEXT").filter(|v| !v.is_empty()).cloned().or_else(|| std::env::var("PATHEXT").ok().filter(|v| !v.is_empty())).unwrap_or_else(|| ".EXE;.CMD".into());
        exts.extend(listed.split(';').filter(|x| EXE_EXT.is_match(x)).map(str::to_string));
    }
    let path = env_get(p.env, "PATH").cloned().or_else(|| std::env::var("PATH").ok()).unwrap_or_default();
    path.split(if cfg!(windows) { ';' } else { ':' }).filter(|d| !d.is_empty()).any(|dir| exts.iter().any(|x| Path::new(&format!("{dir}/{bin}{x}")).exists()))
}

fn prepare(p: &Plan, chosen: Value) -> Result<Prepared, Failure> {
    let model = js_str(chosen.get("model"));
    let cli = cli_of(p.cfg, &model);
    let runner = p.cfg.get("runners").and_then(|r| r.get(&model)).cloned().unwrap_or(Value::Null);
    let sandbox: Option<&[&str]> = match cli.as_deref() {
        Some("agy") => Some(&["--sandbox"]),
        Some("pi") => Some(&[]),
        _ => None,
    };
    let cli_name = cli.clone().unwrap_or_else(|| "null".into());
    // 훅은 Claude Code(cli claude)에서만 건다: 분기는 모델이 아니라 CLI로 한다
    if cli.as_deref() != Some("claude") && sandbox.is_none() {
        return Err(Failure::Config(format!("{model}({cli_name})의 샌드박스 옵션을 확인하지 못해 실행하지 않습니다.")));
    }
    let command = runner_command(&model, Some(p.worktree), Some(p.prompt_file), Some(p.log_file), p.difficulty, p.cfg).map_err(|e| Failure::Config(e.message().to_string()))?;
    let mut bin = command.bin.clone();
    let mut args: Vec<String> = command.args.into_iter().map(|a| a.unwrap_or_else(|| "undefined".into())).collect();
    let claude_bin = env_get(p.env, "HARNESS_CLAUDE_BIN").filter(|b| !b.is_empty());
    // 설정의 명령이 CLI 이름 그대로면 이 컴퓨터의 실제 실행 파일로 푼다. 시험용 가짜 러너는 그대로 쓴다
    if cli.as_deref() == Some(command.bin.as_str()) && !(cli_name == "claude" && claude_bin.is_some()) {
        if let Some(l) = launcher(&cli_name, p.merged) {
            bin = l.bin;
            args = l.args.into_iter().chain(args).collect();
        }
    }
    let mut env = with_exclude_env(worker_environment(p.merged), p.exclude_file);
    env.extend(p.ask_env.iter().cloned());
    let Some(secrets) = secrets_for(p.cfg, &model, p.merged, p.run, p.harness_dir)? else {
        let names: Vec<String> = runner.get("secretEnv").and_then(Value::as_array).map(|a| a.iter().map(|x| js_str(Some(x))).collect()).unwrap_or_default();
        return Err(Failure::Config(format!("{model}에 필요한 비밀값({})이 없습니다. 환경 변수나 실행 폴더의 .env에 넣으세요.", names.join(", "))));
    };
    env.extend(secrets);
    if cli_name == "claude" {
        let o = json!({ "mode": "worker", "handoff": p.handoff, "run": p.run, "harnessDir": p.harness_dir, "issue": p.issue, "worktree": p.worktree });
        let settings = session_settings(&o, &super::process_env()).map_err(Failure::Config)?;
        let settings_file = format!("{}/handoffs/{}/settings-worker-{}.json", p.run, p.handoff, p.issue);
        super::write_pretty(&settings_file, &settings)?;
        if let Some(configured) = claude_bin {
            let lower = configured.to_ascii_lowercase();
            if lower.ends_with(".mjs") || lower.ends_with(".js") {
                bin = node_bin();
                args.insert(0, configured.clone());
            } else {
                bin = configured.clone();
            }
        }
        // 끝에만 출력하는 설정은 멈춤 판정에 죽는다
        args = as_stream_json(&args);
        if !args.iter().any(|a| a == "--verbose") {
            args.push("--verbose".into());
        }
        // 워크트리의 프로젝트·로컬 설정은 믿지 않는다
        args.extend(["--settings", &settings_file, "--setting-sources", "user", "--allowedTools", TOOLS, "--strict-mcp-config", "--no-session-persistence"].map(str::to_string));
        if let Some(extra) = settings.get("env").and_then(Value::as_object) {
            env.extend(extra.iter().map(|(k, v)| (k.clone(), js_str(Some(v)))));
        }
    } else {
        args.extend(sandbox.expect("위에서 확인").iter().map(|a| a.to_string()));
        if cli_name == "pi" {
            args.extend(["--tools".to_string(), PI_TOOLS.to_string(), "-e".to_string(), fwd(&format!("{}/worker/pi-ask.js", p.home))]);
            // claude 워커의 훅과 같은 가드 명령. 확장이 도구 호출마다 부르고, 없으면 모든 도구를 막는다(ADR 0016)
            let issue = p.issue.to_string();
            let config = format!("{}/harness.json", p.run);
            let guard = fwd(&format!("{}/guard.mjs", p.home));
            env.insert("HARNESS_PI_GUARD".into(), json!([node_bin(), guard, "--config", config, "--role", "worker", "--handoff", p.handoff, "--issue", issue, "--worktree", p.worktree]).to_string());
        }
        env.extend([("GIT_AUTHOR_NAME", "terrarium-worker"), ("GIT_AUTHOR_EMAIL", "worker@localhost"), ("GIT_COMMITTER_NAME", "terrarium-worker"), ("GIT_COMMITTER_EMAIL", "worker@localhost")].map(|(k, v)| (k.to_string(), v.to_string())));
    }
    let prompt = if cli_name == "agy" { String::new() } else { format!("{} 파일을 읽고 그 지시대로 작업하세요.\n", p.prompt_file) };
    Ok(Prepared { chosen, model, cli: cli_name, runner, bin, args, env, model_id: command.model_id, prompt })
}

/// Pi 워커가 쓰는 도구. 사용자의 Pi 설정이 기본 도구를 바꿔도 이 목록만 켠다(pi-ask.js의 PI_TOOLS와 같다).
const PI_TOOLS: &str = "read,bash,edit,write,grep,find,ls,ask_operator";

fn isolation(cli: &str) -> Value {
    match cli {
        "claude" => json!("훅 설정(sessionSettings)"),
        "agy" => json!("agy 샌드박스 + 가짜 홈의 안전장치 훅(허용 목록, 명령은 훅이 승인해야 실행, 결정으로 보이는 명령은 묻기). 훅이 고장 나도 작업 폴더 안 파일 쓰기·웹 검색·하위 에이전트는 막지 못한다. 저장소의 AGENTS.md·GEMINI.md는 읽힌다"),
        "pi" => json!("훅(하네스 워커 가드: 정해진 명령만, 작업 폴더 밖 읽기·쓰기를 막고, 결정으로 보이는 명령은 묻는다). OS 샌드박스는 없어 시험이 돌리는 코드는 막지 못한다"),
        _ => Value::Null,
    }
}

// ---- 끝날 때 정리할 것 ----
struct Undo {
    memo: String,
    worktree: String,
    branch: String,
    run: String,
    handoff: String,
    issue: u64,
}
fn undo(host: &mut dyn Host, u: &Undo) {
    let _ = git(host, &u.memo, &["worktree", "remove", "--force", &u.worktree], None);
    if let Ok(real) = real_path(&u.run) {
        // 링크면 건드리지 않는다
        if assert_plain(&u.worktree, &format!("{real}/worktrees/{}/issue-{}", u.handoff, u.issue), "worktree").is_ok() {
            let _ = std::fs::remove_dir_all(&u.worktree);
        }
    }
    let _ = git(host, &u.memo, &["worktree", "prune"], None);
    let _ = git(host, &u.memo, &["branch", "-D", &u.branch], None);
}

#[derive(Default)]
struct State {
    undo: Option<Undo>,
    /// 워커 기록에 start를 쓴 뒤의 (실행 폴더, 하달, 이슈)
    log_end: Option<(String, String, u64)>,
    attempts: u64,
    model: String,
    slot: Option<Slot>,
    slot_run: String,
    sampler: Option<Sampler>,
    agy_home: Option<String>,
}
impl State {
    fn log_end(&mut self, extra: Value) {
        if let Some((run, handoff, issue)) = self.log_end.take() {
            let mut entry = json!({ "event": "end", "issue": issue, "attempts": self.attempts, "model": self.model });
            for (k, v) in extra.as_object().into_iter().flatten() {
                entry[k] = v.clone();
            }
            log_worker(&run, &handoff, entry);
        }
    }
}

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let mut st = State::default();
    let code = match work(argv, env, host, &mut st) {
        Ok(code) => code,
        Err(failure) => {
            if let Some(u) = st.undo.take() {
                undo(host, &u);
            }
            st.log_end(json!({ "status": "실패" }));
            host.write_err(&format!("오류: {}", one_line(&failure.reason())));
            2
        }
    };
    if let Some(mut sampler) = st.sampler.take() {
        if let Some(sample) = sampler.stop(claim_count(&st.slot_run) as i64) {
            let _ = record_sample(&st.slot_run, &sample, sys::now_ms());
        }
    }
    if let Some(slot) = st.slot.take() {
        slot.release();
    }
    // 가짜 홈에는 agy의 대화 기록과 질문 상태만 있다
    if let Some(home) = st.agy_home.take() {
        let _ = std::fs::remove_dir_all(home);
    }
    Ok(code)
}

fn work(argv: &[String], env: &Env, host: &mut dyn Host, st: &mut State) -> Result<i32, Failure> {
    let args = parse_args(argv)?;
    let (handoff, issue, requested, resume) = (args.handoff.as_str(), args.issue, args.model.as_str(), args.answer);
    let mut base = args.base.clone();
    let run = fwd(&std::path::absolute(super::run_dir(env)).map_err(other)?.to_string_lossy());
    let config_file = format!("{run}/harness.json");
    if !Path::new(&config_file).exists() {
        return Err(other(format!("실행 폴더에 harness.json이 없습니다: {run}")));
    }
    let config = super::read_json(&config_file)?;
    let harness_dir = fwd(&js_str(config.get("harnessDir")));
    let home = host.harness_dir();
    let cfg = load_operator_config(&format!("{harness_dir}/operator/operator.config.json"), Some(&run)).map_err(Failure::Config)?;
    if !Path::new(&format!("{run}/handoffs/{handoff}")).exists() {
        return Err(other(format!("하달 {handoff} 폴더가 없습니다.")));
    }
    const STOPPED: i32 = 3;
    if is_stopped(&run, handoff) {
        return Ok(STOPPED);
    }
    let me = host.pid();
    let mut merged = super::process_env();
    merged.extend(env.clone());
    restore_claude_token(&mut merged);

    // 동시 실행 한도: 한도에 닿으면 자리가 날 때까지 기다린다. slots: null이면 쓰지 않음(시험)
    let slots = host.value("slots");
    let option = |name: &str, or: u64| slots.as_ref().and_then(|s| s.get(name)).and_then(Value::as_u64).unwrap_or(or);
    let sample_every = Duration::from_millis(option("sampleMs", 5000));
    let mut sample_at = Instant::now();
    if !slots.as_ref().is_some_and(Value::is_null) {
        let stopped = || is_stopped(&run, handoff);
        let limit = |running: usize| current_limit(&run, running);
        let taken = acquire_slot(Acquire {
            run: &run,
            limit: &limit,
            pid: std::process::id(),
            poll: Duration::from_millis(option("pollMs", 3000)),
            is_stopped: &stopped,
            on_wait: &mut |ahead, limit| host.write_err(&format!("대기: 워커 한도({limit}개)에 닿아 자리가 날 때까지 기다립니다(앞 {ahead}개).")),
        })
        .map_err(other)?;
        let Some(slot) = taken else { return Ok(STOPPED) };
        st.sampler = Some(Sampler::new(claim_count(&run) as i64, slot.running as i64, 20000));
        st.slot = Some(slot);
        st.slot_run = run.clone();
    }

    let memo = fwd(&js_str(config.get("targetProject")));
    let names = handoff_names(Some(&json!(handoff)), Some(&json!(issue)), Some(&json!(run)))?;
    let (session_file, worktree, branch) = (js_str(names.get("sessionFile")), js_str(names.get("worktree")), js_str(names.get("issueBranch")));
    read_session(&session_file)?; // 망가진 기록이면 pid를 남길 수 없으므로 시작하지 않는다
    let main_hash = |host: &mut dyn Host| git(host, &memo, &["rev-parse", "--verify", "refs/heads/main"], None).map(|o| js_trim(&o).to_string());
    let Ok(main_before) = main_hash(host) else { return Err(other(format!("대상 프로젝트의 main 브랜치를 읽을 수 없습니다: {memo}"))) };
    // 이어 하기: 질문 기록과 오퍼레이터의 답이 있어야 한다. 시작점·모델은 질문 기록을 따른다
    let record_file = format!("{run}/handoffs/{handoff}/question-{issue}.json");
    let mut record: Option<Value> = None;
    let mut decisions: Vec<Value> = Vec::new();
    let issues_clone = fwd(&js_str(config.get("issuesClone")));
    let drafts = format!("{issues_clone}/.drafts");
    let answer_file = format!("{drafts}/answer-{issue}-{handoff}.md");
    if resume {
        let Some(r) = question_record(&record_file, issue) else { return Err(other(format!("이슈 #{issue}의 질문 기록이 없습니다. --answer yes는 워커가 물은 이슈(종료 코드 {QUESTION_EXIT})에만 씁니다."))) };
        let model = js_str(r.get("requestedModel"));
        if model != requested {
            return Err(other(format!("이어 하기는 처음 부른 모델({model})로 부릅니다. --model {model}")));
        }
        let Ok(st) = std::fs::symlink_metadata(&answer_file) else { return Err(other(format!("오퍼레이터 결정 파일이 없습니다: {answer_file}"))) };
        if !st.is_file() || st.len() > MAX_ANSWER_BYTES {
            return Err(other(format!("오퍼레이터 결정 파일이 일반 파일이 아니거나 너무 큽니다: {answer_file}")));
        }
        let text = js_trim(&lossy(&answer_file).map_err(other)?).to_string();
        if text.is_empty() {
            return Err(other(format!("오퍼레이터 결정 파일이 비어 있습니다: {answer_file}")));
        }
        decisions = r.get("decisions").and_then(Value::as_array).into_iter().flatten().filter(|d| get(d, "question").is_some_and(Value::is_string) && get(d, "answer").is_some_and(Value::is_string)).cloned().collect();
        let asked = r.get("question").filter(|q| !q.is_null()).cloned().unwrap_or_else(|| json!("(기록 없음)"));
        decisions.push(json!({ "question": asked, "answer": text }));
        base = js_str(r.get("base"));
        record = Some(r);
    }
    let base_commit = match &record {
        Some(r) => js_str(r.get("baseCommit")),
        None => match git(host, &memo, &["rev-parse", "--verify", &format!("{base}^{{commit}}")], None) {
            Ok(o) => js_trim(&o).to_string(),
            Err(_) => return Err(other(format!("기준 브랜치 {base}를 찾을 수 없습니다."))),
        },
    };

    // 이슈 본문은 신뢰하지 않는 데이터다: 파일로만 쓰고 명령줄·설정에 넣지 않는다
    let view: OnceCell<Value> = OnceCell::new();
    let repo = js_str(config.get("designatedRepo"));
    let read_view = || -> Result<Value, Failure> {
        if let Some(v) = view.get() {
            return Ok(v.clone());
        }
        let out = super::gh_exec(env, "gh", &["issue", "view", &issue.to_string(), "--repo", &repo, "--json", "body,comments"])?;
        let v: Value = serde_json::from_str(&out).map_err(other)?;
        Ok(view.get_or_init(|| v).clone())
    };
    let fake_body = host.injected("fetchIssueBody");
    let body = if fake_body { host.call("fetchIssueBody", json!([issue])).map_err(|e| other(e.message))? } else { read_view()?.get("body").cloned().unwrap_or(Value::Null) };
    let comments = if host.injected("fetchIssueComments") {
        host.call("fetchIssueComments", json!([issue])).map_err(|e| other(e.message))?
    } else if fake_body {
        json!([])
    } else {
        read_view()?.get("comments").cloned().unwrap_or(Value::Null)
    };
    let owner = owner_decisions_of(&comments);
    if owner.join("\n").len() > MAX_BODY_BYTES {
        return Err(other(format!("이슈 #{issue}의 사용자 결정 댓글이 너무 큽니다.")));
    }
    let Some(body) = body.as_str().filter(|b| b.len() <= MAX_BODY_BYTES).map(str::to_string) else { return Err(other(format!("이슈 #{issue}의 본문을 가져오지 못했거나 너무 큽니다."))) };

    let harness_folder = format!("{worktree}/.harness");
    let prompt_file = format!("{harness_folder}/worker-input.md");
    let result_file = format!("{harness_folder}/worker-result.md");
    let log_file = format!("{harness_folder}/runner.log");
    let exclude_file = format!("{run}/handoffs/{handoff}/worker-{issue}.exclude");
    let ask_file = format!("{harness_folder}/{}", &ASKING_REL[".harness/".len()..]);
    let answer_prefix = format!("{drafts}/answer-{issue}-{handoff}-q");
    let mut ask_env = vec![("HARNESS_ASK_FILE".to_string(), ask_file.clone()), ("HARNESS_ANSWER_PREFIX".into(), answer_prefix.clone()), ("HARNESS_WORKER_ISSUE".into(), issue.to_string())];
    if let Some(wait) = env_get(env, "HARNESS_ASK_WAIT_MS").filter(|v| DIGITS.is_match(v)) {
        ask_env.push(("HARNESS_ASK_WAIT_MS".into(), wait.clone()));
    }
    let difficulty = difficulty_of(&body);
    let plan = Plan { cfg: &cfg, env, merged: &merged, run: &run, handoff, issue, harness_dir: &harness_dir, home: &home, worktree: &worktree, prompt_file: &prompt_file, log_file: &log_file, difficulty, exclude_file: &exclude_file, ask_env: &ask_env };

    // 저장소가 agy 설정 폴더를 갖고 있으면 agy로 띄우지 않는다
    let mut ls = vec!["ls-tree", "--name-only", base_commit.as_str(), "--"];
    ls.extend(AGY_DIRS);
    let repo_agy: Vec<String> = git(host, &memo, &ls, None)?.split('\n').map(|x| js_trim(x).to_string()).filter(|x| !x.is_empty()).collect();
    // 진짜 agy는 이 컴퓨터에서 확인한 버전일 때만 띄운다
    let real_agy = |m: &str| cli_of(&cfg, m).as_deref() == Some("agy") && command_of(&cfg, m).as_deref() == Some("agy");
    let agy_no: OnceCell<Option<String>> = OnceCell::new();
    let agy_check = || agy_refusal(&run, &|| agy_version(&merged, &merged));
    let agy_blocked = || agy_no.get_or_init(agy_check).clone();
    let injected = host.injected("available");
    let why = |m: &str| if injected { None } else { missing_secrets(&cfg, m, &merged, &run, &harness_dir) };
    let shared: RefCell<&mut dyn Host> = RefCell::new(host);
    let installed = |m: &str| {
        let mut host = shared.borrow_mut();
        if host.injected("available") {
            host.call("available", json!([m])).is_ok_and(|v| truthy(Some(&v)))
        } else {
            default_available(&plan, m)
        }
    };
    let available = |m: &str| !(!repo_agy.is_empty() && cli_of(&cfg, m).as_deref() == Some("agy")) && installed(m) && !(real_agy(m) && agy_blocked().is_some());

    let chosen = match resolve_model(Some(&json!(requested)), &cfg, &available, public_ok_of(&body), &why) {
        Ok(mut chosen) => {
            let replaced = chosen.get("replacedFrom").is_some();
            if replaced && !repo_agy.is_empty() && cli_of(&cfg, requested).as_deref() == Some("agy") {
                chosen["reason"] = json!(format!("대상 저장소에 {} 폴더가 있어 agy로 띄우지 않습니다", repo_agy.join(", ")));
            } else if replaced && real_agy(requested) {
                if let Some(Some(why)) = agy_no.get() {
                    chosen["reason"] = json!(why);
                }
            }
            chosen
        }
        Err(RunnerError::Config(m)) => return Err(Failure::Config(m)),
        Err(RunnerError::Blocked(m)) => {
            // 공개 가능 표시 때문에 쓸 모델이 없다: 설정 오류가 아니라 이 이슈의 막힘이다. 워크트리를 만들지 않는다
            shared.borrow_mut().write(&json!({ "handoff": handoff, "issue": issue, "requestedModel": requested, "model": Value::Null, "status": "막힘", "attempts": 0, "failures": [one_line(&m)], "mainBefore": main_before, "mainAfter": main_before, "commit": Value::Null }).to_string());
            log_worker(&run, handoff, json!({ "event": "end", "issue": issue, "status": "막힘", "attempts": 0, "model": Value::Null }));
            return Ok(1);
        }
    };
    // 모델 하나의 실행 준비. 러너가 멈추면 대체 모델로 다시 준비한다
    let _ = std::fs::create_dir_all(&drafts);
    let mut p = prepare(&plan, chosen)?;
    let user_text = user_ignore_text(&mut **shared.borrow_mut(), &memo, &merged);
    std::fs::write(&exclude_file, format!("{user_text}{}{}\n", if user_text.is_empty() || user_text.ends_with('\n') { "" } else { "\n" }, EXCLUDE.join("\n"))).map_err(other)?;

    let has_branch = |host: &mut dyn Host| git(host, &memo, &["branch", "--list", &branch], None).map(|o| !js_trim(&o).is_empty());
    let expected_worktree = |real: &str| format!("{real}/worktrees/{handoff}/issue-{issue}");
    if resume {
        // 질문 때 남긴 워크트리·브랜치를 그대로 쓴다. 실패해도 지우지 않는다
        if !has_branch(&mut **shared.borrow_mut())? {
            return Err(other(format!("이어 할 브랜치 {branch}가 없습니다.")));
        }
        match std::fs::symlink_metadata(&worktree) {
            Ok(m) if !m.is_dir() => return Err(other(format!("이어 할 워크트리가 폴더가 아닙니다: {worktree}"))),
            Ok(_) => {}
            Err(_) => return Err(other(format!("이어 할 워크트리가 없습니다: {worktree}"))),
        }
        if is_stopped(&run, handoff) {
            return Ok(STOPPED);
        }
    } else {
        if has_branch(&mut **shared.borrow_mut())? {
            return Err(other(format!("브랜치 {branch}가 이미 있습니다.")));
        }
        ensure_worktree_parents(&run, handoff)?;
        match std::fs::symlink_metadata(&worktree) {
            Ok(_) => return Err(other(format!("워크트리가 이미 있습니다: {worktree}"))),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(other(e)),
            Err(_) => {}
        }
        if is_stopped(&run, handoff) {
            return Ok(STOPPED);
        }
        git(&mut **shared.borrow_mut(), &memo, &["worktree", "add", "-b", &branch, "--", &worktree, &base_commit], None)?;
        st.undo = Some(Undo { memo: memo.clone(), worktree: worktree.clone(), branch: branch.clone(), run: run.clone(), handoff: handoff.into(), issue });
    }
    attempts_loop(Attempts {
        shared: &shared,
        plan: &plan,
        p: &mut p,
        st,
        available: &available,
        why: &why,
        expected: &expected_worktree,
        names: (&session_file, &branch),
        files: (&prompt_file, &result_file, &ask_file, &answer_prefix, &record_file, &answer_file, &drafts),
        memo: &memo,
        base: &base,
        base_commit: &base_commit,
        main_before: &main_before,
        record: record.as_ref(),
        decisions,
        owner: &owner,
        body: &body,
        requested,
        sample_every,
        sample_at: &mut sample_at,
        me,
        main_hash: &main_hash,
    })
}

struct Attempts<'a, 'h> {
    shared: &'a RefCell<&'h mut dyn Host>,
    plan: &'a Plan<'a>,
    p: &'a mut Prepared,
    st: &'a mut State,
    available: &'a dyn Fn(&str) -> bool,
    why: &'a dyn Fn(&str) -> Option<String>,
    expected: &'a dyn Fn(&str) -> String,
    /// (session.json, 이슈 브랜치)
    names: (&'a str, &'a str),
    /// (입력, 결과, 살아 있는 질문, 답 앞머리, 질문 기록, 이어 하기 답, 답 폴더)
    files: (&'a str, &'a str, &'a str, &'a str, &'a str, &'a str, &'a str),
    memo: &'a str,
    base: &'a str,
    base_commit: &'a str,
    main_before: &'a str,
    record: Option<&'a Value>,
    decisions: Vec<Value>,
    owner: &'a [String],
    body: &'a str,
    requested: &'a str,
    sample_every: Duration,
    sample_at: &'a mut Instant,
    me: u32,
    main_hash: &'a dyn Fn(&mut dyn Host) -> Result<String, String>,
}

fn attempts_loop(a: Attempts) -> Result<i32, Failure> {
    let Attempts { shared, plan, p, st, available, why, expected, names: (session_file, branch), files: (prompt_file, result_file, ask_file, answer_prefix, record_file, answer_file, drafts), memo, base, base_commit, main_before, record, decisions, owner, body, requested, sample_every, sample_at, me, main_hash } = a;
    let (run, handoff, issue, worktree, cfg) = (plan.run, plan.handoff, plan.issue, plan.worktree, plan.cfg);
    let host = || std::cell::RefMut::map(shared.borrow_mut(), |h| &mut **h);
    let harness_folder = format!("{worktree}/.harness");
    let real = real_path(run).map_err(other)?;
    assert_plain(worktree, &expected(&real), &format!("worktrees/{handoff}/issue-{issue}"))?;
    for probe in [".claude/probe", "CLAUDE.md", "AGENTS.md", "CLAUDE.local.md", ".mcp.json", ".harness/probe"] {
        if git(&mut *host(), worktree, &["check-ignore", "-q", "--no-index", "--", probe], Some(&p.env)).is_err() {
            return Err(other(format!("git exclude가 {probe}을(를) 무시하지 않습니다. 시작하지 않습니다.")));
        }
    }
    std::fs::create_dir_all(&harness_folder).map_err(other)?;
    if std::fs::symlink_metadata(&harness_folder).map_err(other)?.file_type().is_symlink() {
        return Err(other(".harness가 링크입니다."));
    }

    let number = |name: &str, or: f64| host().value(name).and_then(|v| v.as_f64()).unwrap_or(or);
    let (timeout_ms, stall_ms) = (number("timeoutMs", DEFAULT_TIMEOUT_MS), number("stallMs", DEFAULT_STALL_MS));
    let ask_poll = Duration::from_millis(number("askPollMs", 500.0) as u64);
    let retries = cfg.get("workerRetries").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let attempts_max = retries + 1.0;
    let mut failures: Vec<String> = Vec::new();
    let mut attempts: u64 = 0;
    let mut ok = false;
    // 지정 모델과 실제 모델: 실제 모델은 러너 출력에서 읽은 값이다
    let (mut observed_model, mut observed_trace) = (Value::Null, Value::Null);
    let mut live_asked: u32 = 0;
    let result = |p: &Prepared, live_asked: u32, extra: Value| -> String {
        let mut out = json!({ "handoff": handoff, "issue": issue, "model": p.model, "requestedModel": requested });
        if let Some(from) = p.chosen.get("replacedFrom").filter(|v| truthy(Some(v))) {
            out["replacedFrom"] = from.clone();
            out["replacedReason"] = p.chosen.get("reason").cloned().unwrap_or(Value::Null);
            if let Some(skipped) = p.chosen.get("skipped") {
                out["skipped"] = skipped.clone();
            }
        }
        let set = |k: &str| p.runner.get(k).filter(|v| !v.is_null()).cloned();
        out["modelId"] = p.model_id.clone().filter(|v| !v.is_null()).or_else(|| set("modelId")).unwrap_or(Value::Null);
        if truthy(p.runner.get("tiers")) {
            out["difficulty"] = json!(plan.difficulty.unwrap_or("모름(기본 모델)"));
        }
        out["via"] = set("via").unwrap_or_else(|| json!("direct"));
        out["cli"] = json!(p.cli);
        if truthy(p.runner.get("temporary")) {
            out["temporary"] = p.runner["temporary"].clone();
        }
        out["isolation"] = isolation(&p.cli);
        out["worktree"] = json!(format!("worktrees/{handoff}/issue-{issue}"));
        out["liveQuestions"] = json!(live_asked);
        for (k, v) in extra.as_object().into_iter().flatten() {
            out[k] = v.clone();
        }
        out.to_string()
    };
    let guard_before = protected_snapshot(&mut *host(), run, plan.harness_dir, memo)?;
    let mut stalled_models: Vec<String> = Vec::new();
    let mut target_changed = false;
    let mut breach: Option<Vec<String>> = None;
    // 러너를 띄우기 직전에 start 한 줄
    let mut start = json!({ "event": "start", "issue": issue, "requestedModel": requested, "model": p.model, "base": base, "baseCommit": base_commit, "mainBefore": main_before });
    if let Some(from) = p.chosen.get("replacedFrom").filter(|v| truthy(Some(v))) {
        start["replacedFrom"] = from.clone();
        start["replacedReason"] = p.chosen.get("reason").cloned().unwrap_or(Value::Null);
    }
    log_worker(run, handoff, start);
    st.log_end = Some((run.into(), handoff.into(), issue));
    st.model = p.model.clone();
    let mut asked: Option<String> = None; // 질문은 실패가 아니다: 시도를 더 쓰지 않고 멈춘다
    while (attempts as f64) < attempts_max && !ok && breach.is_none() && asked.is_none() {
        if is_stopped(run, handoff) {
            return Ok(3);
        }
        attempts += 1;
        st.attempts = attempts;
        let _ = std::fs::remove_file(result_file);
        let _ = std::fs::remove_file(format!("{worktree}/{QUESTION_REL}"));
        let _ = std::fs::remove_file(ask_file);
        let doc = worker_doc(plan.home)?;
        std::fs::write(prompt_file, input_text(&doc, issue, worktree, body, &failures, &decisions, owner)).map_err(other)?;
        let (mut args, mut env) = (p.args.clone(), p.env.clone());
        let mut guard_files: Option<[String; 3]> = None;
        let real_agy = |m: &str| cli_of(cfg, m).as_deref() == Some("agy") && command_of(cfg, m).as_deref() == Some("agy");
        if p.cli == "agy" {
            // 앞 시도 때 심긴 설정 폴더가 있으면 띄우지 않는다: 그 안의 훅은 샌드박스 밖에서 돈다
            let planted: Vec<String> = agy_dirs_in(worktree).into_iter().map(str::to_string).collect();
            if !planted.is_empty() {
                failures.push(one_line(&format!("시도 {attempts} 실패: 워크트리에 {} 폴더가 있어 agy를 띄우지 않았습니다. 다시 시도하지 않습니다.", planted.join(", "))));
                breach = Some(planted);
                break;
            }
            // 시도 사이에 agy가 스스로 올라갈 수 있다
            if real_agy(&p.model) {
                if let Some(stale) = agy_refusal(run, &|| agy_version(plan.merged, plan.merged)) {
                    failures.push(one_line(&format!("시도 {attempts} 실패: {stale}")));
                    break;
                }
            }
            let git_path = |flag: &str| git(&mut *host(), worktree, &["rev-parse", "--path-format=absolute", flag], Some(&p.env)).map(|o| fwd(js_trim(&o)));
            let (common, dir) = (git_path("--git-common-dir")?, git_path("--git-dir")?);
            let agy_home = format!("{run}/handoffs/{handoff}/agy-home-{issue}");
            st.agy_home = Some(agy_home.clone());
            let made = build_agy_home(&AgyHome { home: &agy_home, worktree, git_common_dir: &common, git_dir: &dir, branch, harness_dir: plan.home, answers_dir: drafts, exclude_file: plan.exclude_file, ask_env: plan.ask_env })?;
            args = as_stream_json(&p.args);
            args.extend(["--settings".to_string(), made.settings_file, "--print".into(), format!("{prompt_file} 파일을 읽고 그 지시대로 작업하세요.")]);
            env.extend(made.env);
            guard_files = Some(made.guard_files);
        }
        let guard_hash = |files: &[String; 3]| files.iter().map(|f| sha256_file(f).unwrap_or_else(|_| "없음".into())).collect::<Vec<_>>().join(",");
        let before_guard = guard_files.as_ref().map(&guard_hash);
        let mut observer = Observer::new(&p.cli);
        let mut hooks = WorkerHooks {
            host: shared,
            session_file,
            run,
            handoff,
            ask_file,
            ask_rel: format!("worktrees/{handoff}/issue-{issue}/{ASKING_REL}"),
            answer_prefix,
            issue,
            me,
            ask_poll,
            ask_at: Instant::now(),
            announced: None,
            asked_count: &mut live_asked,
            sampler: st.sampler.as_mut(),
            sample_every,
            sample_at: &mut *sample_at,
        };
        let spec = Runner { bin: &p.bin, args: &args, cwd: worktree, env: &env, prompt: &p.prompt, timeout_ms, stall_ms, ask_file };
        // on_pid에서 적은 pid를 끝에 지워야 해서 감싼다
        let mut tracked = Tracked { inner: &mut hooks, pid: None };
        let r = run_runner(spec, &mut observer, &mut tracked);
        let pid = tracked.pid;
        let _ = std::fs::remove_file(ask_file);
        if hooks.announced.is_some() {
            host().on_answered(); // 러너가 답을 받기 전에 끝났다
        }
        if let Some(pid) = pid {
            release_pid(session_file, pid, me);
        }
        if let Some(message) = &r.spawn_error {
            return Err(other(format!("러너를 시작할 수 없습니다: {message}. HARNESS_CLAUDE_BIN(.exe 또는 .js/.mjs)이나 runners 설정을 확인하세요.")));
        }
        if is_stopped(run, handoff) {
            return Ok(3);
        }
        let log_text = if p.cli == "agy" { read_capped(plan.log_file) } else { String::new() };
        let o = observer.finish(Some(&log_text));
        observed_model = o.get("model").cloned().unwrap_or(Value::Null);
        observed_trace = o.get("trace").cloned().unwrap_or(Value::Null);
        let mut reason: Option<String> = None;
        let all_changed = protected_changes(&guard_before, &protected_snapshot(&mut *host(), run, plan.harness_dir, memo)?);
        // 사용자가 하달 중에 자기 저장소에서 일하는 것은 정상이다: 경고로만 남긴다
        target_changed |= all_changed.iter().any(|c| c == TARGET_STATUS);
        let mut changed: Vec<String> = all_changed.into_iter().filter(|c| c != TARGET_STATUS).collect();
        if let Some(files) = &guard_files {
            let committed: Vec<String> = git(&mut *host(), worktree, &["log", "--name-only", "--pretty=format:", &format!("{base_commit}..refs/heads/{branch}")], Some(&p.env))
                .map(|out| out.split('\n').flat_map(|f| js_trim(f).to_lowercase().split('/').map(str::to_string).collect::<Vec<_>>()).filter(|s| AGY_DIRS.contains(&s.as_str())).collect())
                .unwrap_or_default();
            let mut extra: Vec<String> = Vec::new();
            for d in agy_dirs_in(worktree).into_iter().map(str::to_string).chain(committed) {
                if !extra.contains(&d) {
                    extra.push(d);
                }
            }
            changed.extend(extra);
            if Some(guard_hash(files)) != before_guard {
                changed.push("agy 안전장치 파일".into());
            }
            for d in AGY_DIRS {
                let _ = std::fs::remove_dir(format!("{worktree}/{d}"));
            }
        }
        let code_failed = r.code != 0;
        if !changed.is_empty() {
            let shown: Vec<&str> = changed.iter().take(5).map(String::as_str).collect();
            let more = if changed.len() > 5 { format!(" 외 {}개", changed.len() - 5) } else { String::new() };
            reason = Some(format!("작업 폴더 밖의 보호 대상이 바뀌었습니다({}{more}). 다시 시도하지 않습니다.", shown.join(", ")));
            breach = Some(changed);
        } else if r.stalled {
            reason = Some(format!("러너가 {}분 동안 아무것도 출력하지 않아 종료했습니다(제공사 혼잡·응답 없음일 수 있음, 모델 {}).", (stall_ms / 60000.0 + 0.5).floor(), p.model));
        } else if !observed_model.is_null() && !model_matches(&p.model, observed_model.as_str()) {
            reason = Some(format!("실제 모델({})이 지정한 모델({})과 다릅니다.", one_line(&js_str(Some(&observed_model))), p.model));
        } else if r.timed_out {
            reason = Some("시간 초과로 러너를 종료했습니다.".into());
        } else if code_failed {
            reason = Some(format!("러너가 종료 코드 {}로 끝났습니다.", r.code));
        } else {
            // 질문 파일이 있으면 결과 파일보다 먼저 본다
            match read_question(worktree, issue)? {
                Some(Ok(text)) => asked = Some(text),
                Some(Err(why)) => reason = Some(why),
                None => {
                    let mut env = p.env.clone();
                    env.insert("GIT_NO_REPLACE_OBJECTS".into(), "1".into());
                    reason = check_result(&mut *host(), worktree, issue, base_commit, &format!("refs/heads/{branch}"), &env)?;
                }
            }
        }
        if let (Some(why), Some(denied)) = (&reason, o.get("denied").and_then(Value::as_array).filter(|d| !d.is_empty())) {
            let listed: Vec<String> = denied.iter().map(|d| js_str(Some(d))).collect();
            reason = Some(format!("{why} agy가 권한이 없는 도구를 거부했습니다({}). 안전장치 훅이 답하지 못했을 수 있습니다.", utf16_prefix(&one_line(&listed.join(", ")), 80)));
        }
        // 러너가 제공사 오류를 내고 끝났으면 그 오류를 이유에 붙인다
        let provider = o.get("error").filter(|e| reason.is_some() && !r.stalled && truthy(Some(e))).map(|e| utf16_prefix(&one_line(&js_str(Some(e))), 160));
        if let (Some(why), Some(error)) = (&reason, &provider) {
            reason = Some(format!("{why} 제공사 오류: {error}"));
        }
        if asked.is_some() {
            break;
        }
        match reason {
            None => ok = true,
            Some(why) => failures.push(one_line(&format!("시도 {attempts} 실패: {why}"))),
        }
        // 멈추거나 제공사 오류로 실패한 모델은 다시 쓰지 않고 다음 모델로 넘긴다
        if (r.stalled || provider.is_some()) && breach.is_none() {
            if !stalled_models.contains(&p.model) {
                stalled_models.push(p.model.clone());
            }
            let still = |m: &str| !stalled_models.iter().any(|s| s == m) && available(m);
            match resolve_model(Some(&json!(requested)), cfg, &still, public_ok_of(body), why) {
                Ok(mut next) => {
                    if js_str(next.get("model")) != p.model {
                        next["replacedFrom"] = json!(requested);
                        next["reason"] = json!(format!("{} 응답 없음·제공사 오류", stalled_models.join(", ")));
                        match prepare(plan, next) {
                            Ok(ready) => {
                                *p = ready;
                                st.model = p.model.clone();
                            }
                            Err(Failure::Config(_)) => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
                Err(_) => {}
            }
        }
    }
    let main_after = main_hash(&mut *host()).map(Value::from).unwrap_or(Value::Null);
    // 쓴 답은 지운다
    if record.is_some() {
        let _ = std::fs::remove_file(answer_file);
    }
    if let Some(text) = &asked {
        let round = record.and_then(|r| r.get("rounds")).and_then(Value::as_u64).unwrap_or(0) + 1;
        if round <= MAX_QUESTIONS {
            // 질문 기록은 handoffs/ 아래에 둔다. 질문 본문은 출력하지 않고 경로만 낸다
            let saved = json!({ "issue": issue, "requestedModel": requested, "base": base, "baseCommit": base_commit, "rounds": round, "question": utf16_prefix(text, MAX_QUESTION_BYTES as usize), "decisions": decisions, "at": now_iso() });
            super::write_pretty(record_file, &saved)?;
            let line = result(p, live_asked, json!({ "status": "결정필요", "attempts": attempts, "failures": failures, "question": format!("worktrees/{handoff}/issue-{issue}/{QUESTION_REL}"), "round": round, "mainBefore": main_before, "mainAfter": main_after, "commit": Value::Null, "actualModel": observed_model }));
            host().write(&line);
            st.log_end(json!({ "status": "결정필요", "actualModel": observed_model, "mainAfter": main_after }));
            return Ok(QUESTION_EXIT);
        }
        failures.push(one_line(&format!("시도 {attempts}: 질문 한도({MAX_QUESTIONS}번)를 넘어 더 묻지 않습니다. 이슈의 목표·기준을 고쳐 새 하달로 다시 시켜야 합니다.")));
    }
    let _ = std::fs::remove_file(record_file);
    let commit = if ok { git(&mut *host(), memo, &["rev-parse", "--verify", &format!("refs/heads/{branch}")], None).map(|o| Value::from(js_trim(&o))).unwrap_or(Value::Null) } else { Value::Null };
    let status = if ok { "완료" } else { "막힘" };
    let mut extra = json!({ "status": status, "attempts": attempts, "failures": failures, "mainBefore": main_before, "mainAfter": main_after, "commit": commit, "actualModel": observed_model, "modelTrace": observed_trace });
    if let Some(b) = &breach {
        extra["outsideChanges"] = json!(b);
    }
    if target_changed {
        extra["targetProjectChanged"] = json!(true);
    }
    let line = result(p, live_asked, extra);
    host().write(&line);
    st.log_end(json!({ "status": status, "actualModel": observed_model, "mainAfter": main_after }));
    Ok(if ok { 0 } else { 1 })
}

/// on_pid가 받은 pid를 기억한다.
struct Tracked<'a> {
    inner: &'a mut dyn Hooks,
    pid: Option<u32>,
}
impl Hooks for Tracked<'_> {
    fn on_pid(&mut self, pid: u32) -> Result<(), Failure> {
        self.pid = Some(pid);
        self.inner.on_pid(pid)
    }
    fn on_tick(&mut self) {
        self.inner.on_tick();
    }
    fn on_signal(&mut self, pid: u32) {
        self.inner.on_signal(pid);
    }
}
