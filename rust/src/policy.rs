//! harness/policy.mjs의 이식. 판정 순서와 거부 문구를 그대로 따른다(문구는 코디네이터·오퍼레이터가 읽는다).
//! 자바스크립트에서 예외가 나는 곳(의존 함수가 던지는 경우)은 `Err(메시지)`로 올린다.
use crate::jsx::*;
use crate::profiles;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub allow: bool,
    pub reason: String,
}
pub type Res = Result<Decision, String>;

pub fn allow() -> Decision {
    Decision { allow: true, reason: "허용".to_string() }
}
pub fn deny(reason: impl Into<String>) -> Decision {
    Decision { allow: false, reason: reason.into() }
}

/// 판정이 쓰는 바깥 도움 셋(visibility·readFile·realpath). 시험이 넘기지 않은 것은 `has_*`가 거짓이다.
/// 인자는 JSON 값 그대로 받는다(자바스크립트의 undefined는 null로 온다).
pub trait Deps {
    fn has_visibility(&self) -> bool;
    fn has_read_file(&self) -> bool;
    fn has_realpath(&self) -> bool;
    fn visibility(&self, repo: &Value) -> Result<Option<Value>, String>;
    fn read_file(&self, path: &Value) -> Result<Option<Value>, String>;
    fn realpath(&self, path: &Value) -> Result<Option<Value>, String>;
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        pub static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}

re!(SECRET_GH, r"gh[pousr]_[A-Za-z0-9]{36}");
re!(SECRET_PAT, r"github_pat_[A-Za-z0-9_]{22,}");
re!(SECRET_SK, r"sk-[A-Za-z0-9_-]{20,}");
re!(SECRET_AKIA, r"AKIA[0-9A-Z]{16}");
re!(SECRET_AIZA, r"AIza[0-9A-Za-z_-]{35}");
re!(SECRET_XOX, r"xox[abprs]-[A-Za-z0-9-]{10,}");
re!(SECRET_PEM, r"-----BEGIN [A-Z ]*PRIVATE KEY-----");

pub static PUSH_BRANCH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(h[1-9][0-9]{0,8}/issue-[1-9][0-9]{0,8}|integration/h[1-9][0-9]{0,8})$").unwrap());
pub static TRAIN_HANDOFFS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h[1-9][0-9]{0,8}(,h[1-9][0-9]{0,8}){0,9}$").unwrap());

re!(ABS_DRIVE, r"^[a-zA-Z]:[\\/]");
re!(GIT_BASH_DRIVE, r"^/([a-zA-Z])/");
re!(PLAIN_REF, r"^[A-Za-z0-9_./~^@-]+$");
re!(ADVICE_ID, r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$");
re!(ADVICE_NAME, r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$");
re!(DIGITS_COMMA, r"^[0-9]+(,[0-9]+)*$");
re!(HANDOFF_NAME, r"^h[1-9][0-9]*$");
re!(DIGITS, r"^[0-9]+$");
re!(HEX12, r"^[0-9a-f]{12}$");
re!(DRAFT_NAME, r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$");
re!(BODY_TRAIL, r"[;&|)]+$");
re!(SPLIT_PART, r"[;&|<>()=]+");
re!(LOG_N, r"^-n?[0-9]{1,3}$");
re!(LOG_NUM, r"^[0-9]{1,3}$");
re!(SKILL_ROLE, r"^(advisor|operator|worker|reviewer)-");
re!(EXAMPLE_FILE, r"\.(example|sample|template)$");
re!(TRAIL_DOT_WS, &format!(r"[.{JS_WS_CLASS}]+$"));
re!(LINES, r"\r?\n");
re!(CF, r"\p{Cf}");
re!(
    LEAD_COORD,
    &format!(r"^[{JS_WS_CLASS}]*#{{1,6}}[{JS_WS_CLASS}]*(리뷰어[{JS_WS_CLASS}]*판정|결과[{JS_WS_CLASS}]*보고서)")
);

/// 자바스크립트 `.`은 줄 끝 글자(\n \r U+2028 U+2029)에 맞지 않는다.
const DOT: &str = r"[^\n\r\x{2028}\x{2029}]";
static SECRET_FILE_NAMES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        Regex::new(&format!(r"^\.env(\.{DOT}+)?$")).unwrap(),
        Regex::new(r"\.(pem|key|p12|pfx)$").unwrap(),
        Regex::new(r"^id_(rsa|dsa|ecdsa|ed25519)$").unwrap(),
        Regex::new(r"^\.(netrc|npmrc)$").unwrap(),
        Regex::new(&format!(r"^credentials(\.{DOT}+)?$")).unwrap(),
        Regex::new(r"^secrets?\.(json|ya?ml|toml)$").unwrap(),
    ]
});

