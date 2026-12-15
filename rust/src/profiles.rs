//! harness/operator/profiles.mjs의 이식: 오퍼레이터·워커·조사·반영·어드바이저 에스컬레이션 역할별 판정.
use crate::jsx::*;
use crate::policy::*;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

const STATES: [&str; 10] = ["진행중", "리뷰대기", "허용됨", "미완료", "막힘", "거부목록", "보류", "반영됨", "대기", "결정대기"];
const VERDICT_HEAD: &str = "## 리뷰어 판정";
const OWNER_DECISION_HEAD: &str = "## 사용자 결정";
const DECISION_LINKS_HEAD: &str = "## 결정 이슈";

macro_rules! lre {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}
lre!(NUM, r"^[1-9][0-9]*$");
lre!(ABS, r"^([a-zA-Z]:[\\/]|/)");
lre!(MODEL, r"^[A-Za-z0-9][A-Za-z0-9._:-]*$");
lre!(JSON_FIELDS, r"^[A-Za-z,]+$");
lre!(GH_STATE, r"^(open|closed|all)$");
lre!(GH_LIMIT, r"^[0-9]{1,3}$");
lre!(HANDOFF_RE, r"^h[1-9][0-9]*$");
lre!(HEX12, r"^[0-9a-f]{12}$");
lre!(READ_LOG_N, r"^-?[0-9]{1,3}$");
lre!(GIT_SHORT, r"^git~[0-9]");
lre!(TILDE_DIGIT, r"~[0-9]");
lre!(CHECK_HANDOFF, r"(?i)^h[0-9]+$");
lre!(ISSUE_BRANCH, r"^([^/]+)/issue-([1-9][0-9]*)$");
lre!(UNIT_FLAG, r"^-[vqfb]$");
lre!(PYTEST_FLAG, r"^(-[qxs]|-v{1,2}|--tb=(auto|long|short|line|native|no))$");
lre!(UNSAFE_GLOB, r"[*?\[\]{}]");
lre!(SEG_SPLIT, r"[\\/]");
lre!(
    LEAD_VERDICT,
    &format!(r"^[{JS_WS_CLASS}]*#{{1,6}}[{JS_WS_CLASS}]*리뷰어[{JS_WS_CLASS}]*판정")
);
lre!(
    LEAD_OWNER,
    &format!(r"^[{JS_WS_CLASS}]*#{{1,6}}[{JS_WS_CLASS}]*(사용자[{JS_WS_CLASS}]*결정|결정[{JS_WS_CLASS}]*이슈)")
);
lre!(TRAIL_DOT_WS2, &format!(r"[.{JS_WS_CLASS}]+$"));
lre!(DRIVE_REL_HEAD, r"^[a-zA-Z]:");
lre!(STREAM_DRIVE, r"^[a-zA-Z]:");

const WORK_DENY: &str = "작업 모드는 이 하달의 gh issue·git -C <대상 프로젝트·통합 폴더·이슈 워크트리> 정해진 모양·run-worker·merge-adapter-enqueue 스크립트만 실행한다";
const WORKER_DENY: &str = "워커는 정해진 명령(node --test, npm test, python -m pytest·unittest, git status·diff·log·show·add·commit 등)만 쓸 수 있다. 네트워크·파일 조작·셸 명령은 쓸 수 없다";
const PYTHON_DENY: &str = "python은 정해진 모양만 쓸 수 있다: python -m unittest [discover [-s·-t 폴더]] [-v -q -f -b] [경로·이름…], python -m pytest [-q -v -vv -x -s --tb=short] [경로…]";
const NODE_NPM_DENY: &str = "node·npm은 정해진 모양(node --test [워크트리 안 경로…], npm test, npm run test)만 쓸 수 있다";
const RESEARCH_DENY: &str = "조사 모드는 gh issue comment·view(조사 이슈 하나), git -C <대상 프로젝트> status·log·diff·rev-parse·show 읽기 명령만 실행한다";
const REFLECT_DENY: &str = "반영 모드는 node <하네스>/operator/merge-adapter-land.mjs --handoff <자기 하달>과 git -C <대상 프로젝트> status·log·diff·rev-parse·show 읽기 명령만 실행한다";
const GUARDED_SEGMENTS: [&str; 4] = [".git", ".gitmodules", ".gitattributes", ".claude"];
const GUARDED_FILES: [&str; 2] = ["claude.md", "agents.md"];
const WORKER_GUARDED_FILES: [&str; 4] = ["claude.md", "agents.md", "claude.local.md", ".mcp.json"];

fn tok(tokens: &[String], i: usize) -> Option<&str> {
    tokens.get(i).map(|s| s.as_str())
}
fn t_eq(tokens: &[String], i: usize, s: &str) -> bool {
    tok(tokens, i) == Some(s)
}

pub fn role_of(input: &Value, config: &Value) -> String {
    let role = get(config, "role");
    if truthy(role) && eq_str(get(input, "agent_type"), "worker") {
        return "worker".to_string();
    }
    match role {
        None | Some(Value::Null) => "coordinator".to_string(),
        other => js_str(other),
    }
}

pub struct Names {
    pub integration_branch: String,
    pub worktree: Option<String>,
    pub integration_folder: String,
}

fn base_dir(run_dir: &Value) -> String {
    js_str(Some(run_dir)).replace('\\', "/").trim_end_matches('/').to_string()
}

pub fn handoff_names(handoff: &Value, issue: Option<&str>, run_dir: &Value) -> Result<Names, String> {
    let h = js_str(Some(handoff));
    if !CHECK_HANDOFF.is_match(&h) {
        return Err(format!("하달 이름이 올바르지 않습니다: {h}"));
    }
    let r = base_dir(run_dir);
    Ok(Names {
        integration_branch: format!("integration/{h}"),
        worktree: issue.map(|n| format!("{r}/worktrees/{h}/issue-{n}")),
        integration_folder: format!("{r}/worktrees/{h}/integration"),
    })
}

