//! operator/run-reviewer.mjs: 리뷰어(Jev) 실행. 결과 보고서 판정과 조언 판정.
//! 종료 코드: 0 판정함, 2 입력 오류, 4 제안문이 바뀜, 5 게시·기록 실패, 6 Jev 실패, 7 거부 2회 한도.
use crate::jsx::{get, is_js_ws, js_str, js_trim, str_or_empty, truthy};
use crate::policy::norm_path;
use crate::port::config::load_operator_config;
use crate::port::exec::{exec_file, Env, Opts};
use crate::port::github_flow::one_line;
use crate::port::host::Host;
use crate::port::jev::{find_jev_key, KEY_NAME};
use crate::port::jev_review::{decide, issue_criteria, parse_questions, proposal_problems, proposal_questions, report_problems, report_questions, Context, FileCheck, Questions};
use crate::port::launch::{fwd, real_path, tmp_dir};
use crate::port::protocol::{ACTUAL_WORKER_MODEL, ALLOWED_COMMIT, FIX_SELF, REPORT_HEAD, REVIEWER_MODEL, VERDICT_ALLOW, VERDICT_REJECT, WORKER_MODEL};
use crate::port::sys;
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::LazyLock;

const REVIEWER_TYPE: &str = "jev";
const ADVICE_LIMIT: usize = 2;
const MAX_ADVICE_CHARS: usize = 16000;
const WORKER_TYPES: [&str; 4] = ["claude", "gemini", "muse", "opencode"];
const USAGE: &str = "사용법: --issue <번호> [--worker-model claude|gemini|muse] 또는 --advice <제안문 파일> --advice-id <id>";

static ADVICE_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$").expect("regex"));
static ADVICE_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$").expect("regex"));
static HANDOFF_DIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h([1-9][0-9]*)$").expect("regex"));
static ISSUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[1-9][0-9]{0,8}$").expect("regex"));
static HASH_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^커밋 해시: ([0-9a-f]{40})[ \t]*$").expect("regex"));
static REPO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("regex"));

/// (종료 코드, 사유). 원본의 fail().
type Fail = (i32, String);
fn input(m: impl Into<String>) -> Fail {
    (2, m.into())
}

fn crlf_lines(text: &str) -> Vec<&str> {
    let parts: Vec<&str> = text.split('\n').collect();
    let last = parts.len() - 1;
    parts.into_iter().enumerate().map(|(i, l)| if i < last { l.strip_suffix('\r').unwrap_or(l) } else { l }).collect()
}

/// 이 이슈의 워커 워크트리 중 하달 번호가 가장 큰 것.
fn find_issue_worktree(run: &str, issue: u64) -> Option<String> {
    let mut handoffs: Vec<(u128, String)> = std::fs::read_dir(format!("{run}/worktrees"))
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let n = HANDOFF_DIR.captures(&name)?[1].parse().unwrap_or(u128::MAX);
            Some((n, name))
        })
        .collect();
    handoffs.sort_by(|a, b| b.0.cmp(&a.0));
    handoffs.into_iter().map(|(_, h)| format!("{run}/worktrees/{h}/issue-{issue}")).find(|d| Path::new(d).exists())
}

/// 가장 최근 `## 결과 보고서` 댓글: (본문, 커밋 해시)
fn latest_report(comments: Option<&Value>) -> Option<(String, Option<String>)> {
    for c in comments.and_then(Value::as_array)?.iter().rev() {
        let body = get(c, "body").and_then(Value::as_str).unwrap_or("");
        if !crlf_lines(body)[0].starts_with(REPORT_HEAD) {
            continue;
        }
        let lines: Vec<&str> = crlf_lines(body).into_iter().filter(|l| l.starts_with("커밋 해시:")).collect();
        let hash = (lines.len() == 1).then(|| HASH_LINE.captures(lines[0]).map(|m| m[1].to_string())).flatten();
        return Some((body.to_string(), hash));
    }
    None
}