const WRITE_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];
const COORDINATOR_TOOLS: [&str; 14] = ["Read", "Grep", "Glob", "Agent", "Task", "TodoWrite", "ToolSearch", "Bash", "Write", "Edit", "Skill", "CronCreate", "CronList", "CronDelete"];
const GH_ISSUE_READ: [&str; 2] = ["view", "list"];
const GH_ISSUE_WRITE: [&str; 5] = ["create", "comment", "edit", "close", "reopen"];
/// `SPAWNABLE[who]`가 Object.prototype의 속성에 걸리면 자바스크립트에서는 `.has`가 없어 예외가 난다.
const PROTO_KEYS: [&str; 12] = [
    "constructor", "__proto__", "toString", "toLocaleString", "valueOf", "hasOwnProperty", "isPrototypeOf", "propertyIsEnumerable",
    "__defineGetter__", "__defineSetter__", "__lookupGetter__", "__lookupSetter__",
];

pub fn cs(v: &Value, key: &str) -> String {
    js_str(get(v, key))
}

pub fn norm_path(p: &str) -> String {
    let s = p.replace('\\', "/");
    let s = if let Some(m) = GIT_BASH_DRIVE.captures(&s) {
        // `/c/…` → `c:/…`: 슬라이스는 UTF-16 3글자(`/c/`)를 뗀다
        let rest: String = s.chars().skip(3).collect();
        format!("{}:/{}", &m[1], rest)
    } else {
        s
    };
    let n = posix_normalize(&s);
    let trimmed = n.trim_end_matches('/');
    trimmed.to_lowercase()
}

pub fn norm_path_v(v: Option<&Value>) -> String {
    norm_path(&str_or_empty(v))
}

pub fn is_inside(p: &str, dir: &str) -> bool {
    let a = norm_path(p);
    let b = norm_path(dir);
    a == b || a.starts_with(&format!("{b}/"))
}

fn is_absolute(p: &str) -> bool {
    ABS_DRIVE.is_match(p) || p.starts_with('/') || p.starts_with('\\')
}

pub fn resolve_from(cwd: &str, p: &str) -> String {
    if is_absolute(p) {
        norm_path(p)
    } else {
        norm_path(&format!("{}/{}", norm_path(cwd), p.replace('\\', "/")))
    }
}

pub fn find_secret(text: &str) -> bool {
    SECRET_GH.is_match(text) || SECRET_PAT.is_match(text) || SECRET_SK.is_match(text) || SECRET_AKIA.is_match(text) || SECRET_AIZA.is_match(text) || SECRET_XOX.is_match(text) || SECRET_PEM.is_match(text)
}

/// 따옴표를 존중해 토큰으로 나누고, 셸 연결·치환·확장·이스케이프 문자가 있으면 unsafe로 표시한다.
pub fn tokenize(command: &str) -> (Vec<String>, bool) {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut unsafe_ = false;
    for c in command.chars() {
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                } else {
                    cur.push(c);
                }
                continue;
            }
            Some('"') => {
                if c == '"' {
                    quote = None;
                } else if c == '`' || c == '$' || c == '\\' {
                    unsafe_ = true;
                } else {
                    cur.push(c);
                }
                continue;
            }
            _ => {}
        }
        if c == '\'' || c == '"' {
            quote = Some(c);
            started = true;
            continue;
        }
        if is_js_ws(c) {
            if c == '\n' || c == '\r' {
                unsafe_ = true;
            }
            if started {
                tokens.push(std::mem::take(&mut cur));
                started = false;
            }
            continue;
        }
        if ";&|<>`$\\(){}".contains(c) {
            unsafe_ = true;
        }
        cur.push(c);
        started = true;
    }
    if quote.is_some() {
        unsafe_ = true;
    }
    if started {
        tokens.push(cur);
    }
    (tokens, unsafe_)
}

fn tok(tokens: &[String], i: usize) -> Option<&str> {
    tokens.get(i).map(|s| s.as_str())
}

pub fn body_files(tokens: &[String]) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for i in 0..tokens.len() {
        if tokens[i] == "--body-file" || tokens[i] == "-F" {
            if let Some(n) = tokens.get(i + 1) {
                files.push(n.clone());
            }
        } else if let Some(rest) = tokens[i].strip_prefix("--body-file=") {
            files.push(rest.to_string());
        }
    }
    files.into_iter().filter(|f| !f.is_empty()).map(|f| BODY_TRAIL.replace(&f, "").to_string()).collect()
}

fn written_text(tool: &str, input: Option<&Value>) -> Result<String, String> {
    match tool {
        "Write" => Ok(str_or_empty(input.and_then(|i| get(i, "content")))),
        "Edit" => Ok(str_or_empty(input.and_then(|i| get(i, "new_string")))),
        "MultiEdit" => {
            let edits = input.and_then(|i| get(i, "edits"));
            if !truthy(edits) {
                return Ok(String::new());
            }
            match edits {
                Some(Value::Array(a)) => {
                    let mut parts = Vec::new();
                    for e in a {
                        if e.is_null() {
                            return Err("Cannot read properties of null (reading 'new_string')".to_string());
                        }
                        parts.push(str_or_empty(get(e, "new_string")));
                    }
                    Ok(parts.join("\n"))
                }
                _ => Err("(input.edits || []).map is not a function".to_string()),
            }
        }
        "NotebookEdit" => Ok(str_or_empty(input.and_then(|i| get(i, "new_source")))),
        _ => Ok(String::new()),
    }
}