#[derive(Clone, Copy)]
enum Wk {
    Handoff,
    Num,
    Model,
    Base,
    Yes,
    Hex12,
}

fn work_flag_ok(kind: Wk, v: &str, config: &Value) -> bool {
    let handoff = get(config, "handoff");
    match kind {
        Wk::Handoff => matches!(handoff, Some(Value::String(h)) if h == v),
        Wk::Num => NUM.is_match(v),
        Wk::Model => MODEL.is_match(v),
        Wk::Yes => v == "yes",
        Wk::Hex12 => HEX12.is_match(v),
        Wk::Base => {
            if v == "main" {
                return true;
            }
            let h = js_str(handoff);
            let own = Regex::new(&format!("^{h}/issue-[1-9][0-9]{{0,8}}$")).map(|r| r.is_match(v)).unwrap_or(false);
            if own {
                return true;
            }
            match get(config, "baseHandoff") {
                Some(Value::String(b)) if HANDOFF_RE.is_match(b) && *b != h => Regex::new(&format!("^{b}/issue-[1-9][0-9]{{0,8}}$")).map(|r| r.is_match(v)).unwrap_or(false),
                _ => false,
            }
        }
    }
}

pub fn operator_work_script_ok(tokens: &[String], config: &Value, cwd: Option<&Value>) -> bool {
    let Some(bin) = tok(tokens, 0) else { return false };
    let Some(script) = tok(tokens, 1).filter(|s| !s.is_empty()) else { return false };
    let rest = &tokens[2..];
    if bin != "node" || !truthy(get(config, "handoff")) || rest.len() % 2 != 0 {
        return false;
    }
    let p = resolve_from(&js_or_run_dir(cwd, config), script);
    let dir = format!("{}/operator/", norm_path(&cs(config, "harnessDir")));
    if !p.starts_with(&dir) {
        return false;
    }
    let name = &p[dir.len()..];
    let (flags, required): (Vec<(&str, Wk)>, Vec<&str>) = match name {
        "run-worker.mjs" => (
            vec![("--handoff", Wk::Handoff), ("--issue", Wk::Num), ("--model", Wk::Model), ("--base", Wk::Base), ("--detach", Wk::Yes), ("--answer", Wk::Yes)],
            vec!["--handoff", "--issue", "--model"],
        ),
        "merge-adapter-enqueue.mjs" => (vec![("--handoff", Wk::Handoff)], vec!["--handoff"]),
        "wait-operator.mjs" => (vec![("--wait", Wk::Hex12)], vec!["--wait"]),
        "result-draft.mjs" => (vec![("--handoff", Wk::Handoff), ("--issue", Wk::Num)], vec!["--handoff", "--issue"]),
        "ask-advisor.mjs" => (vec![("--handoff", Wk::Handoff), ("--issue", Wk::Num)], vec!["--handoff", "--issue"]),
        _ => return false,
    };
    let mut seen: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let flag = rest[i].as_str();
        let Some((_, kind)) = flags.iter().find(|(f, _)| *f == flag) else { return false };
        if seen.contains(&flag) || !work_flag_ok(*kind, &rest[i + 1], config) {
            return false;
        }
        seen.push(flag);
        i += 2;
    }
    required.iter().all(|f| seen.contains(f))
}

// ---- gh issue ----
#[derive(Clone, Copy)]
enum Fk {
    Plain,
    Json,
    State,
    Limit,
    Repo,
    Label,
    Body,
}
struct GhSpec {
    pos: usize,
    flags: &'static [(&'static str, Fk)],
    required: &'static [&'static str],
}
fn gh_spec(sub: &str) -> Option<GhSpec> {
    Some(match sub {
        "view" => GhSpec { pos: 1, flags: &[("--repo", Fk::Repo), ("--comments", Fk::Plain), ("--json", Fk::Json)], required: &[] },
        "list" => GhSpec { pos: 0, flags: &[("--repo", Fk::Repo), ("--state", Fk::State), ("--label", Fk::Label), ("--json", Fk::Json), ("--limit", Fk::Limit)], required: &[] },
        "comment" => GhSpec { pos: 1, flags: &[("--repo", Fk::Repo), ("--body-file", Fk::Body), ("-F", Fk::Body)], required: &["body"] },
        "edit" => GhSpec { pos: 1, flags: &[("--repo", Fk::Repo), ("--add-label", Fk::Label), ("--remove-label", Fk::Label)], required: &["label"] },
        _ => return None,
    })
}