/// 판정 댓글에 적는 워커 타입.
fn worker_type_of(body: &str, comments: Option<&Value>) -> Option<String> {
    let report = comments.and_then(|c| latest_report(Some(c)));
    let field = |key: &str| Regex::new(&format!(r"^[ \t]*(?:[-*][ \t]+)?{}[ \t]*:", regex::escape(key))).expect("regex");
    let actual: Vec<String> = report.as_ref().map(|(b, _)| crlf_lines(b).into_iter().filter(|l| field(ACTUAL_WORKER_MODEL).is_match(l)).map(str::to_string).collect()).unwrap_or_default();
    if actual.len() > 1 {
        return None;
    }
    let (text, key) = match actual.first() {
        Some(l) => (l.as_str(), ACTUAL_WORKER_MODEL),
        None => (body, WORKER_MODEL),
    };
    let re = Regex::new(&format!(r"^[ \t]*(?:[-*][ \t]+)?{}[ \t]*:[ \t]*`?([A-Za-z][A-Za-z0-9._-]*)`?", regex::escape(key))).expect("regex");
    let found = text.split(['\n', '\r', '\u{2028}', '\u{2029}']).find_map(|l| re.captures(l).map(|m| m[1].to_string()))?;
    WORKER_TYPES.contains(&found.as_str()).then_some(found)
}

enum Mode {
    Issue { issue: u64, worker_model: Option<String> },
    Advice { file: String, id: String },
}

fn parse_args(argv: &[String]) -> Result<Mode, Fail> {
    let usage = |m: String| input(format!("인자 오류: {m}"));
    let mut seen: std::collections::HashMap<&str, &str> = Default::default();
    for pair in argv.chunks(2) {
        let flag = pair[0].as_str();
        if !["--issue", "--worker-model", "--advice", "--advice-id"].contains(&flag) {
            let shown = crate::jsx::utf16_prefix(&serde_json::to_string(flag).expect("string"), 40);
            return Err(usage(format!("알 수 없는 인자입니다: {shown}. {USAGE}")));
        }
        if seen.contains_key(flag) {
            return Err(usage(format!("인자 {flag}가 두 번 이상 있습니다.")));
        }
        let Some(value) = pair.get(1) else { return Err(usage(format!("인자 {flag}에 값이 필요합니다."))) };
        seen.insert(flag, value);
    }
    if seen.contains_key("--advice") || seen.contains_key("--advice-id") {
        if seen.contains_key("--issue") || seen.contains_key("--worker-model") {
            return Err(usage(format!("--advice와 --issue·--worker-model은 같이 쓸 수 없습니다. {USAGE}")));
        }
        let (Some(file), Some(id)) = (seen.get("--advice"), seen.get("--advice-id")) else { return Err(usage("조언 판정에는 --advice와 --advice-id가 모두 필요합니다.".into())) };
        if !ADVICE_ID.is_match(id) {
            return Err(usage("--advice-id는 영문·숫자로 시작하는 64자 이하의 영문·숫자·점·밑줄·붙임표여야 합니다.".into()));
        }
        return Ok(Mode::Advice { file: file.to_string(), id: id.to_string() });
    }
    let Some(issue) = seen.get("--issue") else { return Err(usage(format!("인자 --issue가 필요합니다. {USAGE}"))) };
    if !ISSUE.is_match(issue) {
        return Err(usage("--issue는 양의 정수 이슈 번호여야 합니다.".into()));
    }
    let worker_model = seen.get("--worker-model").map(|s| s.to_string());
    if worker_model.as_ref().is_some_and(|w| !WORKER_TYPES.contains(&w.as_str())) {
        return Err(usage(format!("--worker-model은 {} 중 하나여야 합니다.", WORKER_TYPES.join(", "))));
    }
    Ok(Mode::Issue { issue: issue.parse().expect("확인한 숫자"), worker_model })
}

fn load_harness(run: &str, host: &dyn Host) -> Result<Value, Fail> {
    if let Some(h) = host.value("harness") {
        return Ok(h);
    }
    let file = format!("{run}/harness.json");
    if !Path::new(&file).exists() {
        return Err(input(format!("실행 폴더에 harness.json이 없습니다: {run}")));
    }
    super::read_json(&file).map_err(input)
}

fn config_of(run: &str, host: &dyn Host) -> Result<Value, Fail> {
    match host.value("cfg") {
        Some(c) => Ok(c),
        None => load_operator_config(&format!("{}/operator/operator.config.json", host.harness_dir()), Some(run)).map_err(|m| input(format!("설정 오류: {m}"))),
    }
}