/// 어떤 역할도 쓰면 안 되는 곳: 하네스 설정·훅, 실행 폴더 제어 파일, 지정 저장소 클론의 git 내부
fn protected_paths(config: &Value) -> Vec<String> {
    let r = cs(config, "runDir");
    let c = cs(config, "issuesClone");
    vec![
        format!("{r}/.claude"), cs(config, "harnessDir"), format!("{r}/harness.json"), format!("{r}/CLAUDE.md"), format!("{r}/.visibility-cache.json"),
        format!("{r}/guard.log"), format!("{r}/logs"), format!("{r}/handoffs"), format!("{r}/advice-log.jsonl"), format!("{r}/operator.local.json"), format!("{r}/models.local.json"),
        format!("{r}/agy-verified.json"), format!("{r}/agy-coordinator-verified.json"), format!("{r}/agy-coordinator"), format!("{c}/.git"), format!("{c}/.gitattributes"), format!("{c}/.gitmodules"),
    ]
}
fn is_protected(p: &str, config: &Value) -> bool {
    protected_paths(config).iter().any(|d| is_inside(p, d))
}

pub fn real_of(p: &Value, deps: &dyn Deps) -> Result<String, String> {
    if deps.has_realpath() {
        let r = deps.realpath(p)?;
        Ok(norm_path_v(r.as_ref()))
    } else {
        Ok(norm_path_v(Some(p)))
    }
}

fn bash_touches_protected(command: &str, cwd: Option<&Value>, config: &Value) -> bool {
    let (tokens, _) = tokenize(command);
    let base = js_or_run_dir(cwd, config);
    for t in &tokens {
        for part in SPLIT_PART.split(t) {
            if part.is_empty() || (part.starts_with('-') && !part.contains('/')) {
                continue;
            }
            if is_protected(&resolve_from(&base, part), config) {
                return true;
            }
        }
    }
    false
}

/// `cwd || config.runDir`를 문자열로.
pub fn js_or_run_dir(cwd: Option<&Value>, config: &Value) -> String {
    js_str(or_val(cwd, get(config, "runDir")))
}

pub fn reviewer_inbox(config: &Value) -> String {
    format!("{}/reviewer-inbox", norm_path(&cs(config, "runDir")))
}

fn operator_script_args_ok(script: &str, rest: &[String]) -> bool {
    // (플래그, 값 검사) 목록과 필수 플래그
    type Check = fn(&str) -> bool;
    let (flags, required): (Vec<(&str, Check)>, Vec<&str>) = match script {
        "run-operator.mjs" => (
            vec![("--issues", |v| DIGITS_COMMA.is_match(v)), ("--handoff", |v| HANDOFF_NAME.is_match(v)), ("--base", |v| HANDOFF_NAME.is_match(v))],
            vec!["--issues"],
        ),
        "run-research.mjs" => (vec![("--issue", |v| DIGITS.is_match(v))], vec!["--issue"]),
        "run-reflect.mjs" => (vec![("--handoff", |v| HANDOFF_NAME.is_match(v))], vec!["--handoff"]),
        "run-reviewer.mjs" => (vec![("--issue", |v| DIGITS.is_match(v))], vec!["--issue"]),
        "stop-operator.mjs" => (vec![("--handoff", |v| HANDOFF_NAME.is_match(v))], vec!["--handoff"]),
        "wait-operator.mjs" => (vec![("--wait", |v| HEX12.is_match(v))], vec!["--wait"]),
        "route-issue.mjs" => (vec![("--draft", |v| DRAFT_NAME.is_match(v))], vec!["--draft"]),
        "push-branch.mjs" => (vec![("--branch", |v| PUSH_BRANCH.is_match(v))], vec!["--branch"]),
        "run-train.mjs" => (vec![("--handoffs", |v| TRAIN_HANDOFFS.is_match(v))], vec!["--handoffs"]),
        _ => return false,
    };
    if rest.len() % 2 != 0 {
        return false;
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let flag = rest[i].as_str();
        let Some((_, check)) = flags.iter().find(|(f, _)| *f == flag) else { return false };
        if flag == "required" || seen.contains(&flag) || !check(&rest[i + 1]) {
            return false;
        }
        seen.push(flag);
        i += 2;
    }
    required.iter().all(|f| seen.contains(f))
}

pub fn operator_script_command_ok(tokens: &[String], config: &Value) -> bool {
    let Some(bin) = tok(tokens, 0) else { return false };
    let Some(script) = tok(tokens, 1).filter(|s| !s.is_empty()) else { return false };
    if bin != "node" {
        return false;
    }
    let p = norm_path(script);
    let dir = format!("{}/operator/", norm_path(&cs(config, "harnessDir")));
    if !p.starts_with(&dir) {
        return false;
    }
    operator_script_args_ok(&p[dir.len()..], &tokens[2..])
}