fn gh_issue(tokens: &[String], config: &Value, deps: &dyn Deps, cwd: &str) -> Res {
    let sub = tok(tokens, 2);
    let Some(spec) = sub.and_then(gh_spec) else {
        return Ok(deny(format!("gh issue {}은 작업 모드에서 쓸 수 없다 (comment·edit·view·list만)", sub.unwrap_or(""))));
    };
    let sub = sub.unwrap();
    let rest: &[String] = if tokens.len() > 3 { &tokens[3..] } else { &[] };
    let mut kinds: HashMap<String, u32> = HashMap::new();
    let mut positional = 0usize;
    let designated = cs(config, "designatedRepo");
    let clone = cs(config, "issuesClone");
    let mut i = 0usize;
    while i < rest.len() {
        let t = rest[i].as_str();
        if !t.starts_with('-') {
            positional += 1;
            if positional > spec.pos || !NUM.is_match(t) {
                return Ok(deny("gh issue 인자 모양이 올바르지 않다 (이슈 번호는 숫자 하나)"));
            }
            i += 1;
            continue;
        }
        let Some((_, kind)) = spec.flags.iter().find(|(f, _)| *f == t) else {
            return Ok(deny(format!("gh issue {sub}에서 {t} 옵션은 쓸 수 없다")));
        };
        if matches!(kind, Fk::Plain) {
            *kinds.entry(t.to_string()).or_insert(0) += 1;
            i += 1;
            continue;
        }
        i += 1;
        let Some(v) = rest.get(i).map(|s| s.as_str()) else {
            return Ok(deny(format!("{t}에 값이 없다")));
        };
        let name = match kind {
            Fk::Json | Fk::State | Fk::Limit => t.to_string(),
            Fk::Repo => "repo".to_string(),
            Fk::Label => "label".to_string(),
            Fk::Body => "body".to_string(),
            Fk::Plain => unreachable!(),
        };
        let count = {
            let c = kinds.entry(name.clone()).or_insert(0);
            *c += 1;
            *c
        };
        match kind {
            Fk::Json | Fk::State | Fk::Limit => {
                let ok = match kind {
                    Fk::Json => JSON_FIELDS.is_match(v),
                    Fk::State => GH_STATE.is_match(v),
                    _ => GH_LIMIT.is_match(v),
                };
                if !ok || count > 1 {
                    return Ok(deny(format!("{t} 값이 올바르지 않다")));
                }
            }
            Fk::Repo => {
                if !matches!(get(config, "designatedRepo"), Some(Value::String(d)) if d == v) {
                    return Ok(deny(format!("이슈는 지정 저장소({designated})에만 쓴다")));
                }
            }
            Fk::Label => {
                if !STATES.contains(&v) {
                    return Ok(deny(format!("라벨은 상태 라벨({})만 쓸 수 있다", STATES.join(", "))));
                }
            }
            Fk::Body => {
                if !ABS.is_match(v) {
                    return Ok(deny("본문 파일은 절대 경로로만 쓴다 (비밀값 검사와 gh가 같은 파일을 읽도록)"));
                }
                let body_count = *kinds.get("body").unwrap_or(&0);
                if !is_inside(&resolve_from(cwd, v), &format!("{clone}/.drafts")) || body_count > 1 {
                    return Ok(deny(format!("본문 파일은 {clone}/.drafts/ 안에 하나만 둔다")));
                }
            }
            Fk::Plain => {}
        }
        i += 1;
    }
    if *kinds.get("repo").unwrap_or(&0) != 1 {
        return Ok(deny("--repo를 정확히 한 번 명시하라"));
    }
    if positional != spec.pos {
        return Ok(deny("이슈 번호가 필요하다"));
    }
    if !spec.required.iter().all(|k| *kinds.get(*k).unwrap_or(&0) > 0) {
        return Ok(deny(format!("gh issue {sub}에 필요한 옵션이 빠졌다")));
    }
    if sub == "comment" {
        let mut files: Vec<&String> = Vec::new();
        for (idx, t) in rest.iter().enumerate() {
            if t == "--body-file" || t == "-F" {
                if let Some(n) = rest.get(idx + 1) {
                    files.push(n);
                }
            }
        }
        for f in files {
            let text: Option<Value> = if deps.has_read_file() { deps.read_file(&Value::String(f.clone())).ok().flatten() } else { None };
            let lead = match &text {
                None => String::new(),
                Some(t) => lead_line(&js_str(Some(t))),
            };
            if LEAD_VERDICT.is_match(&lead) {
                return Ok(deny(format!("리뷰어 판정 댓글(`{VERDICT_HEAD}`)은 오퍼레이터가 올릴 수 없다. 판정은 리뷰어의 일이다")));
            }
            if LEAD_OWNER.is_match(&lead) {
                return Ok(deny(format!("`{OWNER_DECISION_HEAD}`·`{DECISION_LINKS_HEAD}` 댓글은 오퍼레이터가 올릴 수 없다")));
            }
        }
    }
    if sub == "comment" || sub == "edit" {
        let vis = if deps.has_visibility() { deps.visibility(&Value::String(designated.clone()))? } else { Some(Value::Null) };
        if !matches!(&vis, Some(Value::String(s)) if s == "PRIVATE") {
            return Ok(deny(format!("지정 저장소가 비공개로 확인되지 않아({}) 쓰지 않는다. 사용자에게 알려라", js_str(vis.as_ref()))));
        }
    }
    Ok(allow())
}

// ---- git ----
fn read_only_ok(sub: &str, a: &str) -> bool {
    match sub {
        "status" => ["-s", "--short", "--porcelain", "-b", "--branch"].contains(&a),
        "log" => ["--oneline", "--stat", "-n"].contains(&a) || READ_LOG_N.is_match(a) || plain_ref(a),
        "diff" => ["--stat", "--cached", "--name-only", "--name-status"].contains(&a) || plain_ref(a),
        "rev-parse" => ["HEAD", "--short", "--abbrev-ref", "--show-toplevel"].contains(&a),
        "show" => ["--stat", "--oneline", "--name-only"].contains(&a) || plain_ref(a),
        _ => false,
    }
}
fn is_read_only_sub(sub: &str) -> bool {
    matches!(sub, "status" | "log" | "diff" | "rev-parse" | "show")
}