fn questions_doc(host: &dyn Host) -> Result<Questions, Fail> {
    let file = format!("{}/reviewer/AGENT.md", host.harness_dir());
    let text = std::fs::read(&file).map_err(|e| input(e.to_string()))?;
    parse_questions(&String::from_utf8_lossy(&text)).map_err(input)
}

struct Verdict {
    allow: bool,
    reasons: Vec<String>,
    table: Option<Vec<String>>,
    model: String,
}
impl Verdict {
    fn word(&self) -> &'static str {
        if self.allow {
            "허용"
        } else {
            "거부"
        }
    }
}

/// 코드 검사를 통과했으면 Jev에 묻고 결정한다.
fn judge(problems: &[String], questions: &Value, state: Value, ctx: &Context, cfg: &Value, env: &Env, run: &str, host: &mut dyn Host) -> Result<Verdict, Fail> {
    if !problems.is_empty() {
        let report = matches!(ctx, Context::Report(_));
        let reasons = problems.iter().map(|p| if report { format!("- {FIX_SELF} {p}") } else { format!("- {p}") }).collect();
        return Ok(Verdict { allow: false, reasons, table: None, model: "호출 안 함: 코드 검사에서 거부".into() });
    }
    let key = match host.value("jevKey") {
        Some(k) => truthy(Some(&k)).then(|| js_str(Some(&k))),
        None => {
            let mut all = super::process_env();
            all.extend(env.clone());
            find_jev_key(&all, Some(run), Some(&host.harness_dir())).map_err(input)?.map(|(k, _)| k)
        }
    };
    let Some(key) = key else { return Err(input(format!("{KEY_NAME}가 없습니다. 환경 변수나 실행 폴더의 .env에 넣으세요(값은 출력하지 않습니다)."))) };
    let jev = cfg.get("jev").cloned().unwrap_or(Value::Null);
    let res = super::ask_jev_through(host, &jev, &key, &state, questions).map_err(|(is_jev, m)| (if is_jev { 6 } else { 2 }, m))?;
    let d = decide(res.get("answers").unwrap_or(&Value::Null), questions, &jev, ctx).map_err(input)?;
    Ok(Verdict { allow: d.allow, reasons: d.reasons, table: Some(d.table), model: js_str(res.get("model")) })
}

fn read_advice_log(file: &str) -> Result<Vec<Value>, Fail> {
    if !Path::new(file).exists() {
        return Ok(Vec::new());
    }
    let text = String::from_utf8_lossy(&std::fs::read(file).map_err(|e| input(e.to_string()))?).into_owned();
    let mut out = Vec::new();
    for (i, line) in crlf_lines(&text).into_iter().enumerate() {
        if js_trim(line).is_empty() {
            continue;
        }
        let e: Value = serde_json::from_str(line).map_err(|_| input(format!("실행 기록의 {}번째 줄이 JSON이 아닙니다: {file}", i + 1)))?;
        if !e.is_object() {
            return Err(input(format!("실행 기록의 {}번째 줄이 객체가 아닙니다: {file}", i + 1)));
        }
        out.push(e);
    }
    Ok(out)
}