fn advisor_reviewer_command_ok(tokens: &[String], config: &Value, cwd: Option<&Value>, deps: &dyn Deps) -> Result<bool, String> {
    let Some(bin) = tok(tokens, 0) else { return Ok(false) };
    let Some(script) = tok(tokens, 1).filter(|s| !s.is_empty()) else { return Ok(false) };
    let rest = &tokens[2..];
    if bin != "node" || rest.len() != 4 {
        return Ok(false);
    }
    let base = js_or_run_dir(cwd, config);
    if resolve_from(&base, script) != format!("{}/operator/run-reviewer.mjs", norm_path(&cs(config, "harnessDir"))) {
        return Ok(false);
    }
    let mut advice: Option<&str> = None;
    let mut advice_id: Option<&str> = None;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--advice" if advice.is_none() => advice = Some(&rest[i + 1]),
            "--advice-id" if advice_id.is_none() => advice_id = Some(&rest[i + 1]),
            _ => return Ok(false),
        }
        i += 2;
    }
    if !ADVICE_ID.is_match(advice_id.unwrap_or("")) {
        return Ok(false);
    }
    let inbox = reviewer_inbox(config);
    let lex = resolve_from(&base, advice.unwrap_or(""));
    let real = real_of(&Value::String(lex.clone()), deps)?;
    let inbox_real = norm_path(&real_of(&Value::String(inbox.clone()), deps)?);
    Ok(posix_dirname(&lex) == inbox && ADVICE_NAME.is_match(&posix_basename(&lex)) && posix_dirname(&real) == inbox_real)
}

fn common_checks(input: &Value, config: &Value, deps: &dyn Deps) -> Result<Option<Decision>, String> {
    let tool_v = get(input, "tool_name");
    let tool = tool_v.and_then(|v| v.as_str()).unwrap_or("");
    let tool_known = matches!(tool_v, Some(Value::String(_)));
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    let tool_s = if tool_known { Some(tool) } else { None };
    let is_tool = |name: &str| tool_s == Some(name);

    if tool_s.map(|t| WRITE_TOOLS.contains(&t)).unwrap_or(false) {
        let file_path = or_val(ti.and_then(|t| get(t, "file_path")), ti.and_then(|t| get(t, "notebook_path")));
        if truthy(file_path) {
            let fp = file_path.unwrap();
            let fp_s = js_str(Some(fp));
            if is_protected(&fp_s, config) || is_protected(&real_of(fp, deps)?, config) {
                return Ok(Some(deny("하네스 설정·제어 파일과 지정 저장소의 git 내부는 고칠 수 없다")));
            }
        }
    }
    if find_secret(&written_text(tool, ti)?) {
        return Ok(Some(deny("비밀값으로 보이는 문자열은 쓰지 않는다. 존재와 용도만 적어라")));
    }
    let agent_type = get(input, "agent_type");
    let role = get(config, "role");
    if (is_tool("Agent") || is_tool("Task")) && !(truthy(role) && !truthy(agent_type)) {
        let who_v = agent_type.filter(|v| !v.is_null());
        let who = who_v.map(|v| js_str(Some(v))).unwrap_or_else(|| "coordinator".to_string());
        let subagent = ti.and_then(|t| get(t, "subagent_type"));
        let allowed = who == "coordinator" && matches!(subagent, Some(Value::String(s)) if s == "advisor");
        let has_set = who == "coordinator";
        if !has_set && PROTO_KEYS.contains(&who.as_str()) {
            return Err("allowed.has is not a function".to_string());
        }
        if !allowed {
            let sub = match subagent {
                None | Some(Value::Null) => "(종류 없음)".to_string(),
                other => js_str(other),
            };
            return Ok(Some(deny(format!("{who}는 {sub} 에이전트를 부를 수 없다"))));
        }
    }
    if is_tool("Bash") || is_tool("PowerShell") {
        let cmd = str_or_empty(ti.and_then(|t| get(t, "command")));
        if find_secret(&cmd) {
            return Ok(Some(deny("명령에 비밀값으로 보이는 문자열이 있다")));
        }
        let (tokens, unsafe_) = tokenize(&cmd);
        let cwd = get(input, "cwd");
        let mut operator_script = false;
        if is_tool("Bash") && !unsafe_ {
            if !truthy(agent_type) {
                operator_script = operator_script_command_ok(&tokens, config)
                    || (eq_str(role, "operator-work") && profiles::operator_work_script_ok(&tokens, config, cwd))
                    || (eq_str(role, "operator-reflect") && profiles::operator_reflect_script_ok(&tokens, config, cwd));
            }
            if !operator_script && eq_str(agent_type, "advisor") && !truthy(role) {
                operator_script = advisor_reviewer_command_ok(&tokens, config, cwd, deps)?;
            }
        }
        if !operator_script && bash_touches_protected(&cmd, cwd, config) {
            return Ok(Some(deny("하네스 설정·제어 파일이나 지정 저장소의 git 내부에 닿는 명령은 실행할 수 없다")));
        }
        for f in body_files(&tokens) {
            let text = if deps.has_read_file() { deps.read_file(&Value::String(f.clone())) } else { Err("deps.readFile is not a function".to_string()) };
            match text {
                Err(_) => {
                    return Ok(Some(deny(format!("본문 파일을 읽을 수 없어 비밀값 검사를 할 수 없다: {f}. 파일을 먼저 만든 뒤 gh 명령은 따로 실행하라"))));
                }
                Ok(t) => {
                    if find_secret(&str_or_empty(t.as_ref())) {
                        return Ok(Some(deny("본문 파일에 비밀값으로 보이는 문자열이 있다")));
                    }
                }
            }
        }
    }
    Ok(None)
}