fn git_cmd(tokens: &[String], config: &Value, cwd: &str) -> Res {
    if !t_eq(tokens, 1, "-C") || tokens.len() < 4 {
        return Ok(deny(WORK_DENY));
    }
    let at = |p: &str| resolve_from(cwd, p);
    let handoff = js_str(get(config, "handoff"));
    let run_dir = get(config, "runDir").cloned().unwrap_or(Value::Null);
    let handoff_v = get(config, "handoff").cloned().unwrap_or(Value::Null);
    let memo = at(&cs(config, "targetProject"));
    let names = |n: Option<&str>| handoff_names(&handoff_v, n, &run_dir);
    let top = names(None)?;
    let integ = norm_path(&top.integration_folder);
    let integ_branch = top.integration_branch.clone();
    let issue_of_branch = |b: Option<&str>| -> Option<String> {
        let c = ISSUE_BRANCH.captures(b.unwrap_or(""))?;
        if c[1] == handoff { Some(c[2].to_string()) } else { None }
    };
    let own_branch = |b: Option<&str>| b == Some(integ_branch.as_str()) || issue_of_branch(b).is_some();
    let issue_of_path = |p: &str| -> Option<String> {
        let prefix = format!("{}/worktrees/{}/issue-", norm_path(&cs(config, "runDir")), handoff.to_lowercase());
        let n = if p.starts_with(&prefix) { &p[prefix.len()..] } else { "" };
        if NUM.is_match(n) && names(Some(n)).ok().and_then(|x| x.worktree).map(|w| norm_path(&w)) == Some(p.to_string()) { Some(n.to_string()) } else { None }
    };
    let ctx = at(&tokens[2]);
    let sub = tok(tokens, 3);
    let rest: &[String] = &tokens[4..];
    let sub_s = sub.unwrap_or("");
    let bad = || deny(format!("git {sub_s}의 이 모양은 작업 모드에서 허용하지 않는다"));

    if sub.map(is_read_only_sub).unwrap_or(false) {
        if ctx != memo && ctx != integ && issue_of_path(&ctx).is_none() {
            return Ok(deny("읽기 명령은 대상 프로젝트·이 하달의 통합 폴더·이슈 워크트리에서만 쓴다"));
        }
        return Ok(if rest.iter().all(|a| read_only_ok(sub_s, a)) { allow() } else { bad() });
    }
    if sub == Some("worktree") && ctx == memo {
        let act = tok(rest, 0);
        if act == Some("list") && rest.len() == 1 {
            return Ok(allow());
        }
        if act == Some("remove") {
            let target = if rest.len() == 2 {
                Some(rest[1].as_str())
            } else if rest.len() == 3 && rest[1] == "--force" {
                Some(rest[2].as_str())
            } else {
                None
            };
            let Some(target) = target else { return Ok(bad()) };
            let p = at(target);
            return Ok(if p == integ || issue_of_path(&p).is_some() { allow() } else { deny("이 하달의 워크트리·통합 폴더만 지울 수 있다") });
        }
        if act == Some("add") && rest.len() == 5 && rest[2] == "-b" {
            let (path, branch, base) = (rest[1].as_str(), rest[3].as_str(), rest[4].as_str());
            let p = at(path);
            if branch == integ_branch {
                return Ok(if p == integ && base == "main" { allow() } else { deny("통합 워크트리는 통합 폴더에 main에서 만든다") });
            }
            if let Some(n) = issue_of_branch(Some(branch)) {
                let wt = names(Some(&n))?.worktree.map(|w| norm_path(&w));
                if Some(&p) == wt.as_ref() && (base == "main" || base == integ_branch) {
                    return Ok(allow());
                }
            }
            return Ok(deny("워크트리 경로·브랜치 이름이 이 하달의 것이 아니거나 시작점이 올바르지 않다"));
        }
        return Ok(bad());
    }
    if sub == Some("branch") && ctx == memo {
        return Ok(if rest.len() == 2 && rest[0] == "-D" && own_branch(Some(&rest[1])) { allow() } else { deny("이 하달의 브랜치만 -D로 지울 수 있다") });
    }
    if ctx == integ {
        if sub == Some("merge") {
            let ok = rest.len() == 4 && rest[0] == "--no-ff" && issue_of_branch(Some(&rest[1])).is_some() && rest[2] == "-m" && !rest[3].is_empty();
            return Ok(if ok { allow() } else { deny("병합은 git -C <통합 폴더> merge --no-ff <이 하달의 이슈 브랜치> -m <메시지> 모양만 쓴다") });
        }
        if sub == Some("commit") {
            return Ok(if rest.len() == 2 && rest[0] == "-m" && !rest[1].is_empty() { allow() } else { bad() });
        }
        if sub == Some("add") {
            let path_ok = |a: &str| {
                a == "-A" || (!a.starts_with('-') && !a.starts_with(':') && is_inside(&resolve_from(&integ, a), &integ) && !resolve_from(&integ, a).split('/').any(|s| s == ".git"))
            };
            return Ok(if !rest.is_empty() && rest.iter().all(|a| path_ok(a)) { allow() } else { deny("add는 통합 폴더 안 경로나 -A만 쓴다") });
        }
    }
    Ok(deny(format!("git {sub_s}은 작업 모드에서 이 경로에 쓸 수 없다. main을 바꾸는 명령은 허용하지 않는다")))
}

fn unsafe_msg() -> Decision {
    deny("명령 연결·치환·확장·이스케이프·리다이렉트는 쓸 수 없다. 명령은 하나씩 실행하라")
}

fn command_of(input: &Value) -> String {
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    str_or_empty(ti.and_then(|t| get(t, "command")))
}

fn operator_work_bash(input: &Value, config: &Value, deps: &dyn Deps) -> Res {
    let (tokens, unsafe_) = tokenize(&command_of(input));
    if unsafe_ {
        return Ok(unsafe_msg());
    }
    let cwd = js_or_run_dir(get(input, "cwd"), config);
    let handoff_v = get(config, "handoff").cloned().unwrap_or(Value::Null);
    let run_dir = get(config, "runDir").cloned().unwrap_or(Value::Null);
    if handoff_names(&handoff_v, None, &run_dir).is_err() {
        return Ok(deny("작업 모드의 하달 이름 설정이 올바르지 않다"));
    }
    if t_eq(&tokens, 0, "node") && operator_work_script_ok(&tokens, config, get(input, "cwd")) {
        return Ok(allow());
    }
    if t_eq(&tokens, 0, "gh") && t_eq(&tokens, 1, "issue") {
        return gh_issue(&tokens, config, deps, &cwd);
    }
    if t_eq(&tokens, 0, "git") {
        return git_cmd(&tokens, config, &cwd);
    }
    Ok(deny(WORK_DENY))
}