/// 제안문은 리뷰어 전용 폴더 바로 아래의 일반 파일이고 실제 경로도 그 안이어야 한다.
fn check_proposal_path(run: &str, given: &str) -> Result<String, Fail> {
    let inbox = format!("{run}/reviewer-inbox");
    let file = fwd(&std::path::absolute(if given.is_empty() { "." } else { given }).map_err(|e| input(e.to_string()))?.to_string_lossy());
    let split = |p: &str| p.rsplit_once('/').map(|(d, n)| (d.to_string(), n.to_string())).unwrap_or_default();
    let (dir, name) = split(&file);
    if norm_path(&dir) != norm_path(&inbox) || !ADVICE_NAME.is_match(&name) {
        return Err(input(format!("제안문 파일은 리뷰어 전용 폴더({inbox}/) 바로 아래에 있어야 하고, 이름은 영문·숫자·점·밑줄·붙임표만 씁니다: {}", one_line(given))));
    }
    let missing = || input(format!("제안문 파일이 없습니다: {file}"));
    let real = fwd(&real_path(&file).map_err(|_| missing())?);
    let real_inbox = fwd(&real_path(&inbox).map_err(|_| missing())?);
    if norm_path(&split(&real).0) != norm_path(&real_inbox) {
        return Err(input(format!("제안문 파일의 실제 경로가 리뷰어 전용 폴더 밖입니다: {real}")));
    }
    if !std::fs::metadata(&real).is_ok_and(|m| m.is_file()) {
        return Err(input(format!("제안문 경로가 일반 파일이 아닙니다: {file}")));
    }
    Ok(file)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn advice(given: &str, id: &str, env: &Env, host: &mut dyn Host) -> Result<i32, Fail> {
    let run = absolute_run(env)?;
    load_harness(&run, host)?;
    let file = check_proposal_path(&run, given)?;
    let log_file = host.value("adviceLog").map(|v| js_str(Some(&v))).unwrap_or_else(|| format!("{run}/advice-log.jsonl"));
    let log = read_advice_log(&log_file)?;
    let mine: Vec<&Value> = log.iter().filter(|e| get(e, "adviceId").and_then(Value::as_str) == Some(id)).collect();
    let rejected = mine.iter().filter(|e| get(e, "verdict").and_then(Value::as_str) == Some("거부")).count();
    if rejected >= ADVICE_LIMIT {
        host.write(&format!("같은 조언(--advice-id {id})이 이미 {rejected}번 거부되어 더 판정하지 않습니다. 코디네이터가 실행 기록({log_file})의 해시와 거부 이유로 사용자에게 물어야 합니다."));
        return Ok(7);
    }
    let attempt = mine.len() + 1;
    let bytes = std::fs::read(&file).map_err(|e| input(e.to_string()))?;
    let Ok(text) = std::str::from_utf8(&bytes) else { return Err(input(format!("제안문이 UTF-8 글이 아닙니다: {file}"))) };
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    if js_trim(text).is_empty() {
        return Err(input(format!("제안문이 비어 있습니다: {file}")));
    }
    let length = text.encode_utf16().count();
    if length > MAX_ADVICE_CHARS {
        return Err(input(format!("제안문이 너무 깁니다({length}자, 한도 {MAX_ADVICE_CHARS}자). 나누어 판정받으세요.")));
    }
    let sha = sha256_hex(&bytes);
    let cfg = config_of(&run, host)?;
    let (units, problems) = proposal_problems(text);
    let questions = if problems.is_empty() { proposal_questions(&questions_doc(host)?, &units) } else { json!({}) };
    let v = judge(&problems, &questions, json!({ "proposal": text }), &Context::Advice(&units), &cfg, env, &run, host)?;
    if !std::fs::read(&file).is_ok_and(|now| sha256_hex(&now) == sha) {
        return Err((4, "결과를 인정하지 않습니다: 판정하는 동안 제안문 파일이 바뀌었거나 없어졌습니다.".into()));
    }
    let reviewer = format!("{REVIEWER_TYPE} ({})", v.model);
    let reasons = (!v.allow).then(|| v.reasons.join("\n"));
    let name = file.rsplit('/').next().unwrap_or("");
    let mut entry = json!({ "time": sys::iso_from_ms(sys::now_ms()), "file": name, "adviceId": id, "sha256": sha, "verdict": v.word() });
    if let Some(r) = &reasons {
        entry["reasons"] = json!(r);
    }
    entry["malformed"] = json!(false);
    entry["reviewer"] = json!(reviewer);
    entry["attempt"] = json!(attempt);
    let handoff = v.allow.then(|| format!("{run}/handoffs/advice-{}.md", &sha[..8]));
    let recorded = (|| -> std::io::Result<()> {
        if let Some(h) = &handoff {
            std::fs::create_dir_all(format!("{run}/handoffs"))?;
            std::fs::write(h, &bytes)?;
        }
        use std::io::Write;
        std::fs::OpenOptions::new().create(true).append(true).open(&log_file)?.write_all(format!("{entry}\n").as_bytes())
    })();
    recorded.map_err(|e| (5, format!("판정을 기록하지 못했습니다: {}", one_line(&e.to_string()))))?;
    std::fs::remove_file(&file).map_err(|e| (5, format!("판정은 기록했지만 제안문을 지우지 못했습니다: {}", one_line(&e.to_string()))))?;
    let tail = format!("모델: {reviewer} | 시도: {attempt}/{ADVICE_LIMIT}");
    match handoff {
        Some(h) => host.write(&format!("리뷰어 판정: 허용 | 허용된 조언: {sha} | 전달 파일: {h} | 조언 id: {id} | {tail}")),
        None => {
            let mut lines = vec![format!("리뷰어 판정: 거부 | {tail}"), reasons.unwrap_or_default()];
            if rejected + 1 >= ADVICE_LIMIT {
                lines.push(format!("같은 조언(--advice-id {id})이 {ADVICE_LIMIT}번 거부되었습니다. 더 판정받을 수 없으니 코디네이터에게 알리세요. 코디네이터가 사용자에게 묻습니다."));
            }
            host.write(&lines.join("\n"));
        }
    }
    Ok(0)
}

fn absolute_run(env: &Env) -> Result<String, Fail> {
    Ok(fwd(&std::path::absolute(super::run_dir(env)).map_err(|e| input(e.to_string()))?.to_string_lossy()))
}

/// git -C <폴더> … (출력은 다듬지 않는다). 시험의 가짜가 있으면 그것.
fn git(host: &mut dyn Host, cwd: &str, args: &[&str]) -> Result<String, String> {
    if host.injected("git") {
        return host.call("git", json!([args])).map(|v| str_or_empty(Some(&v))).map_err(String::from);
    }
    let mut full = vec!["-C".to_string(), cwd.to_string(), "-c".into(), "core.fsmonitor=false".into()];
    full.extend(args.iter().map(|a| a.to_string()));
    exec_file("git", &full, Opts::default()).map_err(|e| e.stderr)
}

struct CommitFiles<'a> {
    host: &'a mut dyn Host,
    cwd: String,
    hash: String,
    names: Option<std::collections::HashSet<String>>,
}
impl FileCheck for CommitFiles<'_> {
    fn exists(&mut self, path: &str) -> bool {
        git(self.host, &self.cwd, &["cat-file", "-e", &format!("{}:{path}", self.hash)]).is_ok()
    }
    fn by_name(&mut self, name: &str) -> bool {
        if self.names.is_none() {
            let out = git(self.host, &self.cwd, &["ls-tree", "-r", "--name-only", "-z", &self.hash]).unwrap_or_default();
            self.names = Some(out.split('\0').filter(|f| !f.is_empty()).map(|f| f.rsplit('/').next().unwrap_or(f).to_string()).collect());
        }
        self.names.as_ref().is_some_and(|n| n.contains(name))
    }
}

