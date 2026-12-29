//! setup.mjs와 github-workflows.mjs: 실행 폴더를 만든다. 인자·문구·종료 코드는 원본과 같다.
//! 종료 코드: 0 완료, 1 사용법·준비 오류, 2 지정 저장소가 비공개가 아니거나 확인 못 함.
use crate::guard;
use crate::jsx::{get, is_js_ws, js_str, js_trim};
use crate::port::exec::{env_get, exec_file, Env, ExecError, Opts};
use crate::port::host::Host;
use crate::port::launch::{claude_md_excludes, guard_command_prefix, home_dir, tmp_dir};
use crate::port::{ask, protocol, sys};
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

static REPO_FORMAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("regex"));
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{[A-Z_]+\}\}").expect("regex"));
static NOT_FOUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)Could not resolve to a Repository").expect("regex"));
static SCRIPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(mjs|js)$").expect("regex"));
static PROJECT_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._-]+$").expect("regex"));
static CI_WORKFLOW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._-]+\.ya?ml$").expect("regex"));
static SKILL_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(---\r?\n[\s\S]*?)(\r?\n---\r?\n)").expect("regex"));
static GIT_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.git$").expect("regex"));
static MAIN_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)\trefs/heads/main$").expect("regex"));
const WORKFLOW_BRANCH: &str = "harness/add-workflows";
const USAGE: &str = "usage: node setup.mjs --run <dir> [--repo <owner/name> [--create-repo]] [--project <git 폴더>] [--no-clone | --refresh [--check] [--backup]] [--advisor-stub] [--target-repo <owner/name> [--target-remote <주소>] [--add-workflows | --no-workflows] [--test-command <명령>] [--ci-workflow <파일.yml>]]";
/// 전에 설치했지만 지금은 하네스에 없는 파일. 갱신할 때 치운다: 남으면 옛 스킬이 새 스킬과 함께 불린다.
/// 스킬을 지우거나 이름을 바꾸면 여기에 더한다. 사용자가 만든 스킬은 건드리지 않게 적힌 것만 치운다.
const RETIRED: [&str; 1] = [".claude/skills/coordinator-direct/SKILL.md"];
const RESERVED: [&str; 8] = ["issues", "worktrees", "logs", "handoffs", "reviewer-inbox", ".claude", "records", ""];
/// 진입 파일이 넘긴 node 실행 파일(자식에게는 물려주지 않는다).
pub const NODE_EXEC_VAR: &str = "HARNESS_NATIVE_NODE_EXEC";

/// (종료 코드, 표준 오류에 낼 줄들)
struct Stop(i32, Vec<String>);
fn stop(message: impl Into<String>) -> Stop {
    Stop(2, vec![message.into()])
}
fn fail(message: impl Into<String>) -> Stop {
    Stop(1, vec![message.into()])
}
fn usage(why: &str) -> Stop {
    Stop(1, vec![USAGE.into(), format!("{why} 아무것도 쓰지 않고 멈춘다.")])
}
fn io(e: std::io::Error) -> Stop {
    fail(format!("Error: {e}"))
}

/// execFileSync가 던지는 오류의 message
pub fn node_message(bin: &str, args: &[String], e: &ExecError) -> String {
    match e.code {
        Some(code) => format!("spawnSync {bin} {code}"),
        None => {
            let mut out = format!("Command failed: {bin} {}", args.join(" "));
            if !e.stderr.is_empty() {
                out.push('\n');
                out.push_str(&e.stderr);
            }
            out
        }
    }
}
fn head(message: &str) -> &str {
    message.split('\n').next().unwrap_or("")
}

struct Failed {
    stderr: String,
    message: String,
}

/// String.prototype.replaceAll(고정 글, 바꿀 글): 바꿀 글의 $ 표시도 원본처럼 푼다.
fn replace_all(text: &str, pattern: &str, with: &str) -> String {
    if !with.contains('$') {
        return text.replace(pattern, with);
    }
    let mut out = String::new();
    let mut last = 0;
    for (at, matched) in text.match_indices(pattern) {
        out.push_str(&text[last..at]);
        let mut chars = with.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '$' {
                out.push(c);
                continue;
            }
            match chars.peek() {
                Some('$') => out.push('$'),
                Some('&') => out.push_str(matched),
                Some('`') => out.push_str(&text[..at]),
                Some('\'') => out.push_str(&text[at + matched.len()..]),
                _ => {
                    out.push('$');
                    continue;
                }
            }
            chars.next();
        }
        last = at + matched.len();
    }
    out.push_str(&text[last..]);
    out
}