const WRITE_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

fn file_of(ti: Option<&Value>) -> Option<&Value> {
    or_val(ti.and_then(|t| get(t, "file_path")), ti.and_then(|t| get(t, "notebook_path")))
}

fn seg_guarded(seg: &str) -> String {
    let first = seg.split(':').next().unwrap_or("");
    TRAIL_DOT_WS2.replace(first, "").to_lowercase()
}

pub fn decide_operator_work(input: &Value, config: &Value, deps: &dyn Deps) -> Res {
    let tool_v = get(input, "tool_name");
    let tool = tool_v.and_then(|v| v.as_str());
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    if matches!(tool, Some("Read") | Some("Grep") | Some("Glob")) {
        return Ok(allow());
    }
    if tool == Some("Bash") {
        return operator_work_bash(input, config, deps);
    }
    if tool.map(|t| WRITE_TOOLS.contains(&t)).unwrap_or(false) {
        let tool = tool.unwrap();
        let file = file_of(ti);
        if !truthy(file) {
            return Ok(deny("쓸 파일 경로가 없다"));
        }
        let handoff_v = get(config, "handoff").cloned().unwrap_or(Value::Null);
        let run_dir = get(config, "runDir").cloned().unwrap_or(Value::Null);
        let integ = match handoff_names(&handoff_v, None, &run_dir) {
            Ok(n) => n.integration_folder,
            Err(_) => return Ok(deny("작업 모드의 하달 이름 설정이 올바르지 않다")),
        };
        let lex = resolve_from(&js_or_run_dir(get(input, "cwd"), config), &js_str(file));
        let real = real_of(&Value::String(lex.clone()), deps)?;
        let drafts = format!("{}/.drafts", cs(config, "issuesClone"));
        let mut roots = vec![integ.clone()];
        if tool == "Write" || tool == "Edit" {
            roots.push(drafts.clone());
        }
        let guarded = |p: &str| -> bool {
            if !is_inside(p, &integ) {
                return false;
            }
            let skip = utf16_len(&norm_path(&integ)) + 1;
            let below: Vec<String> = utf16_skip(p, skip).split('/').map(|s| s.to_string()).collect();
            below.iter().enumerate().any(|(i, seg)| {
                let n = seg_guarded(seg);
                GUARDED_SEGMENTS.contains(&n.as_str()) || GIT_SHORT.is_match(&n) || (i == below.len() - 1 && GUARDED_FILES.contains(&n.as_str()))
            })
        };
        if guarded(&lex) || guarded(&real) {
            return Ok(deny("통합 폴더의 .git·설정 파일(.gitmodules, .gitattributes, .claude, CLAUDE.md, AGENTS.md)은 쓸 수 없다"));
        }
        let in_roots = |p: &str| roots.iter().any(|r| is_inside(p, r));
        if !in_roots(&lex) || !in_roots(&real) {
            let extra = if tool == "Write" || tool == "Edit" { format!("{}/.drafts/ 또는 ", cs(config, "issuesClone")) } else { String::new() };
            return Ok(deny(format!("{tool}은 {extra}이 하달의 통합 폴더({integ}) 안에서만 쓸 수 있다")));
        }
        return Ok(allow());
    }
    if matches!(tool, Some("Agent") | Some("Task")) {
        return Ok(deny("작업 모드는 하위 에이전트를 부르지 않는다. 구현은 run-worker 스크립트로 맡겨라"));
    }
    Ok(deny(format!("작업 모드는 {} 도구를 쓸 수 없다", js_str(tool_v))))
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}
fn utf16_skip(s: &str, n: usize) -> String {
    let u: Vec<u16> = s.encode_utf16().collect();
    String::from_utf16_lossy(&u[n.min(u.len())..])
}

// ---- 워커 ----
fn worker_guarded(p: &str, root: &str) -> bool {
    if !is_inside(p, root) {
        return false;
    }
    let skip = utf16_len(root) + 1;
    let below: Vec<String> = utf16_skip(&norm_path(p), skip).split('/').map(|s| s.to_string()).collect();
    below.iter().enumerate().any(|(i, seg)| {
        let n = seg_guarded(seg);
        GUARDED_SEGMENTS.contains(&n.as_str()) || TILDE_DIGIT.is_match(&n) || (i == below.len() - 1 && WORKER_GUARDED_FILES.contains(&n.as_str()))
    })
}

fn drive_relative(p: &str) -> bool {
    let mut it = p.chars();
    match (it.next(), it.next(), it.next()) {
        (Some(a), Some(':'), third) if a.is_ascii_alphabetic() => !matches!(third, Some('\\') | Some('/')),
        _ => false,
    }
}
fn unsafe_path_arg(p: &str) -> bool {
    p.starts_with('~') || UNSAFE_GLOB.is_match(p) || SEG_SPLIT.split(p).any(|s| TILDE_DIGIT.is_match(s))
}

fn real_of_path(lex: &str, deps: &dyn Deps) -> Result<String, String> {
    real_of(&Value::String(lex.to_string()), deps)
}