/// defaultGh는 HARNESS_GH_BIN을 보지 않고 gh를 부른다(원본과 같다).
fn gh(host: &mut dyn Host, env: &Env, args: &[&str]) -> Result<String, String> {
    if host.injected("gh") {
        return host.call("gh", json!([args])).map(|v| str_or_empty(Some(&v))).map_err(String::from);
    }
    let mut all = super::process_env();
    all.extend(env.clone());
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    exec_file("gh", &args, Opts { env: Some(&all), ..Default::default() }).map_err(|e| format!("Command failed: gh {}\n{}", args.join(" "), e.stderr))
}

fn report(issue: u64, worker_model: Option<String>, env: &Env, host: &mut dyn Host) -> Result<i32, Fail> {
    let run = absolute_run(env)?;
    let hj = load_harness(&run, host)?;
    let repo = hj.get("designatedRepo").and_then(Value::as_str).filter(|r| REPO.is_match(r));
    let Some(repo) = repo.map(str::to_string) else { return Err(input("harness.json의 designatedRepo가 owner/name 모양이 아닙니다.")) };
    let cfg = config_of(&run, host)?;
    let data: Value = if host.injected("fetchIssue") {
        host.call("fetchIssue", json!([issue])).map_err(|e| input(e.message))?
    } else {
        let out = gh(host, env, &["issue", "view", &issue.to_string(), "--repo", &repo, "--json", "body,comments"]).map_err(input)?;
        serde_json::from_str(&out).map_err(|e| input(e.to_string()))?
    };
    let Some(body) = get(&data, "body").and_then(Value::as_str) else { return Err(input(format!("이슈 #{issue}의 본문을 가져오지 못했습니다."))) };
    let comments = get(&data, "comments");
    let Some((report, hash)) = latest_report(comments) else { return Err(input(format!("이슈 #{issue}에 결과 보고서(`{REPORT_HEAD}`로 시작하는 댓글)가 없습니다."))) };
    let worker_type = worker_model.or_else(|| worker_type_of(body, comments));

    // 근거 파일은 보고서 커밋에서 확인한다(이 이슈의 워커 워크트리, 없으면 대상 프로젝트)
    let review_cwd = fwd(&host
        .value("reviewCwd")
        .filter(|v| !v.is_null())
        .map(|v| js_str(Some(&v)))
        .or_else(|| find_issue_worktree(&run, issue))
        .or_else(|| hj.get("targetProject").filter(|v| !v.is_null()).map(|v| js_str(Some(v))))
        .unwrap_or_else(|| run.clone()));
    let checkable = hash.as_ref().filter(|h| git(host, &review_cwd, &["cat-file", "-e", &format!("{h}^{{commit}}")]).is_ok()).cloned();
    let criteria = issue_criteria(body);
    let mut problems = match &checkable {
        Some(h) => {
            let mut files = CommitFiles { host: &mut *host, cwd: review_cwd.clone(), hash: h.clone(), names: None };
            report_problems(&report, hash.as_deref(), criteria.as_deref(), Some(&mut files))
        }
        None => report_problems(&report, hash.as_deref(), criteria.as_deref(), None),
    };
    if checkable.is_none() && hash.is_some() {
        problems.push("보고서의 커밋이 작업 폴더의 저장소에 없어 근거 파일을 확인할 수 없습니다.".into());
    }
    let listed = criteria.unwrap_or_default();
    let questions = if problems.is_empty() { report_questions(&questions_doc(host)?, &listed) } else { json!({}) };
    let v = judge(&problems, &questions, json!({ "report": report }), &Context::Report(&listed), &cfg, env, &run, host)?;

    let mut lines: Vec<String> = if v.allow {
        vec![VERDICT_ALLOW.into(), format!("{ALLOWED_COMMIT}: {}", hash.as_deref().unwrap_or("null"))]
    } else {
        let mut l = vec![VERDICT_REJECT.to_string(), String::new(), "고칠 점:".into()];
        l.extend(v.reasons.iter().cloned());
        l
    };
    lines.extend([
        String::new(),
        format!("{REVIEWER_MODEL}: {REVIEWER_TYPE} ({})", v.model),
        "실행 경로: TypeSafe System One HTTP API(판단은 Jev, 허용·거부 결정은 스크립트)".into(),
        format!("워커 타입: {}", worker_type.as_deref().unwrap_or("알 수 없음")),
    ]);
    if let Some(table) = &v.table {
        lines.extend([String::new(), "### Jev 판단".into()]);
        lines.extend(table.iter().cloned());
    }
    let comment = format!("{}\n", lines.join("\n"));

    let posted: Result<String, String> = if host.injected("postComment") {
        host.call("postComment", json!([issue, comment])).map(|v| js_str(Some(&v))).map_err(String::from)
    } else {
        let dir = format!("{}/reviewer-{}-{}", fwd(&tmp_dir(&super::process_env())), std::process::id(), sys::now_ms());
        let file = format!("{dir}/verdict-comment.md");
        let out = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, &comment)).map_err(|e| e.to_string()).and_then(|()| gh(host, env, &["issue", "comment", &issue.to_string(), "--repo", &repo, "--body-file", &file]));
        let _ = std::fs::remove_dir_all(&dir);
        out.map(|o| js_trim(&o).split(is_js_ws).filter(|s| !s.is_empty()).next_back().unwrap_or("").to_string())
    };
    let url = posted.map_err(|e| (5, format!("판정 댓글을 게시하지 못했습니다: {}", one_line(&e))))?;
    host.write(&format!("{} | 리뷰어 판정: {} | 모델: {REVIEWER_TYPE} ({})", one_line(&url), v.word(), v.model));
    Ok(0)
}

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let result = parse_args(argv).and_then(|mode| match mode {
        Mode::Advice { file, id } => advice(&file, &id, env, host),
        Mode::Issue { issue, worker_model } => report(issue, worker_model, env, host),
    });
    Ok(result.unwrap_or_else(|(code, reason)| {
        host.write_err(&format!("오류: {}", one_line(&reason)));
        code
    }))
}