fn repo_flags(tokens: &[String]) -> Vec<Option<String>> {
    let mut values = Vec::new();
    for i in 0..tokens.len() {
        let t = &tokens[i];
        if t == "--repo" || t == "-R" {
            values.push(tokens.get(i + 1).cloned());
        } else if let Some(r) = t.strip_prefix("--repo=") {
            values.push(Some(r.to_string()));
        } else if let Some(r) = t.strip_prefix("-R") {
            values.push(Some(r.to_string()));
        }
    }
    values
}

pub fn public_deny(vis: Option<&Value>) -> Decision {
    deny(format!("지정 저장소가 공개 저장소({})라 쓰지 않는다. 사용자에게 알려라", js_str(vis)))
}

/// 댓글 본문의 첫 줄(보이지 않는 글자를 떼고 NFKC로 바꾼 뒤 첫 비어 있지 않은 줄).
pub fn lead_line(text: &str) -> String {
    for l in LINES.split(text) {
        let stripped = CF.replace_all(l, "");
        let norm: String = stripped.nfkc().collect();
        if !js_trim(&norm).is_empty() {
            return norm;
        }
    }
    String::new()
}

fn coordinator_gh(tokens: &[String], config: &Value, deps: &dyn Deps) -> Res {
    let sub = tok(tokens, 2).unwrap_or("");
    let repos = repo_flags(tokens);
    let designated = cs(config, "designatedRepo");
    let same_repo = repos.len() == 1
        && match (repos[0].as_deref(), get(config, "designatedRepo")) {
            (Some(a), Some(Value::String(b))) => a == b,
            (None, None) => true,
            _ => false,
        };
    if !same_repo {
        return Ok(deny(format!("이슈는 지정 저장소({designated})에만 쓴다. --repo를 정확히 한 번 명시하라")));
    }
    for f in body_files(tokens) {
        if !is_inside(&f, &format!("{}/.drafts", cs(config, "issuesClone"))) {
            return Ok(deny(format!("본문 파일은 {}/.drafts/ 안에 둔다", cs(config, "issuesClone"))));
        }
    }
    if sub == "comment" {
        let mut texts: Vec<String> = Vec::new();
        for i in 0..tokens.len() {
            if tokens[i] == "--body" || tokens[i] == "-b" {
                texts.push(tokens.get(i + 1).cloned().unwrap_or_default());
            } else if let Some(r) = tokens[i].strip_prefix("--body=") {
                texts.push(r.to_string());
            }
        }
        for f in body_files(tokens) {
            if deps.has_read_file() {
                if let Ok(t) = deps.read_file(&Value::String(f)) {
                    texts.push(js_str(t.as_ref()));
                }
            }
        }
        for text in texts {
            let lead = lead_line(&text);
            if LEAD_COORD.is_match(&lead) {
                return Ok(deny("리뷰어 판정과 결과 보고서 댓글은 코디네이터가 올리지 않는다. 판정은 리뷰어(run-reviewer), 보고서는 오퍼레이터의 일이다"));
            }
        }
    }
    if GH_ISSUE_WRITE.contains(&sub) {
        if !deps.has_visibility() {
            return Err("deps.visibility is not a function".to_string());
        }
        let vis = deps.visibility(&Value::String(designated))?;
        if !matches!(&vis, Some(Value::String(s)) if s == "PRIVATE") {
            return Ok(public_deny(vis.as_ref()));
        }
    }
    Ok(allow())
}

pub fn plain_ref(a: &str) -> bool {
    PLAIN_REF.is_match(a) && !a.starts_with('-')
}