fn worker_python(args: &[String], in_tree: &dyn Fn(&str) -> Result<bool, String>, root: &str) -> Res {
    let m = tok(args, 0);
    let md = tok(args, 1);
    let rest: &[String] = if args.len() > 2 { &args[2..] } else { &[] };
    if m != Some("-m") || !matches!(md, Some("unittest") | Some("pytest")) {
        return Ok(deny(WORKER_DENY));
    }
    let md = md.unwrap();
    let flag_re: &Regex = if md == "unittest" { &UNIT_FLAG } else { &PYTEST_FLAG };
    let discover = md == "unittest" && t_eq(rest, 0, "discover");
    let mut paths: Vec<String> = Vec::new();
    let mut i = if discover { 1 } else { 0 };
    while i < rest.len() {
        let mut a: Option<&str> = Some(&rest[i]);
        if flag_re.is_match(rest[i].as_str()) {
            i += 1;
            continue;
        }
        if discover && (rest[i] == "-s" || rest[i] == "-t") {
            i += 1;
            a = rest.get(i).map(|s| s.as_str());
        }
        let Some(a) = a.filter(|s| !s.is_empty()) else { return Ok(deny(PYTHON_DENY)) };
        if a.starts_with('-') || a.starts_with('@') {
            return Ok(deny(PYTHON_DENY));
        }
        paths.push(if md == "pytest" { a.split("::").next().unwrap_or("").to_string() } else { a.to_string() });
        i += 1;
    }
    for p in &paths {
        if p.is_empty() || !in_tree(p)? {
            return Ok(deny(format!("python 시험의 경로는 워크트리 안 경로만 쓴다 ({root})")));
        }
    }
    Ok(allow())
}

fn worker_git_arg_ok(sub: &str, a: &str) -> bool {
    match sub {
        "status" => ["-s", "--short", "--porcelain", "-b", "--branch"].contains(&a),
        "diff" => ["--stat", "--cached", "--name-only", "--name-status"].contains(&a) || plain_ref(a),
        "log" => ["--oneline", "--stat", "-n"].contains(&a) || READ_LOG_N.is_match(a) || plain_ref(a),
        "show" => ["--stat", "--oneline", "--name-only"].contains(&a) || plain_ref(a),
        "rev-parse" => ["HEAD", "--short", "--abbrev-ref"].contains(&a),
        _ => false,
    }
}

fn worker_bash(input: &Value, config: &Value, deps: &dyn Deps, root: &str) -> Res {
    let (tokens, unsafe_) = tokenize(&command_of(input));
    if unsafe_ {
        return Ok(unsafe_msg());
    }
    let worktree = cs(config, "worktree");
    let cwd = resolve_from(&worktree, &js_str(or_val(get(input, "cwd"), get(config, "worktree"))));
    if !is_inside(&cwd, root) || !is_inside(&real_of_path(&cwd, deps)?, root) {
        return Ok(deny(format!("워커의 명령은 자기 워크트리({root}) 안에서만 실행한다")));
    }
    let in_tree = |p: &str| -> Result<bool, String> {
        if drive_relative(p) || unsafe_path_arg(p) {
            return Ok(false);
        }
        let lex = resolve_from(&cwd, p);
        Ok(is_inside(&lex, root) && is_inside(&real_of_path(&lex, deps)?, root))
    };
    let head = tok(&tokens, 0);
    let sub = tok(&tokens, 1);
    let rest: &[String] = if tokens.len() > 2 { &tokens[2..] } else { &[] };

    if matches!(head, Some("node") | Some("npm") | Some("npx")) {
        if head == Some("npm") {
            let ok = (sub == Some("test") && rest.is_empty()) || (sub == Some("run") && rest.len() == 1 && rest[0] == "test");
            return Ok(if ok { allow() } else { deny(NODE_NPM_DENY) });
        }
        if head != Some("node") || sub != Some("--test") || rest.iter().any(|a| a.starts_with('-')) {
            return Ok(deny(NODE_NPM_DENY));
        }
        for a in rest {
            if !in_tree(a)? {
                return Ok(deny(format!("node --test의 경로는 워크트리 안 경로만 쓴다 ({root})")));
            }
        }
        return Ok(allow());
    }
    if head == Some("python") {
        return worker_python(&tokens[1..], &in_tree, root);
    }
    if head == Some("git") {
        if sub.map(|s| s.starts_with('-')).unwrap_or(false) {
            return Ok(deny("git 전역 옵션(-C, -c, --git-dir, --work-tree 등)은 워커가 쓸 수 없다"));
        }
        let sub_s = sub.unwrap_or("");
        if !matches!(sub, Some("status") | Some("diff") | Some("log") | Some("show") | Some("add") | Some("commit") | Some("rev-parse") | Some("branch")) {
            return Ok(deny(format!("git {sub_s}은 워커가 쓸 수 없는 git 하위 명령이다")));
        }
        let bad = || deny(format!("git {sub_s}의 이 모양은 워커가 쓸 수 없는 git 사용법이라 허용하지 않는다"));
        if matches!(sub, Some("status") | Some("diff") | Some("log") | Some("show") | Some("rev-parse")) {
            return Ok(if !rest.is_empty() || sub != Some("rev-parse") { if rest.iter().all(|a| worker_git_arg_ok(sub_s, a)) { allow() } else { bad() } } else { bad() });
        }
        if sub == Some("branch") {
            return Ok(if rest.len() == 1 && rest[0] == "--show-current" { allow() } else { bad() });
        }
        if sub == Some("commit") {
            if rest.is_empty() || rest.len() % 2 != 0 {
                return Ok(bad());
            }
            let mut i = 0;
            while i < rest.len() {
                if rest[i] != "-m" || rest[i + 1].is_empty() {
                    return Ok(bad());
                }
                i += 2;
            }
            return Ok(allow());
        }
        // add
        if rest.is_empty() {
            return Ok(bad());
        }
        for a in rest {
            if a == "-A" {
                continue;
            }
            if a.starts_with('-') || a.starts_with(':') {
                return Ok(bad());
            }
            if !in_tree(a)? {
                return Ok(deny(format!("git add는 워크트리 안 경로만 쓴다 ({root})")));
            }
            let lex = resolve_from(&cwd, a);
            if worker_guarded(&lex, root) || worker_guarded(&real_of_path(&lex, deps)?, root) {
                return Ok(deny(".git·설정 파일(.gitmodules, .gitattributes, .claude, CLAUDE.md, AGENTS.md 등)은 add할 수 없다"));
            }
        }
        return Ok(allow());
    }
    Ok(deny(WORKER_DENY))
}