// 옛 Node 시험(run-reviewer.test: workerTypeOf·latestReport·findIssueWorktree, operator-rework.test: 리뷰어 순환 5-3)을 옮긴 것이다(결정 8-79).
#[cfg(test)]
mod unit_tests {
    use super::*;

    fn report(extra: &str) -> Value {
        json!([{ "body": format!("## 결과 보고서\n커밋 해시: {}\n{extra}", "a".repeat(40)) }])
    }

    #[test]
    fn worker_type_reads_the_issue_body() {
        assert_eq!(worker_type_of("- 워커 모델: muse (x)", None).as_deref(), Some("muse"));
        assert_eq!(worker_type_of("워커 모델: `gemini`", None).as_deref(), Some("gemini"));
        assert_eq!(worker_type_of("- 워커 모델: codex", None), None);
    }

    #[test]
    fn latest_report_picks_the_last_report_and_checks_the_hash() {
        let h = "c".repeat(40);
        let comments = json!([{ "body": format!("## 결과 보고서\n커밋 해시: {}", "1".repeat(40)) }, { "body": "x" }, { "body": format!("## 결과 보고서\n커밋 해시: {h}") }]);
        assert_eq!(latest_report(Some(&comments)).and_then(|r| r.1), Some(h));
        assert!(latest_report(Some(&json!([{ "body": "x" }]))).is_none());
        let upper = json!([{ "body": format!("## 결과 보고서\n커밋 해시: {}", "A".repeat(40)) }]);
        assert_eq!(latest_report(Some(&upper)).expect("report").1, None);
    }