fn git_args_ok(sub: Option<&str>, rest: &[String], config: &Value) -> bool {
    let clone = cs(config, "issuesClone");
    match sub {
        Some("status") => rest.iter().all(|a| ["-s", "--short", "--porcelain"].contains(&a.as_str())),
        Some("add") => !rest.is_empty() && rest.iter().all(|a| a == "-A" || (!a.starts_with('-') && is_inside(&resolve_from(&clone, a), &clone))),
        Some("commit") => {
            if rest.len() < 2 || rest.len() % 2 != 0 {
                return false;
            }
            rest.iter().step_by(2).all(|a| a == "-m")
        }
        Some("push") => {
            let j = rest.join(" ");
            ["", "origin", "origin HEAD", "origin main"].contains(&j.as_str())
        }
        Some("pull") => rest.iter().all(|a| ["--ff-only", "--rebase"].contains(&a.as_str())),
        Some("log") => rest.iter().all(|a| ["--oneline", "--stat", "-n"].contains(&a.as_str()) || LOG_N.is_match(a) || LOG_NUM.is_match(a) || plain_ref(a)),
        Some("diff") => rest.iter().all(|a| ["--stat", "--cached"].contains(&a.as_str()) || plain_ref(a)),
        Some("rev-parse") => rest.iter().all(|a| ["HEAD", "--short", "--abbrev-ref"].contains(&a.as_str())),
        _ => false,
    }
}

fn coordinator_bash(command: &str, config: &Value, deps: &dyn Deps) -> Res {
    let (tokens, unsafe_) = tokenize(command);
    if unsafe_ {
        return Ok(deny("명령 연결·치환·확장·이스케이프·리다이렉트는 쓸 수 없다. 명령은 하나씩 실행하라"));
    }
    let bin = tok(&tokens, 0);
    let a1 = tok(&tokens, 1);
    let a2 = tok(&tokens, 2);
    if bin == Some("node") && operator_script_command_ok(&tokens, config) {
        return Ok(allow());
    }
    if bin == Some("gh") && a1 == Some("issue") && a2.map(|a| GH_ISSUE_READ.contains(&a) || GH_ISSUE_WRITE.contains(&a)).unwrap_or(false) {
        return coordinator_gh(&tokens, config, deps);
    }
    if bin == Some("gh") && a1 == Some("repo") && a2 == Some("view") && tok(&tokens, 3).map(|t| Some(t) == get(config, "designatedRepo").and_then(|v| v.as_str())).unwrap_or(false)
        && tokens[4..].iter().all(|a| ["--json", "visibility", "name", "visibility,name"].contains(&a.as_str()))
    {
        return Ok(allow());
    }
    if bin == Some("git") && a1 == Some("-C") && norm_path(a2.unwrap_or("")) == norm_path(&cs(config, "issuesClone")) {
        let sub = tok(&tokens, 3);
        let rest: &[String] = if tokens.len() > 4 { &tokens[4..] } else { &[] };
        if !git_args_ok(sub, rest, config) {
            return Ok(deny(format!("git {}의 이 인자 모양은 허용하지 않는다", sub.unwrap_or(""))));
        }
        if sub == Some("push") {
            if !deps.has_visibility() {
                return Err("deps.visibility is not a function".to_string());
            }
            let vis = deps.visibility(&Value::String(cs(config, "designatedRepo")))?;
            if !matches!(&vis, Some(Value::String(s)) if s == "PRIVATE") {
                return Ok(public_deny(vis.as_ref()));
            }
        }
        return Ok(allow());
    }
    if bin == Some("gh") && matches!(a1, Some("pr") | Some("workflow") | Some("run") | Some("api")) {
        return Ok(deny(format!("gh {}은 직접 쓰지 않는다. 브랜치 올리기와 PR·CI 결과 읽기는 node <하네스>/operator/push-branch.mjs --branch <h<N>/issue-<번호>|integration/h<N>>, 트레인 시작은 사용자 승인 뒤 node <하네스>/operator/run-train.mjs --handoffs h<N>[,h<M>...]로 한다(결정 8-32)", a1.unwrap_or(""))));
    }
    if bin == Some("git") && tokens.iter().any(|t| t == "push") {
        return Ok(deny("대상 저장소에 직접 git push 하지 않는다. 이슈 브랜치·통합 브랜치는 node <하네스>/operator/push-branch.mjs --branch <이름>으로만 올린다(결정 8-32). main은 GitHub Actions만 쓴다"));
    }
    Ok(deny("코디네이터는 지정 저장소의 gh issue·gh repo view·git -C <지정 저장소 클론> 명령과 오퍼레이터 시작·중지 스크립트(node <하네스>/operator/run-operator·run-research·run-reflect·run-train·push-branch·stop-operator.mjs, 정해진 플래그 모양만)만 실행한다. 대상 프로젝트 실행은 오퍼레이터에게 맡겨라"))
}

pub fn is_secret_file_name(name: &str) -> bool {
    let first = name.split(':').next().unwrap_or("");
    let base = TRAIL_DOT_WS.replace(first, "");
    !EXAMPLE_FILE.is_match(&base) && SECRET_FILE_NAMES.iter().any(|re| re.is_match(&base))
}
fn is_secret_file(p: &str) -> bool {
    is_secret_file_name(norm_path(p).split('/').last().unwrap_or(""))
}
fn glob_names_secret(g: &str) -> bool {
    let seg = g.replace('\\', "/").split('/').last().unwrap_or("").to_lowercase();
    is_secret_file_name(&seg.replace('*', "")) || is_secret_file_name(&seg.replace('*', "x"))
}

