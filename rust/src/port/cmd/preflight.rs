//! preflight.mjs: 설치·실행 전에 필요한 것이 갖춰졌는지 확인한다.
//! 종료 코드: 0 모두 통과, 1 필수 항목 실패, 2 사용법 오류.
use crate::jsx::{get, js_str, js_trim, truthy};
use crate::port::agy::{agy_refusal, agy_usage, agy_version, allowed_env};
use crate::port::config::load_operator_config;
use crate::port::env_file::read_secret;
use crate::port::exec::{env_get, exec_file, Env, Opts};
use crate::port::host::Host;
use crate::port::jev::find_jev_key;
use crate::port::model_exec::{launcher, Launch};
use crate::port::models::MODELS_FILE;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

const MIN_NODE_MAJOR: f64 = 22.0;
const MIN_PROVIDERS: usize = 1;
const MIN_CLAUDE_VERSION: &str = "2.1.295";
const KEY_NAME: &str = "TYPESAFE_API_KEY";

static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([0-9]+)\.([0-9]+)\.([0-9]+)").expect("regex"));
static REPO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("regex"));
static SHIM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(cmd|bat)$").expect("regex"));

/// 제공사가 분명히 거절한 답(없는 모델, 권한 없음, 틀린 키). 시간 초과·네트워크·429·5xx는 여기에 들지 않는다.
static DENIED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?:\(|(?-u:\b)code"?[ ]*[:=][ ]*)40[134](?:[^0-9]|$)|model_not_found|(?-u:\b)(?:NOT_FOUND|PERMISSION_DENIED|UNAUTHENTICATED|API_KEY_INVALID|invalid_api_key)(?-u:\b)"#).expect("regex"));
/// 로그인이 있어도 그 모델을 쓸 권한은 없을 수 있다. 짧은 요청을 한 번 보내 본다. 도구·확장·작업 폴더의 지시문은 모두 끈다.
pub(crate) fn ask_args(id: &str) -> [&str; 13] {
    ["-p", "--model", id, "--no-session", "--no-tools", "--no-extensions", "--no-skills", "--no-mcp", "--no-context-files", "--no-prompt-templates", "--no-themes", "--no-approve", "Reply with OK."]
}

pub(crate) fn is_denied(text: &str) -> bool {
    DENIED.is_match(text)
}

fn version_at_least(text: &str, min: &str) -> bool {
    let Some(got) = VERSION.captures(text) else { return false };
    min.split('.').enumerate().map(|(i, n)| got[i + 1].parse::<f64>().unwrap_or(0.0) - n.parse::<f64>().unwrap_or(0.0)).find(|d| *d != 0.0).is_none_or(|d| d > 0.0)
}
fn first_line(s: &str) -> String {
    let t = js_trim(s);
    t.split('\n').next().map(|l| l.strip_suffix('\r').unwrap_or(l)).unwrap_or("").to_string()
}
fn shown(model: &str) -> &str {
    if model == "gemini" { "Antigravity" } else { model }
}

#[derive(Default, Clone)]
pub struct Run {
    pub status: Option<i64>,
    pub stdout: String,
    pub stderr: String,
    pub error: Option<String>,
}
impl Run {
    fn ok(&self) -> bool {
        self.status == Some(0)
    }
    /// error가 있으면 그것, 없으면 표준 오류의 첫 줄
    fn why(&self) -> String {
        self.error.clone().unwrap_or_else(|| first_line(&self.stderr))
    }
}

pub trait Deps {
    fn env(&self) -> &Env;
    /// allowed_only: 환경을 워커와 같은 허용 목록으로 줄인다(키·토큰이 보이지 않게)
    fn exec(&self, bin: &str, args: &[String], extra: &[(String, String)], allowed_only: bool) -> Run;
    fn launcher(&self, name: &str) -> Option<Launch>;
    fn node_version(&self) -> String;
    fn harness_dir(&self) -> String;
    fn config(&self, run: Option<&str>) -> Result<Value, String>;
    fn jev_key_source(&self) -> Option<String>;
    fn secret(&self, name: &str) -> Option<String>;
    fn agy_refusal(&self, run: Option<&str>) -> Option<String>;
    fn agy_usage(&self) -> Option<String>;
}

struct Real {
    env: Env,
    harness: String,
    node: String,
}
impl Deps for Real {
    fn env(&self) -> &Env {
        &self.env
    }
    fn exec(&self, bin: &str, args: &[String], extra: &[(String, String)], allowed_only: bool) -> Run {
        let mut merged = if allowed_only { allowed_env(&self.env) } else { self.env.clone() };
        for (k, v) in extra {
            merged.retain(|name, _| !name.eq_ignore_ascii_case(k));
            merged.insert(k.clone(), v.clone());
        }
        let env = (allowed_only || !extra.is_empty()).then_some(&merged);
        match exec_file(bin, args, Opts { env, timeout: Some(Duration::from_secs(20)), ..Default::default() }) {
            Ok(stdout) => Run { status: Some(0), stdout, ..Default::default() },
            Err(e) => Run {
                status: if e.code.is_some() { Some(-1) } else { e.status.map(i64::from) },
                error: e.code.map(|c| format!("spawnSync {bin} {c}")),
                stdout: e.stdout,
                stderr: e.stderr,
            },
        }
    }
    fn launcher(&self, name: &str) -> Option<Launch> {
        launcher(name, &self.env)
    }
    fn node_version(&self) -> String {
        self.node.clone()
    }
    fn harness_dir(&self) -> String {
        self.harness.clone()
    }
    fn config(&self, run: Option<&str>) -> Result<Value, String> {
        load_operator_config(&format!("{}/operator/operator.config.json", self.harness), run)
    }
    fn jev_key_source(&self) -> Option<String> {
        find_jev_key(&self.env, None, Some(&self.harness)).ok().flatten().map(|k| k.1)
    }
    fn secret(&self, name: &str) -> Option<String> {
        read_secret(name, &self.env, None, Some(&self.harness)).ok().flatten().map(|s| s.value)
    }
    fn agy_refusal(&self, run: Option<&str>) -> Option<String> {
        agy_refusal(run.unwrap_or(""), &|| agy_version(&self.env, &self.env))
    }
    fn agy_usage(&self) -> Option<String> {
        agy_usage(&self.env, &self.env)
    }
}

#[derive(Default)]
pub struct Options {
    pub repo: Option<String>,
    pub target_repo: Option<String>,
    pub run: Option<String>,
}

#[derive(Default)]
struct Checks(Vec<Value>);
impl Checks {
    fn put(&mut self, required: bool, id: &str, label: &str, ok: bool, detail: String, fix: String) -> bool {
        self.0.push(json!({ "required": required, "id": id, "label": label, "ok": ok, "detail": detail, "fix": fix }));
        ok
    }
    fn add(&mut self, id: &str, label: &str, ok: bool, detail: String, fix: &str) -> bool {
        self.put(true, id, label, ok, detail, fix.into())
    }
    fn warn(&mut self, id: &str, label: &str, ok: bool, detail: String, fix: String) -> bool {
        self.put(false, id, label, ok, detail, fix)
    }
}

pub fn run_preflight(opts: &Options, deps: &dyn Deps) -> Result<Value, String> {
    let env = deps.env();
    let run_dir = opts.run.as_deref().filter(|r| !r.is_empty());
    let mut checks = Checks::default();
    let cfg = match deps.config(run_dir) {
        Ok(c) => c,
        Err(e) => {
            let file = if e.contains(MODELS_FILE) { MODELS_FILE } else { "operator.local.json" };
            checks.add("config", "워커 설정", false, e, &format!("실행 폴더의 {file}을 고치거나 지우세요"));
            deps.config(None)?
        }
    };
    let run_with = |l: &Option<Launch>, args: &[&str], extra: &[(String, String)], allowed_only: bool| match l {
        Some(l) => {
            let full: Vec<String> = l.args.iter().cloned().chain(args.iter().map(|a| a.to_string())).collect();
            deps.exec(&l.bin, &full, extra, allowed_only)
        }
        None => Run { status: Some(-1), error: Some("찾지 못함".into()), ..Default::default() },
    };
    let try_run = |l: &Option<Launch>, args: &[&str], extra: &[(String, String)]| run_with(l, args, extra, false);
    let version_line = |r: &Run| if r.ok() { first_line(&r.stdout) } else { r.why() };

    let node = deps.node_version();
    let major = node.split('.').next().and_then(|m| m.parse::<f64>().ok()).unwrap_or(0.0);
    checks.add("node", &format!("node {MIN_NODE_MAJOR} 이상"), major >= MIN_NODE_MAJOR, format!("v{node}"), &format!("node {MIN_NODE_MAJOR} 이상을 설치하세요"));

    let git = try_run(&deps.launcher("git"), &["--version"], &[]);
    checks.add("git", "git", git.ok(), version_line(&git), "git을 설치하세요");

    let gh = deps.launcher("gh");
    let gh_version = try_run(&gh, &["--version"], &[]);
    let gh_ok = checks.add("gh", "GitHub CLI(gh)", gh_version.ok(), version_line(&gh_version), "https://cli.github.com 에서 gh를 설치하세요");
    let mut gh_auth = false;
    if gh_ok {
        let a = try_run(&gh, &["auth", "status"], &[]);
        gh_auth = a.ok();
        let said = first_line(if a.stderr.is_empty() { &a.stdout } else { &a.stderr });
        let detail = if gh_auth { "로그인됨".to_string() } else if said.is_empty() { "로그인 안 됨".to_string() } else { said };
        checks.add("gh-auth", "gh 로그인", gh_auth, detail, "gh auth login 을 실행하세요");
    }
    let visibility = |repo: &str| try_run(&gh, &["repo", "view", repo, "--json", "visibility", "-q", ".visibility"], &[]);
    let or = |text: String, fallback: &str| if text.is_empty() { fallback.to_string() } else { text };
    if let Some(repo) = opts.repo.as_deref().filter(|r| !r.is_empty()) {
        let mut ok = false;
        let mut detail = "gh 로그인이 필요해 확인하지 못함".to_string();
        if gh_auth {
            let v = visibility(repo);
            let vis = v.ok().then(|| js_trim(&v.stdout).to_string());
            ok = vis.as_deref() == Some("PRIVATE");
            detail = vis.unwrap_or_else(|| or(first_line(&v.stderr), "확인하지 못함"));
        }
        checks.add("repo", &format!("지정 저장소 {repo} 비공개"), ok, detail, &format!("비공개 저장소를 지정하세요. 저장소가 없으면 setup.mjs를 --repo 없이 돌리면 알아서 만들고, 이 이름을 쓰려면 --create-repo를 붙이거나 gh repo create {repo} --private로 만듭니다. 이미 공개인 저장소는 만들어 주지 않으니 다른 비공개 저장소를 지정하세요"));
    }

    const LOCAL: &str = "없어도 하네스는 로컬 흐름(run-reflect)으로 돌고 끝 보고에 \"CI 없음\"을 적습니다";
    match opts.target_repo.as_deref().filter(|r| !r.is_empty()) {
        None => {
            checks.warn("target-remote", "대상 저장소(PR·CI는 GitHub Actions)", false, "지정하지 않음".into(), format!("setup.mjs --target-repo <owner/name>으로 대상 저장소를 주고 --add-workflows로 워크플로를 PR 하나로 넣으세요. {LOCAL}"));
        }
        Some(t) if !gh_auth => {
            checks.warn("target-remote", &format!("대상 저장소 {t}"), false, "gh 로그인이 필요해 확인하지 못함".into(), format!("gh auth login 뒤 다시 점검하세요. {LOCAL}"));
        }
        Some(t) => {
            let view = visibility(t);
            let reach = view.ok();
            let detail = if reach { format!("있음({}). 공개 저장소면 PR 본문에는 링크만 답니다", js_trim(&view.stdout)) } else { or(first_line(&view.stderr), "읽지 못함") };
            checks.warn("target-remote", &format!("대상 저장소 {t}"), reach, detail, format!("저장소 이름과 gh 권한을 확인하세요. {LOCAL}"));
            if reach {
                let missing: Vec<&str> = ["harness-issue-pr.yml", "harness-handoff-pr.yml", "harness-train.yml"]
                    .into_iter()
                    .filter(|f| !try_run(&gh, &["api", &format!("repos/{t}/contents/.github/workflows/{f}?ref=main"), "--jq", ".path"], &[]).ok())
                    .collect();
                let detail = if missing.is_empty() { "셋 다 있음".to_string() } else { format!("없음: {}", missing.join(", ")) };
                checks.warn("target-workflows", "워크플로 틀이 대상 저장소 main에 있음", missing.is_empty(), detail, format!("setup.mjs --refresh --add-workflows로 PR 하나를 만들고 직접 머지하세요. {LOCAL}"));
                let p = try_run(&gh, &["api", &format!("repos/{t}/actions/permissions/workflow")], &[]);
                let perm = p.ok().then(|| serde_json::from_str::<Value>(&p.stdout).ok()).flatten().filter(|v| truthy(Some(v)));
                let can = perm.as_ref().and_then(|v| get(v, "can_approve_pull_request_reviews")) == Some(&Value::Bool(true));
                let detail = match &perm {
                    Some(v) => format!("can_approve_pull_request_reviews={}, default_workflow_permissions={}(워크플로가 contents·pull-requests write를 직접 적는다)", js_str(get(v, "can_approve_pull_request_reviews")), js_str(get(v, "default_workflow_permissions"))),
                    None => or(first_line(&p.stderr), "설정을 읽지 못함(저장소 관리자 권한이 필요할 수 있음)"),
                };
                checks.warn("target-actions", "Actions가 PR을 만들 수 있음", can, detail, format!("저장소 Settings → Actions → General → Workflow permissions에서 \"Allow GitHub Actions to create and approve pull requests\"를 켜세요. main 보호 규칙이 있으면 트레인의 main 빨리감기가 막힐 수 있습니다. {LOCAL}"));
            }
        }
    }

    if let Some(over) = env_get(env, "HARNESS_CLAUDE_BIN").filter(|o| !o.is_empty()) {
        checks.add("claude-bin", "HARNESS_CLAUDE_BIN 형태", !SHIM.is_match(over), over.clone(), "HARNESS_CLAUDE_BIN은 .cmd가 아니라 claude.exe 또는 .js 진입 파일을 가리키거나, 지우고 PATH의 claude를 쓰게 하세요");
    }
    let claude = deps.launcher("claude");
    let claude_version = try_run(&claude, &["--version"], &[]);
    let claude_runs = claude_version.ok();
    let claude_ok = claude_runs && version_at_least(&claude_version.stdout, MIN_CLAUDE_VERSION);
    let claude_old = (claude_runs && !claude_ok).then(|| format!("{MIN_CLAUDE_VERSION} 이상이 필요합니다"));
    let detail = match &claude {
        Some(l) if claude_runs => format!("{} ({}){}", first_line(&claude_version.stdout), l.args.first().unwrap_or(&l.bin), claude_old.as_ref().map(|o| format!(", {o}")).unwrap_or_default()),
        _ => claude_version.why(),
    };
    checks.add("claude", &format!("Claude Code(claude) {MIN_CLAUDE_VERSION} 이상, 코디네이터·오퍼레이터·claude 워커용"), claude_ok, detail, &format!("Claude Code {MIN_CLAUDE_VERSION} 이상을 설치(claude update)하고 claude 로 로그인하세요"));

    let jev = deps.jev_key_source();
    checks.add("jev-key", &format!("Jev(TypeSafe) 키 {KEY_NAME}, 리뷰어·라우팅용"), jev.is_some(), jev.map(|s| format!("있음({s})")).unwrap_or_else(|| "없음".into()), &format!("TypeSafe 콘솔에서 키를 만들어 환경 변수 {KEY_NAME}나 실행 폴더의 .env에 {KEY_NAME}=<키> 한 줄로 넣으세요"));

    // 워커 모델: 설정의 runners마다 CLI가 실행되는지 본다
    let mut models: Vec<Value> = Vec::new();
    let mut seen: HashMap<String, (bool, String)> = HashMap::new();
    let none = Value::Object(Map::new());
    for model in cfg.get("allowedModels").and_then(Value::as_array).into_iter().flatten() {
        let model = js_str(Some(model));
        let r = cfg.get("runners").and_then(|r| get(r, &model)).unwrap_or(&none);
        let first_command = get(r, "command").and_then(|c| c.get(0));
        let cli = get(r, "cli").filter(|v| !v.is_null()).or(first_command).filter(|v| truthy(Some(v))).map(|v| js_str(Some(v)));
        let mut push = |cli: Option<&str>, ok: bool, detail: String| models.push(json!({ "model": model, "cli": cli, "ok": ok, "detail": detail }));
        let Some(cli) = cli else {
            push(None, false, "설정에 실행 경로 없음".into());
            continue;
        };
        if !seen.contains_key(&cli) {
            let v = if cli == "claude" { claude_version.clone() } else { run_with(&deps.launcher(&cli), &["--version"], &[], cli == "agy") };
            let old = if cli == "claude" { claude_old.clone() } else { None };
            let detail = if v.ok() {
                let mut parts = vec![or(first_line(&v.stdout), "실행됨")];
                parts.extend(old.clone());
                parts.join(", ")
            } else {
                v.error.clone().unwrap_or_else(|| {
                    let line = first_line(&v.stderr);
                    if line.is_empty() { format!("종료 코드 {}", v.status.map(|s| s.to_string()).unwrap_or_else(|| "null".into())) } else { line }
                })
            };
            seen.insert(cli.clone(), (v.ok() && old.is_none(), detail));
        }
        let (base_ok, base_detail) = seen[&cli].clone();
        let mut secrets = Vec::new();
        let mut missing = Vec::new();
        for name in get(r, "secretEnv").and_then(Value::as_array).into_iter().flatten().map(|n| js_str(Some(n))) {
            match deps.secret(&name).filter(|v| !v.is_empty()) {
                Some(v) => secrets.push((name, v)),
                None => missing.push(name),
            }
        }
        if !missing.is_empty() {
            push(Some(&cli), false, format!("비밀값 {} 없음. 환경 변수나 실행 폴더의 .env에 넣으세요", missing.join(", ")));
            continue;
        }
        if base_ok && cli == "pi" && truthy(get(r, "modelId")) {
            let mut ids: Vec<String> = vec![js_str(get(r, "modelId"))];
            for id in get(r, "tiers").and_then(Value::as_object).into_iter().flatten().map(|(_, v)| js_str(Some(v))) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            let mut bad = Vec::new();
            for id in &ids {
                let a = try_run(&deps.launcher("pi"), &["auth", "check", "--model", id], &secrets);
                if !a.ok() {
                    let why = [first_line(&a.stdout), first_line(&a.stderr)].into_iter().find(|l| !l.is_empty()).unwrap_or_else(|| format!("종료 코드 {}", a.status.map(|s| s.to_string()).unwrap_or_else(|| "null".into())));
                    bad.push(format!("{id}: {why}"));
                }
            }
            if !bad.is_empty() {
                push(Some(&cli), false, format!("Pi 계정 준비 안 됨({}). pi auth login으로 연결하세요", bad.join("; ")));
                continue;
            }
            let (mut denied, mut unsure) = (Vec::new(), Vec::new());
            for id in &ids {
                let a = try_run(&deps.launcher("pi"), &ask_args(id), &secrets);
                if !a.ok() {
                    let list = if is_denied(&format!("{}\n{}", a.stdout, a.stderr)) { &mut denied } else { &mut unsure };
                    list.push(id.as_str());
                }
            }
            let ready = format!("{base_detail}, 계정 준비됨({})", ids.join(", "));
            let detail = if !denied.is_empty() {
                format!("모델 접근 권한 없음({}). 제공사 계정에서 이 모델을 쓸 수 있는지, 키가 맞는지 확인하세요", denied.join(", "))
            } else if !unsure.is_empty() {
                format!("{ready}, 모델 응답은 확인 못 함({})", unsure.join(", "))
            } else {
                format!("{ready}, 모델 응답 확인")
            };
            push(Some(&cli), denied.is_empty(), detail);
            continue;
        }
        if base_ok && cli == "agy" && first_command.and_then(Value::as_str) == Some("agy") {
            let no = deps.agy_refusal(run_dir);
            let usage = if no.is_some() { None } else { deps.agy_usage() };
            let detail = no.unwrap_or_else(|| match &usage {
                Some(u) => format!("{base_detail}, 확인한 버전, 남은 한도 {u}"),
                None => format!("{base_detail}, 로그인 확인 안 됨(agy usage가 한도를 내지 않음). agy를 한 번 열어 로그인하세요"),
            });
            push(Some(&cli), usage.is_some(), detail);
            continue;
        }
        push(Some(&cli), base_ok, base_detail);
    }
    let usable: Vec<String> = models.iter().filter(|m| m["ok"] == Value::Bool(true)).map(|m| shown(&js_str(m.get("model"))).to_string()).collect();
    let providers = usable.len();
    let unusable: Vec<String> = models.iter().filter(|m| m["ok"] != Value::Bool(true)).map(|m| format!("{}({})", shown(&js_str(m.get("model"))), m.get("cli").filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_else(|| "?".into()))).collect();
    let listed = if usable.is_empty() { "없음".to_string() } else { usable.join(", ") };
    checks.add("providers", &format!("쓸 수 있는 워커 모델 {MIN_PROVIDERS}곳 이상"), providers >= MIN_PROVIDERS, format!("{providers}곳: {listed}"), &format!("워커를 띄울 모델이 {MIN_PROVIDERS}곳 이상 필요합니다. {} 중 하나 이상을 설치·로그인하세요", unusable.join(", ")));

    let ok = checks.0.iter().all(|c| c["ok"] == Value::Bool(true) || c["required"] != Value::Bool(true));
    Ok(json!({ "ok": ok, "checks": checks.0, "models": models, "providers": providers }))
}

pub fn format_report(res: &Value) -> String {
    let mut out: Vec<String> = Vec::new();
    for c in res["checks"].as_array().into_iter().flatten() {
        let ok = c["ok"] == Value::Bool(true);
        let mark = if ok { "통과" } else if c["required"] == Value::Bool(true) { "실패" } else { "경고" };
        out.push(format!("{mark}  {}  — {}", js_str(c.get("label")), js_str(c.get("detail"))));
        if !ok && truthy(c.get("fix")) {
            out.push(format!("      할 일: {}", js_str(c.get("fix"))));
        }
    }
    out.push(String::new());
    out.push("모델(워커·리뷰어):".into());
    for m in res["models"].as_array().into_iter().flatten() {
        let cli = m.get("cli").filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_else(|| "?".into());
        out.push(format!("  {}  {} ({cli})  — {}", if m["ok"] == Value::Bool(true) { "있음" } else { "없음" }, shown(&js_str(m.get("model"))), js_str(m.get("detail"))));
    }
    out.push(String::new());
    out.push(if res["ok"] == Value::Bool(true) { "사전 점검 통과" } else { "사전 점검 실패: 위의 \"할 일\"을 마친 뒤 다시 돌리세요" }.into());
    out.join("\n")
}

/// 진입 파일이 넘긴 Node의 버전(자식에게는 물려주지 않는다).
pub const NODE_VERSION_VAR: &str = "HARNESS_NATIVE_NODE_VERSION";

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let known = ["--repo", "--target-repo", "--run", "--json"];
    let value_of = |name: &str| argv.iter().position(|a| a == name).map(|i| argv.get(i + 1).filter(|v| !v.is_empty()).cloned());
    let bad_repo = |v: &Option<Option<String>>| match v {
        Some(Some(v)) => v.starts_with("--") || !REPO.is_match(v),
        Some(None) => true,
        None => false,
    };
    let (repo, target, run) = (value_of("--repo"), value_of("--target-repo"), value_of("--run"));
    let bad_run = matches!(&run, Some(v) if v.as_ref().is_none_or(|v| !Path::new(v).exists()));
    if argv.iter().any(|a| a.starts_with("--") && !known.contains(&a.as_str())) || bad_repo(&repo) || bad_repo(&target) || bad_run {
        host.write_err("usage: node harness/preflight.mjs [--repo <owner/name>] [--target-repo <owner/name>] [--run <실행 폴더>] [--json]");
        return Ok(2);
    }
    let mut env = env.clone();
    let node = env.remove(NODE_VERSION_VAR).unwrap_or_default();
    std::env::remove_var(NODE_VERSION_VAR);
    let deps = Real { env, harness: host.harness_dir(), node };
    let res = run_preflight(&Options { repo: repo.flatten(), target_repo: target.flatten(), run: run.flatten() }, &deps)?;
    let text = if argv.iter().any(|a| a == "--json") { serde_json::to_string_pretty(&res).map_err(|e| e.to_string())? } else { format_report(&res) };
    host.write(&text);
    Ok(if res["ok"] == Value::Bool(true) { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{agy_calls_without_secrets, env_with_secrets, repo, Temp};

    #[test]
    fn agy_does_not_see_the_keys_when_checked() {
        let run = Temp::new("preflight-secrets");
        // 개발하는 PC의 .env(하네스 옆)를 읽지 않게 설정만 베껴 쓴다
        run.write("kit/harness/operator/operator.config.json", std::fs::read(format!("{}/harness/operator/operator.config.json", repo())).unwrap());
        run.write("operator.local.json", r#"{"runners":{"gemini":{"cli":"agy"}}}"#);
        let deps = Real { env: env_with_secrets(&run), harness: run.path("kit/harness"), node: "24.0.0".into() };
        let res = run_preflight(&Options { run: Some(run.0.clone()), ..Default::default() }, &deps).unwrap();
        let gemini = res["models"].as_array().unwrap().iter().find(|m| m["model"] == "gemini").unwrap();
        assert_eq!((&gemini["ok"], &gemini["detail"]), (&json!(true), &json!("1.6.3, 확인한 버전, 남은 한도 Weekly 94%")));
        assert_eq!(agy_calls_without_secrets(&run), ["--version", "--version", "usage"]);
    }
}