    #[test]
    fn report_actual_worker_model_beats_the_issue_body() {
        let body = "## 목표\nx\n- 워커 모델: claude\n";
        assert_eq!(worker_type_of(body, None).as_deref(), Some("claude"));
        assert_eq!(worker_type_of(body, Some(&json!([]))).as_deref(), Some("claude"), "보고서가 없으면 본문 값");
        assert_eq!(worker_type_of(body, Some(&report("- 모델: claude → claude"))).as_deref(), Some("claude"), "줄이 없으면 본문 값");
        assert_eq!(worker_type_of(body, Some(&report("- 모델: claude → gemini (claude CLI 없음)\n- 실제 워커 모델: gemini"))).as_deref(), Some("gemini"));
        assert_eq!(worker_type_of(body, Some(&report("실제 워커 모델: `muse`"))).as_deref(), Some("muse"));
        // 가장 최근 보고서만 본다.
        let two = json!([report("- 실제 워커 모델: gemini")[0].clone(), { "body": format!("## 결과 보고서\n커밋 해시: {}\n", "b".repeat(40)) }]);
        assert_eq!(worker_type_of(body, Some(&two)).as_deref(), Some("claude"));
        // 줄이 있는데 잘못됐으면 본문으로 물러서지 않고 None(코드 2로 멈춘다).
        assert_eq!(worker_type_of(body, Some(&report("- 실제 워커 모델: codex"))), None);
        assert_eq!(worker_type_of(body, Some(&report("- 실제 워커 모델: gemini\n- 실제 워커 모델: muse"))), None);
    }

    #[test]
    fn issue_worktree_prefers_the_highest_handoff() {
        let dir = std::env::temp_dir().join(format!("fw-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.to_string_lossy().replace('\\', "/");
        assert_eq!(find_issue_worktree(&root, 7), None);
        for d in ["h1/issue-7", "h2/issue-7", "h10/issue-8", "x/issue-7"] {
            std::fs::create_dir_all(format!("{root}/worktrees/{d}")).expect("mkdir");
        }
        assert_eq!(find_issue_worktree(&root, 7), Some(format!("{root}/worktrees/h2/issue-7")));
        assert_eq!(find_issue_worktree(&root, 8), Some(format!("{root}/worktrees/h10/issue-8")));
        assert_eq!(find_issue_worktree(&root, 9), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