pub fn secret_read_check(input: &Value, config: &Value, deps: &dyn Deps) -> Result<Option<Decision>, String> {
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    let target = ti.and_then(|t| get(t, "file_path").filter(|v| !v.is_null()).or_else(|| get(t, "path")));
    if truthy(target) {
        let t = js_str(target);
        let abs = resolve_from(&js_or_run_dir(get(input, "cwd"), config), &t);
        if is_secret_file(&abs) || is_secret_file(&real_of(&Value::String(abs.clone()), deps)?) {
            return Ok(Some(deny("비밀값 파일(.env, 키 파일 등)은 읽지 않는다. 존재와 용도만 확인하고 값은 보지 마라")));
        }
    }
    let glob = ti.and_then(|t| get(t, "glob"));
    if eq_str(get(input, "tool_name"), "Grep") && truthy(glob) && glob_names_secret(&js_str(glob)) {
        return Ok(Some(deny("비밀값 파일(.env, 키 파일 등)은 검색하지 않는다")));
    }
    Ok(None)
}

/// 읽은 내용이 외부 회사로 나가는 세션의 읽기: 실행 폴더·대상 프로젝트·하네스 폴더 안만, 비밀값 파일은 빼고.
fn confined_read(input: &Value, config: &Value, deps: &dyn Deps) -> Result<Option<Decision>, String> {
    if let Some(d) = secret_read_check(input, config, deps)? {
        return Ok(Some(d));
    }
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    let Some(path) = ti.and_then(|t| get(t, "file_path").or_else(|| get(t, "path"))).filter(|v| truthy(Some(v))) else {
        return Ok(Some(deny("읽을 경로를 적어라. 이 세션은 정해진 폴더 안만 읽는다")));
    };
    let lex = resolve_from(&js_or_run_dir(get(input, "cwd"), config), &js_str(Some(path)));
    let real = real_of(&Value::String(lex.clone()), deps)?;
    let roots = ["runDir", "targetProject", "harnessDir"].map(|k| norm_path(&cs(config, k)));
    let mut inside = false;
    for root in roots.iter().filter(|r| !r.is_empty()) {
        let real_root = real_of(&Value::String(root.clone()), deps)?;
        inside |= is_inside(&lex, root) && is_inside(&real, &real_root);
    }
    if !inside {
        return Ok(Some(deny(format!("이 세션은 실행 폴더({}), 대상 프로젝트({}), 하네스 폴더({}) 안만 읽는다", roots[0], roots[1], roots[2]))));
    }
    // .env는 실행 폴더와 하네스 폴더 바로 아래에 있다: 그 폴더를 통째로 뒤지지 않게 한다
    if eq_str(get(input, "tool_name"), "Grep") && [&roots[0], &roots[2]].iter().any(|r| norm_path(&lex) == **r) {
        return Ok(Some(deny("실행 폴더나 하네스 폴더를 통째로 검색하지 않는다. 그 안의 폴더나 파일을 적어라")));
    }
    Ok(None)
}

fn decide_subagent(input: &Value, config: &Value, deps: &dyn Deps) -> Res {
    let who = get(input, "agent_type");
    let tool_v = get(input, "tool_name");
    let tool = tool_v.and_then(|v| v.as_str());
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    if !eq_str(who, "advisor") {
        return Ok(deny(format!("알 수 없는 하위 에이전트({})는 도구를 쓸 수 없다", js_str(who))));
    }
    if matches!(tool, Some("Read") | Some("Grep") | Some("Glob")) {
        return Ok(secret_read_check(input, config, deps)?.unwrap_or_else(allow));
    }
    if tool == Some("SubagentHandback") {
        return Ok(allow());
    }
    let inbox = reviewer_inbox(config);
    if matches!(tool, Some("Write") | Some("Edit")) {
        let file = ti.and_then(|t| get(t, "file_path"));
        if !truthy(file) {
            return Ok(deny("쓸 파일 경로가 없다"));
        }
        let lex = resolve_from(&js_or_run_dir(get(input, "cwd"), config), &js_str(file));
        let real_lex = real_of(&Value::String(lex.clone()), deps)?;
        let real_inbox = real_of(&Value::String(inbox.clone()), deps)?;
        if !is_inside(&lex, &inbox) || lex == inbox || !is_inside(&real_lex, &real_inbox) {
            return Ok(deny(format!("advisor는 리뷰어 전용 폴더({inbox}/) 안에만 쓸 수 있다")));
        }
        return Ok(allow());
    }
    if tool == Some("Bash") {
        let (tokens, unsafe_) = tokenize(&js_str(ti.and_then(|t| get(t, "command"))));
        if unsafe_ {
            return Ok(deny("명령 연결·치환·확장·이스케이프·리다이렉트는 쓸 수 없다. 명령은 하나씩 실행하라"));
        }
        if advisor_reviewer_command_ok(&tokens, config, get(input, "cwd"), deps)? {
            return Ok(allow());
        }
        return Ok(deny(format!("advisor가 실행할 수 있는 명령은 node {}/operator/run-reviewer.mjs --advice <{inbox}/ 바로 아래 파일> --advice-id <id> 하나뿐이다", norm_path(&cs(config, "harnessDir")))));
    }
    Ok(deny(format!("advisor는 {} 도구를 쓸 수 없다 (읽기 도구, 리뷰어 전용 폴더 안 Write·Edit, 조언 판정 명령, 결과 돌려주기만)", js_str(tool_v))))
}