fn fwd(p: &str) -> String {
    guard::resolve(p).replace('\\', "/")
}
fn read_text(path: &str) -> Result<String, Stop> {
    std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| fail(format!("Error: {e}: {path}")))
}
fn write(path: &str, text: &str) -> Result<(), Stop> {
    std::fs::write(path, text).map_err(io)
}
fn mkdirs(path: &str) -> Result<(), Stop> {
    std::fs::create_dir_all(path).map_err(io)
}
fn exists(path: &str) -> bool {
    Path::new(path).exists()
}
/// 자바스크립트의 정렬(UTF-16 단위)
fn sort_js(list: &mut [String]) {
    list.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
}
fn names_in(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    sort_js(&mut names);
    names
}
/// readdirSync(dir, { recursive: true }) 중 파일, 슬래시 경로
fn files_under(dir: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut queue = vec![String::new()];
    while let Some(rel) = queue.pop() {
        for entry in std::fs::read_dir(format!("{dir}/{rel}")).into_iter().flatten().flatten() {
            let name = format!("{rel}{}", entry.file_name().to_string_lossy());
            match std::fs::metadata(format!("{dir}/{name}")) {
                Ok(m) if m.is_dir() => queue.push(format!("{name}/")),
                Ok(m) if m.is_file() => out.push(name),
                _ => {}
            }
        }
    }
    sort_js(&mut out);
    out
}
fn copy_tree(from: &str, to: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let (source, target) = (format!("{from}/{name}"), format!("{to}/{name}"));
        if entry.file_type()?.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            std::fs::copy(source, target)?;
        }
    }
    Ok(())
}
/// 순서를 지키는 파일 목록(Map)
#[derive(Default)]
struct Files(Vec<(String, String)>);
impl Files {
    fn set(&mut self, name: &str, text: String) {
        match self.0.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = text,
            None => self.0.push((name.to_string(), text)),
        }
    }
    fn names(&self) -> Vec<&str> {
        self.0.iter().map(|(n, _)| n.as_str()).collect()
    }
}