pub fn decide_worker(input: &Value, config: &Value, deps: &dyn Deps) -> Res {
    let tool_v = get(input, "tool_name");
    let tool = tool_v.and_then(|v| v.as_str());
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    let wt = get(config, "worktree");
    let wt_ok = matches!(wt, Some(Value::String(s)) if ABS.is_match(s) && utf16_len(&norm_path(s)) >= 4);
    if !wt_ok {
        return Ok(deny("워커의 워크트리 설정(config.worktree, 절대 경로)이 없어 모든 도구를 거부한다"));
    }
    let root = norm_path(wt.and_then(|v| v.as_str()).unwrap_or(""));
    if matches!(tool, Some("Read") | Some("Grep") | Some("Glob")) {
        return Ok(allow());
    }
    if tool == Some("Bash") {
        return worker_bash(input, config, deps, &root);
    }
    if tool.map(|t| WRITE_TOOLS.contains(&t)).unwrap_or(false) {
        let tool = tool.unwrap();
        let file = file_of(ti);
        if !truthy(file) {
            return Ok(deny("쓸 파일 경로가 없다"));
        }
        let file_s = js_str(file);
        if drive_relative(&file_s) {
            return Ok(deny(format!("{tool}은 워커 자기 워크트리 안에서만 쓸 수 있다 (드라이브 상대 경로는 쓸 수 없다)")));
        }
        let lex = resolve_from(&js_str(or_val(get(input, "cwd"), Some(&Value::String(root.clone())))), &file_s);
        let real = real_of_path(&lex, deps)?;
        if worker_guarded(&lex, &root) || worker_guarded(&real, &root) {
            return Ok(deny("워크트리의 .git·설정 파일(.gitmodules, .gitattributes, .claude, CLAUDE.md, AGENTS.md, CLAUDE.local.md, .mcp.json)은 쓸 수 없다"));
        }
        if !is_inside(&lex, &root) || !is_inside(&real, &root) {
            return Ok(deny(format!("{tool}은 워커 자기 워크트리 안에서만 쓸 수 있다 ({root})")));
        }
        return Ok(allow());
    }
    Ok(deny(format!("워커는 {} 도구를 쓸 수 없다", js_str(tool_v))))
}

// ---- 조사·반영 ----
fn gate_config(config: &Value, label: &str, need_issue: bool) -> Option<Decision> {
    let ok_h = matches!(get(config, "handoff"), Some(Value::String(h)) if HANDOFF_RE.is_match(h));
    if !ok_h {
        return Some(deny(format!("{label} 모드의 하달 설정(config.handoff, h<번호>)이 없거나 올바르지 않아 모든 도구를 거부한다")));
    }
    if need_issue {
        let ok = match get(config, "issue") {
            Some(Value::Number(n)) => n.as_f64().map(|f| f.fract() == 0.0 && f.abs() <= 9007199254740991.0 && f > 0.0).unwrap_or(false),
            _ => false,
        };
        if !ok {
            return Some(deny(format!("{label} 모드의 조사 이슈 설정(config.issue, 양의 정수)이 없거나 올바르지 않아 모든 도구를 거부한다")));
        }
    }
    None
}

fn drafts_only_write(input: &Value, config: &Value, deps: &dyn Deps, label: &str) -> Res {
    let tool_v = get(input, "tool_name");
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    let drafts = format!("{}/.drafts", cs(config, "issuesClone"));
    if !eq_str(tool_v, "Write") {
        return Ok(deny(format!("{label} 모드는 Write로 {drafts}/ 안에만 쓴다 ({}은 쓸 수 없다)", js_str(tool_v))));
    }
    let file = ti.and_then(|t| get(t, "file_path"));
    if !truthy(file) {
        return Ok(deny("쓸 파일 경로가 없다"));
    }
    let file_s = js_str(file);
    if drive_relative(&file_s) || DRIVE_REL_HEAD.replace(&file_s, "").contains(':') {
        return Ok(deny(format!("{label} 모드는 드라이브 상대 경로·':스트림' 이름으로 쓸 수 없다 ({drafts}/ 안의 일반 파일만)")));
    }
    let lex = resolve_from(&js_or_run_dir(get(input, "cwd"), config), &file_s);
    let real = real_of_path(&lex, deps)?;
    let target = cs(config, "targetProject");
    if is_inside(&lex, &target) || is_inside(&real, &target) {
        return Ok(deny("대상 프로젝트는 읽기 전용이라 쓸 수 없다"));
    }
    if !is_inside(&lex, &drafts) || !is_inside(&real, &drafts) {
        return Ok(deny(format!("{label} 모드는 {drafts}/ 안에서만 쓸 수 있다")));
    }
    Ok(allow())
}

fn memo_git_read_only(tokens: &[String], config: &Value, cwd: &str, deny_msg: &str) -> Res {
    if !t_eq(tokens, 1, "-C") || tokens.len() < 4 || !is_read_only_sub(&tokens[3]) {
        return Ok(deny(deny_msg));
    }
    if resolve_from(cwd, &tokens[2]) != resolve_from(cwd, &cs(config, "targetProject")) {
        return Ok(deny("읽기 명령은 대상 프로젝트에서만 쓴다"));
    }
    Ok(if tokens[4..].iter().all(|a| read_only_ok(&tokens[3], a)) { allow() } else { deny(format!("git {}의 이 모양은 읽기 전용 모드에서 허용하지 않는다", tokens[3])) })
}