/// 판정. 던지는 경우(자바스크립트의 예외)는 `Err(메시지)`.
pub fn decide(input: &Value, config: &Value, deps: &dyn Deps) -> Res {
    let tool_v = get(input, "tool_name");
    let tool = tool_v.and_then(|v| v.as_str());
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    if let Some(d) = common_checks(input, config, deps)? {
        return Ok(d);
    }
    if truthy(get(config, "confined")) && matches!(tool, Some("Read") | Some("Grep") | Some("Glob")) {
        if let Some(d) = confined_read(input, config, deps)? {
            return Ok(d);
        }
    }
    let role_v = get(config, "role");
    let agent_type = get(input, "agent_type");
    if truthy(role_v) {
        if eq_str(role_v, "operator-research") && eq_str(agent_type, "web-fetch") {
            return Ok(if matches!(tool, Some("WebFetch") | Some("WebSearch")) { allow() } else { deny(format!("조사 모드의 web-fetch 에이전트는 {} 도구를 쓸 수 없다", js_str(tool_v))) });
        }
        if truthy(agent_type) && !eq_str(agent_type, "worker") {
            return Ok(deny(format!("역할이 있는 세션은 알 수 없는 agent_type({})을 허용하지 않는다", js_str(agent_type))));
        }
        if (eq_str(role_v, "operator-research") || eq_str(role_v, "operator-reflect") || eq_str(role_v, "advisor-escalation")) && truthy(agent_type) {
            return Ok(deny(format!("{} 역할은 하위 에이전트({})를 허용하지 않는다", js_str(role_v), js_str(agent_type))));
        }
        let role = profiles::role_of(input, config);
        let rs = role.as_str();
        return match rs {
            "operator-work" => profiles::decide_operator_work(input, config, deps),
            "operator-research" => {
                if matches!(tool, Some("Read") | Some("Grep") | Some("Glob")) {
                    if let Some(s) = secret_read_check(input, config, deps)? {
                        return Ok(s);
                    }
                }
                profiles::decide_operator_research(input, config, deps)
            }
            "operator-reflect" => profiles::decide_operator_reflect(input, config, deps),
            "advisor-escalation" => profiles::decide_advisor_escalation(input, config, deps),
            "worker" => profiles::decide_worker(input, config, deps),
            _ => Ok(deny(format!("{role} 역할의 훅 프로필이 아직 없어 모든 도구를 거부한다"))),
        };
    }
    if truthy(agent_type) {
        return decide_subagent(input, config, deps);
    }
    if !tool.map(|t| COORDINATOR_TOOLS.contains(&t)).unwrap_or(false) {
        return Ok(deny(format!("코디네이터는 {} 도구를 쓸 수 없다", js_str(tool_v))));
    }
    if tool == Some("Skill") {
        let skill = str_or_empty(ti.and_then(|t| get(t, "skill")));
        let name = skill.split(':').last().unwrap_or("").to_string();
        if SKILL_ROLE.is_match(&name) {
            return Ok(deny(format!("코디네이터는 다른 역할의 스킬({})을 부르지 않는다. 코디네이터 스킬은 coordinator-로 시작한다", utf16_prefix(&name, 60))));
        }
    }
    if matches!(tool, Some("Read") | Some("Grep")) {
        if let Some(r) = secret_read_check(input, config, deps)? {
            return Ok(r);
        }
    }
    if matches!(tool, Some("Write") | Some("Edit")) {
        let fp = ti.and_then(|t| get(t, "file_path")).cloned().unwrap_or(Value::Null);
        let real = real_of(&fp, deps)?;
        let fp_s = norm_path_v(Some(&fp).filter(|v| !v.is_null()));
        let target = cs(config, "targetProject");
        let clone = cs(config, "issuesClone");
        if is_inside(&fp_s, &target) || is_inside(&real, &target) {
            return Ok(deny("코디네이터는 대상 프로젝트를 수정하지 않는다. 대상 프로젝트 수정은 오퍼레이터에게 맡겨라"));
        }
        if !is_inside(&fp_s, &clone) || !is_inside(&real, &clone) {
            return Ok(deny(format!("코디네이터는 지정 저장소 클론 밖에는 쓰지 않는다 (쓸 수 있는 곳: {clone})")));
        }
        return Ok(allow());
    }
    if tool == Some("Bash") {
        return coordinator_bash(&js_str(ti.and_then(|t| get(t, "command"))), config, deps);
    }
    Ok(allow())
}