struct Setup<'a> {
    env: Env,
    node: String,
    argv: &'a [String],
    host: &'a mut dyn Host,
}
impl Setup<'_> {
    fn has(&self, name: &str) -> bool {
        self.argv.iter().any(|a| a == name)
    }
    fn arg(&self, name: &str) -> Option<String> {
        self.argv.iter().position(|a| a == name).and_then(|i| self.argv.get(i + 1)).cloned()
    }
    fn say(&mut self, line: &str) {
        self.host.write(line);
    }
    fn gh(&self, args: &[&str]) -> Result<String, Failed> {
        let custom = env_get(&self.env, "HARNESS_GH_BIN").filter(|v| !v.is_empty()).cloned();
        let mut full: Vec<String> = Vec::new();
        let bin = match custom {
            Some(c) if SCRIPT.is_match(&c) => {
                full.push(c);
                self.node.clone()
            }
            Some(c) => c,
            None => "gh".into(),
        };
        full.extend(args.iter().map(|a| a.to_string()));
        exec_file(&bin, &full, Opts { timeout: Some(Duration::from_secs(60)), ..Default::default() }).map_err(|e| Failed { message: node_message(&bin, &full, &e), stderr: e.stderr })
    }
    fn git(&self, cwd: &str, args: &[&str]) -> Result<String, Stop> {
        let full: Vec<String> = ["-C", cwd].iter().chain(args).map(|a| a.to_string()).collect();
        exec_file("git", &full, Opts::default()).map_err(|e| fail(format!("Error: {}", node_message("git", &full, &e))))
    }

    fn run(&mut self) -> Result<i32, Stop> {
        let run_arg = self.arg("--run");
        let mut repo: Option<Value> = self.arg("--repo").map(Value::String);
        let no_clone = self.has("--no-clone");
        let refresh = self.has("--refresh");
        let advisor_stub = self.has("--advisor-stub");
        let check = self.has("--check");
        let backup = self.has("--backup");
        let create_repo = self.has("--create-repo");
        let project_arg = self.arg("--project").filter(|v| !v.is_empty());
        let target_repo_arg = self.arg("--target-repo");
        let target_remote_arg = self.arg("--target-remote");
        let add_workflows = self.has("--add-workflows");
        let no_workflows = self.has("--no-workflows");
        let test_command = self.arg("--test-command").unwrap_or_else(|| "npm test".into());
        let ci_workflow = self.arg("--ci-workflow");
        let value_flags = ["--project", "--target-repo", "--target-remote", "--test-command", "--ci-workflow"];
        let bad_value = value_flags.iter().any(|f| self.has(f) && self.arg(f).is_none_or(|v| v.starts_with("--")));
        let Some(run_arg) = run_arg.filter(|r| !r.is_empty() && !bad_value) else { return Err(Stop(1, vec![USAGE.into()])) };
        if (check || backup) && !refresh {
            return Err(Stop(1, vec![USAGE.into(), "--check와 --backup은 --refresh와 함께만 쓴다. 아무것도 쓰지 않고 멈춘다.".into()]));
        }
        if create_repo && (refresh || no_clone) {
            return Err(Stop(1, vec![USAGE.into(), format!("--create-repo는 {}와 함께 쓸 수 없다(지정 저장소에 접속하지 않으므로 만들 일이 없다). 아무것도 쓰지 않고 멈춘다.", if refresh { "--refresh" } else { "--no-clone" })]));
        }
        let valid_repo = |v: Option<&Value>| v.and_then(Value::as_str).is_some_and(|v| REPO_FORMAT.is_match(v) && !GIT_SUFFIX.is_match(v));
        let check_repo = |repo: Option<&Value>| {
            if valid_repo(repo) {
                return Ok(());
            }
            let shown = repo.map(Value::to_string).unwrap_or_else(|| "(없음)".into());
            Err(Stop(1, vec![USAGE.into(), format!("--repo 값 {shown}은 owner/name 형식이 아니다(영문자·숫자·-_. 만, 빗금 하나, 양쪽 비어 있지 않음, .git 끝 없음). 아무것도 쓰지 않고 멈춘다.")]))
        };
        let auto_repo = !self.has("--repo") && !no_clone && !refresh;
        if !self.has("--repo") && refresh && exists(&format!("{}/harness.json", fwd(&run_arg))) {
            // 읽지 못하면 아래 형식 검사가 멈춘다
            if let Some(old) = std::fs::read(format!("{}/harness.json", fwd(&run_arg))).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                repo = get(&old, "designatedRepo").cloned();
            }
        }
        if !auto_repo {
            check_repo(repo.as_ref())?;
        }
        if add_workflows && no_workflows {
            return Err(usage("--add-workflows와 --no-workflows는 함께 쓸 수 없다."));
        }
        if let Some(t) = &target_repo_arg {
            let t = Value::String(t.clone());
            if !valid_repo(Some(&t)) {
                return Err(usage(&format!("--target-repo 값 {t}은 owner/name 형식이 아니다.")));
            }
        }
        if target_remote_arg.as_ref().is_some_and(|r| target_repo_arg.is_none() || r.contains(|c: char| is_js_ws(c) || c == '\0') || r.starts_with('-')) {
            return Err(usage("--target-remote는 --target-repo와 함께, 공백 없는 주소로 준다."));
        }
        if test_command.contains(['\'', '\r', '\n']) || test_command.encode_utf16().count() > 200 || js_trim(&test_command).is_empty() {
            return Err(usage("--test-command에는 작은따옴표·줄바꿈을 쓸 수 없다(200자까지)."));
        }
        if ci_workflow.as_ref().is_some_and(|c| !CI_WORKFLOW.is_match(c)) {
            return Err(usage("--ci-workflow는 .github/workflows/ 안의 파일 이름(예: ci.yml)이다."));
        }
        let harness = fwd(&self.host.harness_dir());
        let run = fwd(&run_arg);
        if !refresh && exists(&run) {
            let mut entries = std::fs::read_dir(&run).map_err(io)?;
            if entries.next().is_some() {
                return Err(fail(format!("실행 폴더가 비어 있지 않다: {run}")));
            }
        }

        // 대상 프로젝트
        let (mut project_name, mut source) = ("memo".to_string(), None::<String>);
        let mut old_target = Map::new();
        if refresh && exists(&format!("{run}/harness.json")) {
            let old: Value = serde_json::from_str(&read_text(&format!("{run}/harness.json"))?).map_err(|e| fail(format!("SyntaxError: {e}")))?;
            if valid_repo(get(&old, "targetRepo")) && get(&old, "targetRemote").is_some_and(Value::is_string) {
                old_target.insert("targetRepo".into(), old["targetRepo"].clone());
                old_target.insert("targetRemote".into(), old["targetRemote"].clone());
            }
            if old_target.contains_key("targetRepo") && target_repo_arg.as_deref().is_some_and(|t| old_target["targetRepo"].as_str() != Some(t)) {
                return Err(fail("--target-repo가 실행 폴더 harness.json의 기존 대상 저장소와 다르다. --refresh는 대상 저장소를 바꾸지 않는다. 아무것도 쓰지 않고 멈춘다."));
            }
            if valid_repo(get(&old, "designatedRepo")) && get(&old, "designatedRepo") != repo.as_ref() {
                return Err(fail("--repo가 실행 폴더 harness.json의 기존 지정 저장소 값과 다르다. --refresh는 지정 저장소를 바꾸지 않는다. 아무것도 쓰지 않고 멈춘다."));
            }
            if let Some(name) = get(&old, "projectName").and_then(Value::as_str) {
                project_name = name.to_string();
            }
        }
        if project_arg.is_some() && refresh {
            return Err(fail("--project는 처음 설치할 때만 쓴다. --refresh는 기존 대상 프로젝트를 그대로 둔다."));
        }
        if let Some(p) = &project_arg {
            let from = fwd(p);
            let name = ask::win_basename(&from).to_string();
            if !exists(&from) {
                return Err(fail(format!("대상 프로젝트 폴더가 없다: {from}")));
            }
            if self.git(&from, &["rev-parse", "--verify", "-q", "refs/heads/main"]).is_err() {
                return Err(fail(format!("대상 프로젝트가 git 저장소가 아니거나 main 브랜치가 없다: {from}")));
            }
            if !PROJECT_NAME.is_match(&name) || name.chars().all(|c| c == '.') || RESERVED.contains(&name.as_str()) {
                return Err(fail(format!("대상 프로젝트 폴더 이름 {}은 쓸 수 없다(영문·숫자·.-_만, 예약어 {} 제외)", Value::String(name), RESERVED[..7].join(", "))));
            }
            project_name = name;
            source = Some(from);
        }

        // 1. 아무것도 쓰기 전에 지정 저장소가 비공개인지 확인한다
        let closed = |m: &str| stop(format!("지정 저장소의 공개 여부를 확인하지 못해 아무것도 쓰지 않고 멈춘다: {}", head(m)));
        if auto_repo {
            let login = match self.gh(&["api", "user", "--jq", ".login"]) {
                Ok(out) => js_trim(&out).to_string(),
                Err(e) => return Err(stop(format!("로그인 계정을 읽지 못해 지정 저장소 이름을 정할 수 없다. --repo <owner/name>을 주거나 gh auth login을 하라. 아무것도 쓰지 않고 멈춘다: {}", head(&e.message)))),
            };
            let base: String = crate::jsx::utf16_prefix(&format!("harness-issues-{}", GIT_SUFFIX.replace(&project_name, "")), 96);
            let key = source.as_ref().map(|s| guard::resolve(s)).unwrap_or_else(|| format!("example:{project_name}"));
            let digest = Sha256::digest(key.to_lowercase().as_bytes());
            let marker = format!("terrarium-harness:{}", digest.iter().take(8).map(|b| format!("{b:02x}")).collect::<String>());
            let mut i = 1;
            loop {
                let name = format!("{login}/{}", if i == 1 { base.clone() } else { format!("{base}-{i}") });
                repo = Some(Value::String(name.clone()));
                check_repo(repo.as_ref())?;
                let viewed = self.gh(&["repo", "view", &name, "--json", "visibility,description"]).and_then(|out| {
                    serde_json::from_str::<Value>(&out).map_err(|e| Failed { stderr: String::new(), message: format!("SyntaxError: {e}") })
                });
                let found = match viewed {
                    Ok(v) => v,
                    Err(e) => {
                        if !NOT_FOUND.is_match(&format!("{}\n{}", e.stderr, e.message)) {
                            return Err(closed(&e.message));
                        }
                        if let Err(e2) = self.gh(&["repo", "create", &name, "--private", "--description", &marker]) {
                            return Err(stop(format!("지정 저장소 {name}를 만들지 못해 아무것도 쓰지 않고 멈춘다: {}", head(&e2.message))));
                        }
                        self.say(&format!("지정 저장소를 비공개로 만들었다: {name}"));
                        break;
                    }
                };
                if get(&found, "visibility").and_then(Value::as_str) != Some("PRIVATE") {
                    let shown = get(&found, "visibility").map(Value::to_string).unwrap_or_else(|| "undefined".into());
                    return Err(stop(format!("지정 저장소 {name}가 PRIVATE가 아니다({shown}). 아무것도 쓰지 않고 멈춘다. --repo로 비공개 저장소를 지정하라.")));
                }
                if get(&found, "description").and_then(Value::as_str) == Some(&marker) {
                    self.say(&format!("있는 저장소를 씁니다: {name}"));
                    break;
                }
                if i >= 20 {
                    return Err(stop(format!("{login}/{base}부터 20개 이름이 모두 쓰이고 있다. --repo <owner/name>을 주라. 아무것도 쓰지 않고 멈춘다.")));
                }
                i += 1;
            }
        }
        let repo_name = js_str(repo.as_ref());
        if !no_clone && !refresh {
            let view = |me: &Setup| me.gh(&["repo", "view", &repo_name, "--json", "visibility", "-q", ".visibility"]).map(|o| js_trim(&o).to_string());
            let visibility = match view(self) {
                Ok(v) => v,
                Err(e) => {
                    if !NOT_FOUND.is_match(&format!("{}\n{}", e.stderr, e.message)) {
                        return Err(closed(&e.message));
                    }
                    if !create_repo {
                        return Err(stop(format!("지정 저장소 {repo_name}가 없다. 아무것도 쓰지 않고 멈춘다. gh repo create {repo_name} --private로 만들거나, setup에 --create-repo를 붙이면 비공개로 만들어 준다.")));
                    }
                    if let Err(e2) = self.gh(&["repo", "create", &repo_name, "--private"]) {
                        return Err(stop(format!("지정 저장소 {repo_name}를 만들지 못해 아무것도 쓰지 않고 멈춘다: {}", head(&e2.message))));
                    }
                    self.say(&format!("지정 저장소를 비공개로 만들었다: {repo_name}"));
                    view(self).map_err(|e3| stop(format!("만든 지정 저장소의 공개 여부를 확인하지 못해 더 쓰지 않고 멈춘다: {}", head(&e3.message))))?
                }
            };
            if visibility != "PRIVATE" {
                return Err(stop(format!("지정 저장소 {repo_name}가 PRIVATE가 아니다({}). 아무것도 쓰지 않고 멈춘다. 비공개 저장소를 지정하라.", Value::String(visibility))));
            }
        }

        let target_project = format!("{run}/{project_name}");
        let issues = format!("{run}/issues");
        let worktrees = format!("{run}/worktrees");
        let mut config = Map::new();
        for (k, v) in [("designatedRepo", repo.clone().unwrap_or(Value::Null)), ("issuesClone", json!(issues)), ("targetProject", json!(target_project)), ("projectName", json!(project_name)), ("worktrees", json!(worktrees)), ("operatorConfig", json!(format!("{harness}/operator/operator.config.json"))), ("harnessDir", json!(harness)), ("runDir", json!(run))] {
            config.insert(k.into(), v);
        }
        config.extend(old_target.clone());
        if let Some(t) = target_repo_arg.as_ref().filter(|_| !old_target.contains_key("targetRepo")) {
            config.insert("targetRepo".into(), json!(t));
            config.insert("targetRemote".into(), json!(target_remote_arg.clone().unwrap_or_else(|| format!("https://github.com/{t}.git"))));
        }
        let fill = |text: String| {
            [("{{REPO}}", &repo_name), ("{{ISSUES}}", &issues), ("{{MEMO}}", &target_project), ("{{PROJECT}}", &project_name), ("{{WORKTREES}}", &worktrees), ("{{HARNESS}}", &harness), ("{{RUN}}", &run)]
                .iter()
                .fold(text, |t, (k, v)| replace_all(&t, k, v))
        };

        // 2. 쓸 규칙·에이전트·설정을 먼저 만든다
        let mut files = Files::default();
        files.set("CLAUDE.md", fill(read_text(&format!("{harness}/coordinator/AGENT.md"))?));
        let skill_names = |role: &str| {
            let dir = format!("{harness}/{role}/skills");
            names_in(&dir).into_iter().filter(|n| exists(&format!("{dir}/{n}/SKILL.md"))).collect::<Vec<_>>()
        };
        let advisor_skills = if advisor_stub { Vec::new() } else { skill_names("advisor") };
        let advisor = fill(read_text(&if advisor_stub { format!("{harness}/stubs/advisor-stub.md") } else { format!("{harness}/advisor/AGENT.md") })?);
        let advisor = if advisor_skills.is_empty() {
            advisor
        } else {
            let list = advisor_skills.iter().map(|n| format!("  - {n}")).collect::<Vec<_>>().join("\n");
            SKILL_HEAD.replace(&advisor, |m: &regex::Captures| format!("{}\nskills:\n{list}{}", &m[1], &m[2])).into_owned()
        };
        files.set(".claude/agents/advisor.md", advisor);
        for role in ["coordinator", "advisor"] {
            if role == "advisor" && advisor_stub {
                continue;
            }
            for name in skill_names(role) {
                let dir = format!("{harness}/{role}/skills/{name}");
                for rel in files_under(&dir).into_iter().filter(|p| p.ends_with(".md")) {
                    files.set(&format!(".claude/skills/{name}/{rel}"), fill(read_text(&format!("{dir}/{rel}"))?));
                }
            }
        }
        // 외부 스킬: 치환·검사 없이 그대로
        let third = format!("{harness}/third-party/skills");
        let mut third_files = Files::default();
        for name in names_in(&third).into_iter().filter(|n| exists(&format!("{third}/{n}/SKILL.md"))) {
            let dir = format!("{third}/{name}");
            for rel in files_under(&dir) {
                third_files.set(&format!(".claude/skills/{name}/{rel}"), read_text(&format!("{dir}/{rel}"))?);
            }
        }
        let settings = json!({
            "permissions": { "allow": ["Bash", "Write", "Edit", "Read", "Glob", "Grep", "Agent", "TodoWrite", "Skill", "CronCreate", "CronList", "CronDelete"] },
            "hooks": {
                "PreToolUse": [{
                    "matcher": "*",
                    "hooks": [{ "type": "command", "command": format!("{} --config \"{run}/harness.json\"", guard_command_prefix(&harness, &self.env)), "onFailure": "block" }],
                }],
                "SessionStart": [{
                    "matcher": "compact",
                    "hooks": [{ "type": "command", "command": format!("node \"{harness}/compact-notice.mjs\" --config \"{run}/harness.json\"") }],
                }],
            },
            "claudeMdExcludes": claude_md_excludes(&run, &home_dir(&self.env)),
            "env": { "CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2" },
        });
        files.set(".claude/settings.json", serde_json::to_string_pretty(&settings).map_err(|e| fail(e.to_string()))?);
        files.set("harness.json", serde_json::to_string_pretty(&config).map_err(|e| fail(e.to_string()))?);
        for (name, text) in &files.0 {
            if let Some(found) = PLACEHOLDER.find(text) {
                return Err(stop(format!("{name}에 채우지 못한 자리표시자가 남아 있어 아무것도 쓰지 않고 멈춘다: {}", found.as_str())));
            }
        }
        for (name, text) in third_files.0 {
            files.set(&name, text);
        }

        let same = |name: &str, text: &str| std::fs::read(format!("{run}/{name}")).is_ok_and(|b| String::from_utf8_lossy(&b).replace("\r\n", "\n") == text.replace("\r\n", "\n"));
        let retired: Vec<&str> = if refresh { RETIRED.into_iter().filter(|n| exists(&format!("{run}/{n}"))).collect() } else { Vec::new() };
        let mut changed: Vec<String> = if refresh { files.0.iter().filter(|(n, t)| !same(n, t)).map(|(n, _)| n.clone()).collect() } else { Vec::new() };
        changed.extend(retired.iter().map(|n| n.to_string()));
        if check {
            self.say(&json!({ "changed": changed }).to_string());
            return Ok(0);
        }
        if backup {
            let old: Vec<&String> = changed.iter().filter(|n| exists(&format!("{run}/{n}"))).collect();
            if !old.is_empty() {
                let dir = format!("{run}/.harness-backup/{}", sys::iso_from_ms(sys::now_ms()).replace([':', '.'], "-"));
                for name in old {
                    mkdirs(&guard::split_parent(&format!("{dir}/{name}")).map(|p| p.0).unwrap_or_default())?;
                    std::fs::copy(format!("{run}/{name}"), format!("{dir}/{name}")).map_err(io)?;
                }
                self.say(&format!("백업: {dir}"));
            }
        }

        for dir in [format!("{run}/.claude/agents"), worktrees.clone(), format!("{run}/logs"), format!("{run}/handoffs"), format!("{run}/reviewer-inbox")] {
            mkdirs(&dir)?;
        }
        for (name, text) in &files.0 {
            let path = format!("{run}/{name}");
            mkdirs(&guard::split_parent(&path).map(|p| p.0).unwrap_or_default())?;
            write(&path, text)?;
        }
        for name in &retired {
            let path = format!("{run}/{name}");
            std::fs::remove_file(&path).map_err(io)?;
            if let Some((dir, _)) = guard::split_parent(&path) {
                let _ = std::fs::remove_dir(dir); // 비었을 때만 지워진다
            }
        }

        let next = format!("cd \"{run}\" && claude --setting-sources project,local --allowedTools \"Bash Write Edit Read Glob Grep Agent TodoWrite Skill CronCreate CronList CronDelete\"");
        let workflows = Workflows {
            target: config.get("targetRepo").and_then(Value::as_str).map(|t| (t.to_string(), js_str(config.get("targetRemote")))),
            designated: repo_name.clone(),
            harness: harness.clone(),
            add: add_workflows,
            never: no_workflows,
            test_command,
            ci: ci_workflow,
        };
        if refresh {
            self.say(&format!("역할 파일 갱신 완료: {run}"));
            self.say(&format!("다시 쓴 파일: {}", files.names().join(", ")));
            if !retired.is_empty() {
                self.say(&format!("치운 옛 파일: {}", retired.join(", ")));
            }
            self.offer(&workflows);
            self.say(&format!("다음 실행 명령: {next}"));
            return Ok(0);
        }

        // 대상 프로젝트 저장소
        if let Some(from) = &source {
            let clone: Vec<String> = ["clone", "-q", from, &target_project].iter().map(|a| a.to_string()).collect();
            exec_file("git", &clone, Opts::default()).map_err(|e| fail(format!("Error: {}", node_message("git", &clone, &e))))?;
            self.git(&target_project, &["checkout", "-q", "main"])?;
            self.git(&target_project, &["remote", "remove", "origin"])?;
            self.git(&target_project, &["config", "user.name", "terrarium-harness"])?;
            self.git(&target_project, &["config", "user.email", "harness@localhost"])?;
        } else {
            copy_tree(&format!("{harness}/fixtures/memo"), &target_project).map_err(io)?;
            write(&format!("{target_project}/.gitignore"), "memos.json\nnode_modules/\n")?;
            self.git(&target_project, &["init", "-q", "-b", "main"])?;
            self.git(&target_project, &["config", "user.name", "terrarium-harness"])?;
            self.git(&target_project, &["config", "user.email", "harness@localhost"])?;
            self.git(&target_project, &["add", "-A"])?;
            self.git(&target_project, &["commit", "-q", "-m", "memo: 초기 버전 (정렬 없음)"])?;
        }

        // 지정 저장소 클론
        if no_clone {
            mkdirs(&issues)?;
            self.git(&issues, &["init", "-q", "-b", "main"])?;
        } else {
            let gh_stop = |e: Failed| fail(format!("Error: {}", e.message));
            self.gh(&["repo", "clone", &repo_name, &issues]).map_err(gh_stop)?;
            for name in protocol::ensured_labels() {
                self.gh(&["label", "create", name, "--repo", &repo_name, "--force", "--description", &format!("하네스 상태: {name}")]).map_err(gh_stop)?;
            }
        }
        mkdirs(&format!("{issues}/.drafts"))?;
        mkdirs(&format!("{issues}/records"))?;
        write(&format!("{issues}/.gitignore"), ".drafts/\n")?;
        let advisor_row = if source.is_some() {
            format!("| advisor | {project_name} | 대상 프로젝트(`{project_name}/`) 전체 | operator |")
        } else {
            "| advisor | memo | 메모 프로그램(`memo/`)의 기능, 명령줄, 저장 방식, 테스트 | operator |".to_string()
        };
        write(&format!("{issues}/advisors.md"), &["# 어드바이저 목록", "", "| 이름 (하위 에이전트) | 아는 영역 | 담당 범위 | 연결된 오퍼레이터 |", "|---|---|---|---|", &advisor_row, ""].join("\n"))?;
        let record = format!("{issues}/records/{project_name}.md");
        if !exists(&record) {
            write(&record, &format!("# 기록 문서: {project_name}\n\n"))?;
        }
        self.git(&issues, &["add", "-A"])?;
        if !js_trim(&self.git(&issues, &["status", "--porcelain"])?).is_empty() {
            self.git(&issues, &["-c", "user.name=terrarium-harness", "-c", "user.email=harness@localhost", "commit", "-q", "-m", "harness: 초기 문서 (어드바이저 목록, 기록 문서)"])?;
            if !no_clone {
                self.git(&issues, &["push", "-q", "origin", "HEAD"])?;
            }
        }

        self.offer(&workflows);
        self.say(&format!("실행 폴더 준비 완료: {run}"));
        self.say("만든 것:");
        let cloned = source.as_ref().map(|s| format!(", {s}의 복제본")).unwrap_or_default();
        let mut made: Vec<String> = files.names().iter().map(|n| n.to_string()).collect();
        made.extend(["worktrees/", "logs/", "handoffs/", "reviewer-inbox/"].map(String::from));
        made.push(format!("{project_name}/ (대상 프로젝트, git 저장소{cloned})"));
        made.push(format!("issues/ (지정 저장소 {}), advisors.md, records/{project_name}.md", if no_clone { "대신 빈 저장소" } else { "클론" }));
        for f in made {
            self.say(&format!("  {f}"));
        }
        self.say(&format!("다음 실행 명령: {next}"));
        Ok(0)
    }

    /// 워크플로 틀 넣기(결정 8-32). 이 단계의 실패는 설치를 되돌리지 않는다.
    fn offer(&mut self, w: &Workflows) {
        const LOCAL: &str = "로컬 흐름(run-reflect)으로 돌고 끝 보고에 \"CI 없음\"을 적는다.";
        let Some((repo, remote)) = &w.target else {
            if w.add {
                self.say(&format!("워크플로: 대상 저장소(--target-repo)가 없어 넣지 않았다. {LOCAL}"));
            }
            return;
        };
        let mut yes = w.add;
        if !w.add && !w.never && std::io::stdin().is_terminal() {
            print!("대상 저장소 {repo}에 하네스 워크플로 틀(이슈 PR, 하달 PR, 머지 트레인, 기본 CI)을 PR 하나로 넣을까요? main에는 쓰지 않고 머지는 직접 합니다. [y/N] ");
            let _ = std::io::stdout().flush();
            let mut line = String::new();
            let _ = std::io::stdin().lock().read_line(&mut line);
            yes = matches!(js_trim(&line).to_lowercase().as_str(), "y" | "yes" | "예" | "네");
        }
        if !yes {
            self.say(&format!("워크플로: 넣지 않았다. 대상 저장소에는 아무것도 쓰지 않았다. {LOCAL} 나중에 넣으려면 setup.mjs --refresh --add-workflows"));
            return;
        }
        let (ok, written, message) = self.add_workflows_pr(w, repo, remote);
        let tail = if ok && written == Some(false) { "" } else { LOCAL };
        let line = format!("워크플로: {message}. {}{tail}", if written == Some(true) { "PR을 머지하기 전까지는 " } else { "" });
        self.say(js_trim(&line));
    }

    /// (ok, written, message). written None은 쓰였는지 모름.
    fn add_workflows_pr(&self, w: &Workflows, repo: &str, remote: &str) -> (bool, Option<bool>, String) {
        let mut tmp: Option<String> = None;
        let result = (|| -> Result<(bool, Option<bool>, String), String> {
            let mut env = self.env.clone();
            env.insert("GIT_TERMINAL_PROMPT".into(), "0".into());
            let sink = if cfg!(windows) { r"\\.\NUL" } else { "/dev/null" };
            let run = |args: Vec<String>, timeout: u64| exec_file("git", &args, Opts { env: Some(&env), timeout: Some(Duration::from_secs(timeout)), ..Default::default() }).map_err(|e| node_message("git", &args, &e));
            let git = |cwd: &str, args: &[&str]| {
                let full: Vec<String> = ["-C", cwd, "-c", &format!("core.hooksPath={sink}")].iter().map(|a| a.to_string()).chain(args.iter().map(|a| a.to_string())).collect();
                run(full, 300).map(|o| js_trim(&o).to_string())
            };
            let dir = format!("{}\\harness-workflows-{}", tmp_dir(&self.env), six());
            std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
            tmp = Some(dir.clone());
            let branch_ref = format!("refs/heads/{WORKFLOW_BRANCH}");
            let heads = git(&dir, &["ls-remote", remote, "refs/heads/main", &branch_ref])?;
            if !MAIN_HEAD.is_match(&heads) {
                return Ok((false, Some(false), format!("{repo}의 main을 읽지 못해 넣지 않았다")));
            }
            if heads.contains(&branch_ref) {
                return Ok((false, Some(false), format!("{repo}에 이미 {WORKFLOW_BRANCH} 브랜치가 있어 새로 만들지 않았다(그 PR을 머지하거나 브랜치를 지운 뒤 다시)")));
            }
            let work = format!("{dir}/w");
            run(["clone", "-q", "--no-tags", "--single-branch", "--branch", "main", remote, &work].iter().map(|a| a.to_string()).collect(), 600)?;
            git(&work, &["checkout", "-q", "-b", WORKFLOW_BRANCH])?;
            std::fs::create_dir_all(format!("{work}/.github/workflows")).map_err(|e| e.to_string())?;
            for (name, text) in workflow_files(&w.harness, &w.designated, &w.test_command, w.ci.as_deref())? {
                std::fs::write(format!("{work}/.github/workflows/{name}"), text).map_err(|e| e.to_string())?;
            }
            git(&work, &["add", ".github/workflows"])?;
            if git(&work, &["status", "--porcelain"])?.is_empty() {
                return Ok((true, Some(false), format!("{repo}의 main에 이미 같은 틀이 있다. 아무것도 쓰지 않았다")));
            }
            git(&work, &["-c", "user.name=terrarium-harness", "-c", "user.email=harness@localhost", "commit", "-q", "-m", "harness: 워크플로 틀(이슈 PR, 하달 PR, 머지 트레인, CI) 넣기"])?;
            git(&work, &["push", "-q", "origin", &format!("HEAD:{branch_ref}")])?;
            let ci_line = match &w.ci {
                Some(c) => format!("- CI: 이 저장소의 {c}(workflow_call, ref 입력)"),
                None => format!("- harness-ci.yml: 기본 CI({})", w.test_command),
            };
            let body = [
                "Terrarium 하네스 워크플로 틀(결정 8-32).",
                "",
                "- harness-issue-pr.yml: h<N>/issue-* push → integration/h<N>으로 이슈 PR, CI",
                "- harness-handoff-pr.yml: integration/h<N> push → main으로 하달 PR, CI",
                "- harness-train.yml: 사용자 승인 뒤 하네스가 시작. 하달 PR들을 쌓아 CI 뒤 main 빨리감기",
                &ci_line,
                "",
                "머지는 직접 하세요. 저장소 설정에서 Actions가 PR을 만들 수 있게 켜야 합니다(Settings → Actions → General → Workflow permissions).",
            ]
            .join("\n");
            let out = self.gh(&["pr", "create", "--repo", repo, "--base", "main", "--head", WORKFLOW_BRANCH, "--title", "Terrarium 하네스 워크플로 넣기", "--body", &body]).map_err(|e| e.message)?;
            let url = js_trim(&out).split('\n').next_back().unwrap_or("").to_string();
            Ok((true, Some(true), format!("{repo}에 PR 하나를 만들었다(main에는 쓰지 않았다. 머지는 직접): {url}")))
        })();
        if let Some(dir) = tmp {
            let _ = remove_tree(&dir);
        }
        result.unwrap_or_else(|e| (false, None, format!("넣지 못했다({})", crate::jsx::utf16_prefix(head(&e), 160))))
    }
}