fn research_gh(tokens: &[String], config: &Value, deps: &dyn Deps, cwd: &str) -> Res {
    let sub = tok(tokens, 2);
    let allowed: &[&str] = match sub {
        Some("comment") => &["--repo", "--body-file"],
        Some("view") => &["--repo", "--comments"],
        _ => return Ok(deny(RESEARCH_DENY)),
    };
    let issue = cs(config, "issue");
    if tok(tokens, 3) != Some(issue.as_str()) {
        return Ok(deny(format!("조사 이슈 #{issue}에만 쓸 수 있다 (다른 이슈 번호는 거부)")));
    }
    let rest: &[String] = if tokens.len() > 4 { &tokens[4..] } else { &[] };
    let mut seen: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let f = rest[i].as_str();
        if !allowed.contains(&f) || seen.contains(&f) {
            return Ok(deny(format!("gh issue {}에서 {f}는 쓸 수 없거나 한 번만 쓸 수 있다 (허용: {})", sub.unwrap(), allowed.join(", "))));
        }
        seen.push(f);
        if f != "--comments" {
            i += 1;
        }
        i += 1;
    }
    if !seen.contains(&"--repo") {
        return Ok(deny("--repo를 정확히 한 번 명시하라"));
    }
    if sub == Some("comment") && !seen.contains(&"--body-file") {
        return Ok(deny("gh issue comment에 --body-file(본문 파일)이 필요하다"));
    }
    gh_issue(tokens, config, deps, cwd)
}

fn read_only_bash(input: &Value, config: &Value, deny_msg: &str, extra: &dyn Fn(&[String], &str) -> Result<Option<Decision>, String>) -> Res {
    let (tokens, unsafe_) = tokenize(&command_of(input));
    if unsafe_ {
        return Ok(unsafe_msg());
    }
    let cwd = js_or_run_dir(get(input, "cwd"), config);
    if let Some(r) = extra(&tokens, &cwd)? {
        return Ok(r);
    }
    if t_eq(&tokens, 0, "git") {
        return memo_git_read_only(&tokens, config, &cwd, deny_msg);
    }
    Ok(deny(deny_msg))
}

pub fn decide_operator_research(input: &Value, config: &Value, deps: &dyn Deps) -> Res {
    if let Some(bad) = gate_config(config, "조사", true) {
        return Ok(bad);
    }
    let tool_v = get(input, "tool_name");
    let tool = tool_v.and_then(|v| v.as_str());
    let ti = get(input, "tool_input").filter(|v| truthy(Some(v)));
    if matches!(tool, Some("Read") | Some("Grep") | Some("Glob")) {
        return Ok(allow());
    }
    if tool == Some("Bash") {
        return read_only_bash(input, config, RESEARCH_DENY, &|tokens, cwd| {
            if t_eq(tokens, 0, "gh") && t_eq(tokens, 1, "issue") { Ok(Some(research_gh(tokens, config, deps, cwd)?)) } else { Ok(None) }
        });
    }
    if tool.map(|t| WRITE_TOOLS.contains(&t)).unwrap_or(false) {
        return drafts_only_write(input, config, deps, "조사");
    }
    if matches!(tool, Some("WebFetch") | Some("WebSearch")) {
        return Ok(allow());
    }
    if matches!(tool, Some("Agent") | Some("Task")) && eq_str(ti.and_then(|t| get(t, "subagent_type")), "web-fetch") {
        return Ok(allow());
    }
    if matches!(tool, Some("Agent") | Some("Task")) {
        return Ok(deny("조사 모드는 웹 읽기(web-fetch) 말고는 하위 에이전트를 부르지 않는다"));
    }
    Ok(deny(format!("조사 모드는 {} 도구를 쓸 수 없다", js_str(tool_v))))
}

pub fn decide_advisor_escalation(input: &Value, config: &Value, deps: &dyn Deps) -> Res {
    if let Some(bad) = gate_config(config, "어드바이저 에스컬레이션", true) {
        return Ok(bad);
    }
    let tool_v = get(input, "tool_name");
    let tool = tool_v.and_then(|v| v.as_str());
    if matches!(tool, Some("Read") | Some("Grep") | Some("Glob")) {
        return Ok(secret_read_check(input, config, deps)?.unwrap_or_else(allow));
    }
    Ok(deny(format!("어드바이저 에스컬레이션 세션은 {} 도구를 쓸 수 없다(읽기 도구 Read·Grep·Glob만)", js_str(tool_v))))
}

pub fn operator_reflect_script_ok(tokens: &[String], config: &Value, cwd: Option<&Value>) -> bool {
    if tokens.len() != 4 || tokens[0] != "node" || tokens[2] != "--handoff" {
        return false;
    }
    match get(config, "handoff") {
        Some(Value::String(h)) if HANDOFF_RE.is_match(h) && tokens[3] == *h => {}
        _ => return false,
    }
    resolve_from(&js_or_run_dir(cwd, config), &tokens[1]) == format!("{}/operator/merge-adapter-land.mjs", norm_path(&cs(config, "harnessDir")))
}

pub fn decide_operator_reflect(input: &Value, config: &Value, deps: &dyn Deps) -> Res {
    if let Some(bad) = gate_config(config, "반영", false) {
        return Ok(bad);
    }
    let tool_v = get(input, "tool_name");
    let tool = tool_v.and_then(|v| v.as_str());
    if matches!(tool, Some("Read") | Some("Grep") | Some("Glob")) {
        return Ok(allow());
    }
    if tool == Some("Bash") {
        return read_only_bash(input, config, REFLECT_DENY, &|tokens, _cwd| {
            if t_eq(tokens, 0, "node") {
                Ok(Some(if operator_reflect_script_ok(tokens, config, get(input, "cwd")) { allow() } else { deny(REFLECT_DENY) }))
            } else {
                Ok(None)
            }
        });
    }
    if tool.map(|t| WRITE_TOOLS.contains(&t)).unwrap_or(false) {
        return drafts_only_write(input, config, deps, "반영");
    }
    if matches!(tool, Some("Agent") | Some("Task")) {
        return Ok(deny("반영 모드는 하위 에이전트를 부르지 않는다"));
    }
    Ok(deny(format!("반영 모드는 {} 도구를 쓸 수 없다", js_str(tool_v))))
}