/// mkdtemp처럼 여섯 글자: 실패 문구를 글자 수로 자르므로 경로 길이가 원본과 같아야 한다.
fn six() -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut n = (sys::now_ms() as u64).wrapping_mul(1_000_003) ^ u64::from(std::process::id());
    (0..6)
        .map(|_| {
            let c = ABC[(n % 62) as usize] as char;
            n /= 62;
            c
        })
        .collect()
}

/// git이 남긴 읽기 전용 파일까지 지운다(rmSync force).
pub fn remove_tree(dir: &str) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            remove_tree(&path.to_string_lossy())?;
        } else {
            let mut perms = entry.metadata()?.permissions();
            if perms.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                std::fs::set_permissions(&path, perms)?;
            }
            std::fs::remove_file(&path)?;
        }
    }
    std::fs::remove_dir(dir)
}

struct Workflows {
    target: Option<(String, String)>,
    designated: String,
    harness: String,
    add: bool,
    never: bool,
    test_command: String,
    ci: Option<String>,
}

fn workflow_files(harness: &str, designated: &str, test_command: &str, ci: Option<&str>) -> Result<HashMap<String, String>, String> {
    let dir = format!("{harness}/github/workflows");
    let mut out = HashMap::new();
    for name in names_in(&dir).into_iter().filter(|n| n.ends_with(".yml")) {
        if ci.is_some() && name == "harness-ci.yml" {
            continue;
        }
        let text = std::fs::read(format!("{dir}/{name}")).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| e.to_string())?;
        let mut text = replace_all(&text, "{{REPO}}", designated);
        text = replace_all(&text, "vars.HARNESS_TEST_COMMAND || 'npm test'", &format!("vars.HARNESS_TEST_COMMAND || '{test_command}'"));
        if let Some(ci) = ci {
            text = replace_all(&text, "uses: ./.github/workflows/harness-ci.yml", &format!("uses: ./.github/workflows/{ci}"));
        }
        out.insert(name, text);
    }
    Ok(out)
}

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let mut env = env.clone();
    let node = env.remove(NODE_EXEC_VAR).filter(|v| !v.is_empty()).unwrap_or_else(crate::port::exec::node_bin);
    std::env::remove_var(NODE_EXEC_VAR);
    let mut setup = Setup { env, node, argv, host };
    Ok(setup.run().unwrap_or_else(|Stop(code, lines)| {
        for line in lines {
            setup.host.write_err(&line);
        }
        code
    }))
}
