//! operator/merge-adapter.mjs의 runScript: merge-adapter-enqueue·merge-adapter-land·run-reflect의 본체.
//! 종료 코드는 보고 줄에서 정한다. 2 설정·인자·검사 실패(아무것도 합치지 않음), 3 중단.
use crate::jsx::{get, js_str, js_trim, str_or_empty, truthy, utf16_prefix};
use crate::port::config::load_operator_config;
use crate::port::exec::{env_get, exec_file, script_aware, Env, Opts};
use crate::port::gh_deps::{date_parse, GhDeps};
use crate::port::github_flow::one_line;
use crate::port::host::Host;
use crate::port::issue_body::parse_depends_on;
use crate::port::launch::{default_git, fwd, handoff_running, prune_reflected_handoffs, read_pruned};
use crate::port::merge::*;
use crate::port::proven::{normalize_rest_comments, parse_paginated, proven_issues_on_main, GitFail};
use crate::port::protocol::STATES;
use crate::port::report::{exit_code, format_line};
use regex::Regex;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

const DEFAULT_GH_TIMEOUT_MS: u64 = 60 * 1000;
static HANDOFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h[1-9][0-9]{0,8}$").expect("regex"));
static REPO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("regex"));
static ISSUE_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/issues/[1-9][0-9]{0,9}$").expect("regex"));
/// enqueue가 건드리지 않는 상태
const ENQUEUE_KEEP: [&str; 6] = ["막힘", "보류", "거부목록", "반영됨", "허용됨", "대기"];
const EXCLUDED: [&str; 6] = ["거부목록", "미완료", "막힘", "보류", "대기", "결정대기"];

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Enqueue,
    Land,
    Reflect,
}

/// gh api --paginate가 이어 붙인 배열을 읽어 댓글 모양을 맞추고 시간순으로.
pub fn issue_data(gh: GhFn, repo: &str, n: u64, view: Option<Value>) -> Result<Value, Error> {
    let number = n.to_string();
    let mut view = match view {
        Some(v) => v,
        None => serde_json::from_str(&gh(&["issue", "view", &number, "--repo", repo, "--json", "number,title,state,labels,body,url"])?).map_err(|_| Error::Other("SyntaxError".into()))?,
    };
    let page = gh(&["api", &format!("repos/{repo}/issues/{n}/comments?per_page=100"), "--paginate"])?;
    let raw = parse_paginated(&page).map_err(Error::Harness)?;
    let mut comments = normalize_rest_comments(&raw);
    comments.sort_by(|a, b| {
        let t = |c: &Value| date_parse(get(c, "createdAt"));
        let id = |c: &Value| get(c, "id").and_then(Value::as_f64);
        match (t(a), t(b)) {
            (Some(x), Some(y)) if x != y => x.cmp(&y),
            _ => id(a).partial_cmp(&id(b)).unwrap_or(std::cmp::Ordering::Equal),
        }
    });
    view["number"] = json!(n);
    view["comments"] = Value::Array(comments);
    Ok(view)
}

/// gh 호출(HARNESS_GH_BIN은 시험용 가짜 gh): 셸 없이, 시간 제한과 출력 상한.
pub fn gh_run(env: &Env, timeout_ms: u64, args: &[&str]) -> Result<String, Error> {
    let (file, mut full) = match env_get(env, "HARNESS_GH_BIN").filter(|c| !c.is_empty()) {
        Some(custom) => script_aware(custom),
        None => ("gh".into(), Vec::new()),
    };
    full.extend(args.iter().map(|a| a.to_string()));
    Ok(exec_file(&file, &full, Opts { timeout: Some(Duration::from_millis(timeout_ms)), max_buffer: 16 * 1024 * 1024, ..Default::default() })?)
}

pub fn state_of(labels: Option<&Value>) -> Option<String> {
    let found: Vec<String> = label_names(labels).into_iter().filter(|n| STATES.contains(&n.as_str())).collect();
    (found.len() == 1).then(|| found[0].clone())
}

/// proven.rs가 쓰는 git 모양
pub fn proven(git: &Git, memo: &str, run: &str) -> Result<BTreeSet<u64>, Error> {
    proven_issues_on_main(
        &mut |memo, args| {
            git.run(memo, args).map_err(|e| match e {
                Error::Exec(e) => GitFail { status: e.status.map(i64::from), message: e.stderr },
                _ => GitFail { status: None, message: "git".into() },
            })
        },
        memo,
        run,
    )
    .map_err(|_| Error::Other("Error".into()))
}

struct Script<'a, 'h> {
    ctx: Ctx<'a, 'h>,
    repo: String,
    env: Env,
    cfg: Value,
    config: Value,
    gh_timeout_ms: u64,
    deps: Option<GhDeps>,
}

enum Adapter {
    Injected,
    Local,
    Queue,
}

impl Script<'_, '_> {
    fn value(&self, name: &str) -> Option<Value> {
        self.ctx.host.borrow().value(name).filter(|v| !v.is_null())
    }
    fn injected(&self, name: &str) -> bool {
        self.ctx.host.borrow().injected(name)
    }
    fn call(&self, name: &str, args: Value) -> Result<Value, Error> {
        Ok(self.ctx.host.borrow_mut().call(name, args)?)
    }
    fn write_err(&self, line: &str) {
        self.ctx.host.borrow_mut().write_err(line);
    }
    fn gh(&self, args: &[&str]) -> Result<String, Error> {
        gh_run(&self.env, self.gh_timeout_ms, args)
    }
    fn fetch(&self, n: u64) -> Result<Value, Error> {
        if self.injected("fetchIssueData") {
            return self.call("fetchIssueData", json!([n]));
        }
        issue_data(&|args| self.gh(args), &self.repo, n, None)
    }
    fn set_state(&mut self, n: u64, state: &str) -> Result<(), Error> {
        if self.injected("setState") {
            self.call("setState", json!([n, state]))?;
            return Ok(());
        }
        let (repo, env, timeout) = (&self.repo, &self.env, self.gh_timeout_ms);
        self.deps.get_or_insert_with(|| GhDeps::with_timeout(repo, env.clone(), Duration::from_millis(timeout))).set_state(n, state).map_err(Error::Other)
    }
    fn adapter(&self) -> Result<Adapter, Error> {
        if self.injected("adapter.enqueue") || self.injected("adapter.land") || self.value("adapter").is_some() {
            return Ok(Adapter::Injected);
        }
        let queue = self.cfg.get("ci").and_then(|c| c.get("mergeQueue"));
        match queue.and_then(Value::as_str) {
            Some("local") => Ok(Adapter::Local),
            Some("github" | "github-queue") => {
                check_queue_repo(&self.repo)?;
                Ok(Adapter::Queue)
            }
            _ => {
                let shown = utf16_prefix(&serde_json::to_string(&js_str(queue)).unwrap_or_default(), 40);
                Err(Error::Config(format!("알 수 없는 ci.mergeQueue 값입니다: {shown}")))
            }
        }
    }
    fn url(&self, n: u64, data: Option<&Value>) -> String {
        match data.and_then(|d| get(d, "url")).and_then(Value::as_str).filter(|u| ISSUE_URL.is_match(u)) {
            Some(u) => u.to_string(),
            None => format!("https://github.com/{}/issues/{n}", self.repo),
        }
    }
    fn row(&self, n: u64, state: &str, data: Option<&Value>) -> Value {
        json!({ "number": n, "state": state, "url": self.url(n, data) })
    }

    fn enqueue(&mut self) -> Result<Vec<Value>, Error> {
        let adapter = self.adapter()?;
        let git = self.ctx.session();
        let memo = self.ctx.memo.clone();
        let tips = discover_tips(&git, &memo, &self.ctx.handoff)?;
        let mut on_main = HashSet::new();
        for (n, sha) in &tips {
            if git.is_ancestor(&memo, sha, "refs/heads/main")? {
                on_main.insert(*n);
            }
        }
        if tips.is_empty() {
            return Err(Error::Harness("이 하달의 이슈 브랜치가 없습니다.".into()));
        }
        let mut datas = HashMap::new();
        for (n, _) in &tips {
            datas.insert(*n, self.fetch(*n)?);
        }
        let (mut rows, mut skipped, mut todo) = (Vec::new(), Vec::new(), Vec::new());
        for (n, _) in &tips {
            let n = *n;
            let data = datas.get(&n);
            let state = state_of(data.and_then(|d| get(d, "labels")));
            if let Some(state) = state.filter(|s| ENQUEUE_KEEP.contains(&s.as_str())) {
                skipped.push(self.row(n, &state, data));
            } else if Path::new(&format!("{}/handoffs/{}/question-{n}.json", self.ctx.run, self.ctx.handoff)).exists() {
                // 워커가 묻고 답을 받지 못했다: 반쯤 한 커밋이 있을 수 있어 합치지 않는다
                skipped.push(self.row(n, "막힘", data));
            } else if on_main.contains(&n) {
                skipped.push(self.row(n, "반영됨", data));
            } else {
                todo.push(n);
            }
        }
        if !todo.is_empty() {
            let nodes: Vec<Value> = todo.iter().map(|n| json!({ "issue": n, "dependsOn": parse_depends_on(&str_or_empty(datas.get(n).and_then(|d| get(d, "body")))).unwrap_or_default() })).collect();
            let (ordered, cyclic) = order_allowed(&nodes);
            let items: Vec<u64> = ordered.iter().chain(&cyclic).map(Node::issue).collect();
            let results = match adapter {
                Adapter::Local => local_enqueue(&items, &self.ctx)?,
                Adapter::Queue => queue_enqueue(&items, &self.ctx, &|args| self.gh(args), &self.repo)?,
                Adapter::Injected => {
                    let listed: Vec<Value> = items.iter().map(|i| json!({ "issue": i })).collect();
                    self.call("adapter.enqueue", json!([listed, {}]))?.as_array().cloned().unwrap_or_default()
                }
            };
            for r in results {
                let issue = r.issue();
                let status = get(&r, "status").and_then(Value::as_str).unwrap_or("");
                let state = match status {
                    "merged" => "리뷰대기",
                    "rejected" => "미완료",
                    "queued" => "진행중",
                    _ => "보류",
                };
                if status == "merged" || status == "rejected" {
                    self.set_state(issue, state)?;
                }
                rows.push(self.row(issue, state, datas.get(&issue)));
            }
        }
        rows.extend(skipped);
        Ok(rows)
    }

    fn land(&mut self) -> Result<Vec<Value>, Error> {
        let adapter = self.adapter()?;
        let memo = self.ctx.memo.clone();
        let handoff = self.ctx.handoff.clone();
        let git = self.ctx.session();
        let tips = discover_tips(&git, &memo, &handoff)?;
        let (later, earlier) = other_handoffs(&git, &memo, &handoff)?;
        if let Some(order) = base_order_problem(&git, &memo, &self.ctx.run, &handoff, &tips, &HashSet::new())? {
            return Err(Error::Harness(order));
        }
        let numbers: Vec<u64> = tips.iter().map(|t| t.0).collect();
        if numbers.is_empty() {
            // 반영 뒤 정리된 하달을 다시 반영하면 지금 상태를 보고한다
            let pruned = read_pruned(&self.ctx.run, &handoff).map_err(|_| Error::Other("Error".into()))?;
            let Some(pruned) = pruned else { return Err(Error::Harness("이 하달의 이슈 브랜치가 없습니다.".into())) };
            let proven = proven(&self.ctx.session(), &memo, &self.ctx.run)?;
            self.write_err(&format!("참고: {handoff}는 반영된 뒤 정리된 하달입니다(브랜치 없음). 지금 상태만 보고합니다."));
            let mut rows = Vec::new();
            for n in pruned {
                let data = self.fetch(n)?;
                rows.push(self.row(n, if proven.contains(&n) { "반영됨" } else { "보류" }, Some(&data)));
            }
            return Ok(rows);
        }
        let mut issues = Vec::new();
        for &n in &numbers {
            let mut data = self.fetch(n)?;
            if !data.is_object() {
                data = json!({});
            }
            data["number"] = json!(n);
            issues.push(data);
        }
        // 이슈마다 처음 정해진 이유 하나만 쓴다
        let mut why: HashMap<u64, String> = HashMap::new();
        for (i, n) in issues.iter().zip(&numbers) {
            if parse_depends_on(&str_or_empty(get(i, "body"))).is_none() {
                why.entry(*n).or_insert_with(|| "`## 의존하는 이슈` 절을 읽을 수 없습니다. 절은 하나만 두고 `#번호`(쉼표 구분) 또는 `없음`만 적으세요.".into());
            }
        }
        let login = self.value("reviewerLogin").or_else(|| self.config.get("reviewerLogin").cloned());
        let tip_of: HashMap<u64, String> = tips.iter().cloned().collect();
        let collected = collect_allowed(&issues, login.as_ref().and_then(Value::as_str));
        let allowed_all: Vec<Value> = collected
            .iter()
            .filter(|a| {
                let (issue, sha) = (a.issue(), js_str(get(a, "sha")));
                if later.contains(&issue) {
                    why.entry(issue).or_insert_with(|| "더 뒤의 하달에 같은 이슈의 브랜치가 있어 이 하달의 결과는 대체됐습니다".into());
                    return false;
                }
                if tip_of.get(&issue) != Some(&sha) && earlier.get(&issue).is_some_and(|s| s.contains(&sha)) {
                    why.entry(issue).or_insert_with(|| "허용된 커밋이 이 하달이 아니라 앞선 하달의 결과입니다".into());
                    return false;
                }
                true
            })
            .cloned()
            .collect();
        let allowed_numbers: HashSet<u64> = allowed_all.iter().map(Node::issue).collect();
        let collected_numbers: HashSet<u64> = collected.iter().map(Node::issue).collect();
        for (i, n) in issues.iter().zip(&numbers) {
            if collected_numbers.contains(n) {
                continue;
            }
            let state = state_of(get(i, "labels"));
            why.entry(*n).or_insert_with(|| match state.filter(|s| EXCLUDED.contains(&s.as_str())) {
                Some(s) => format!("상태가 {s}입니다"),
                None => "쓸 수 있는 허용 판정이 없습니다(최신 판정이 허용이 아니거나, 판정 뒤에 새 결과 보고서가 있거나, 보고서·판정이 수정됐거나, 커밋 해시가 묶이지 않음)".into(),
            });
        }
        // 이 하달 밖 의존은 main에 그 이슈의 병합 커밋이 있을 때만 충족된 것이다
        let number_set: HashSet<u64> = numbers.iter().copied().collect();
        let mut outside: Vec<u64> = Vec::new();
        for d in allowed_all.iter().flat_map(Node::depends) {
            if !number_set.contains(&d) && !outside.contains(&d) {
                outside.push(d);
            }
        }
        let unproven: Vec<u64> = if outside.is_empty() {
            Vec::new()
        } else {
            let proven = proven(&self.ctx.session(), &memo, &self.ctx.run)?;
            outside.into_iter().filter(|d| !proven.contains(d)).collect()
        };
        let blocked: Vec<u64> = numbers.iter().filter(|n| !allowed_numbers.contains(n)).chain(&unproven).copied().collect();
        let eligible = exclude_dependents(&allowed_all, &blocked);
        let eligible_numbers: HashSet<u64> = eligible.iter().map(Node::issue).collect();
        let dead: HashSet<u64> = blocked.iter().copied().chain(allowed_all.iter().map(Node::issue).filter(|n| !eligible_numbers.contains(n))).collect();
        for a in &allowed_all {
            if eligible_numbers.contains(&a.issue()) {
                continue;
            }
            let d = a.depends().into_iter().find(|x| dead.contains(x));
            let shown = d.map(|d| d.to_string()).unwrap_or_else(|| "undefined".into());
            let reason = if d.is_some_and(|d| unproven.contains(&d)) { format!("의존하는 #{shown}가 main에 반영되지 않았습니다") } else { format!("의존하는 #{shown}가 이번에 반영되지 않습니다") };
            why.entry(a.issue()).or_insert(reason);
        }
        let (ordered, cyclic) = order_allowed(&eligible);
        for c in &cyclic {
            why.entry(c.issue()).or_insert_with(|| "의존 관계에 순환이 있습니다".into());
        }
        let mut landed: HashMap<u64, Value> = HashMap::new();
        if !ordered.is_empty() {
            let listed = Value::Array(ordered);
            let outcome = match adapter {
                Adapter::Local => local_land(&listed, &self.ctx)?,
                Adapter::Queue => queue_land(listed.as_array().expect("배열"), &self.ctx, &|args| self.gh(args), &self.repo)?,
                Adapter::Injected => self.call("adapter.land", json!([listed, {}]))?,
            };
            for r in outcome.get("results").and_then(Value::as_array).into_iter().flatten() {
                landed.insert(r.issue(), r.clone());
            }
        }
        // 반영됨은 허용된 해시가 land 뒤의 main의 조상일 때만
        let mut on_main = HashSet::new();
        let verify = self.ctx.session();
        for (n, r) in &landed {
            let status = get(r, "status").and_then(Value::as_str).unwrap_or("");
            let sha = str_or_empty(get(r, "sha"));
            if (status == "merged" || status == "already") && sha.len() == 40 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && verify.is_ancestor(&memo, &sha, "refs/heads/main")? {
                on_main.insert(*n);
            }
        }
        let mut rows = Vec::new();
        for &n in &numbers {
            let data = issues.iter().find(|i| i.issue() == n || get(i, "number").and_then(Value::as_u64) == Some(n));
            if on_main.contains(&n) {
                self.set_state(n, "반영됨")?;
                rows.push(self.row(n, "반영됨", data));
                continue;
            }
            // 합쳐지지 않은 이슈는 어떤 이유든 종료 코드 0이 되지 않게: 거부목록·막힘은 그대로, 나머지는 보류
            let state = state_of(data.and_then(|d| get(d, "labels")));
            if let Some(r) = landed.get(&n) {
                let status = js_str(get(r, "status"));
                let reason = get(r, "reason").filter(|v| truthy(Some(v))).map(|v| format!(": {}", js_str(Some(v)))).unwrap_or_default();
                why.entry(n).or_insert_with(|| if status == "queued" { "큐에 넣었고 아직 main에 없습니다".into() } else { format!("합치기 결과 {status}{reason}") });
            }
            let shown = why.entry(n).or_insert_with(|| "main에서 허용된 커밋을 확인하지 못했습니다".into()).clone();
            self.write_err(&format!("참고: #{n}을 반영에서 뺐습니다: {shown}"));
            let kept = state.filter(|s| s == "거부목록" || s == "막힘").unwrap_or_else(|| "보류".into());
            rows.push(self.row(n, &kept, data));
        }
        Ok(rows)
    }
}

fn parse_args(argv: &[String]) -> Result<String, Error> {
    if argv.len() != 2 || argv[0] != "--handoff" {
        return Err(Error::Usage("사용법: --handoff h<N> (다른 인자나 중복은 허용하지 않습니다)".into()));
    }
    if !HANDOFF.is_match(&argv[1]) {
        return Err(Error::Usage("--handoff는 h<번호> 모양이어야 합니다(예: h1).".into()));
    }
    Ok(argv[1].clone())
}

fn read_configs(env: &Env) -> Result<(String, Value, Value), Error> {
    let run = fwd(&std::path::absolute(super::run_dir(env))?.to_string_lossy());
    let config_file = format!("{run}/harness.json");
    if !Path::new(&config_file).exists() {
        return Err(Error::Harness("실행 폴더에 harness.json이 없습니다.".into()));
    }
    let config: Value = serde_json::from_slice(&std::fs::read(&config_file)?).map_err(|_| Error::Other("SyntaxError".into()))?;
    if ["harnessDir", "targetProject", "designatedRepo"].iter().any(|k| !config.get(*k).is_some_and(Value::is_string)) {
        return Err(Error::Config("harness.json에 harnessDir·targetProject·designatedRepo가 필요합니다.".into()));
    }
    if !REPO.is_match(config["designatedRepo"].as_str().unwrap_or("")) {
        return Err(Error::Config("harness.json의 designatedRepo 모양이 올바르지 않습니다.".into()));
    }
    let harness = fwd(config["harnessDir"].as_str().unwrap_or(""));
    let cfg = load_operator_config(&format!("{harness}/operator/operator.config.json"), Some(&run)).map_err(Error::Config)?;
    Ok((run, config, cfg))
}

fn script(kind: Kind, argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, Error> {
    let handoff = parse_args(argv)?;
    let (run, config, cfg) = read_configs(env)?;
    if !Path::new(&format!("{run}/handoffs/{handoff}")).exists() {
        return Err(Error::Harness(format!("하달 {handoff} 폴더가 없습니다.")));
    }
    let stopped = exit_code(Some(&json!([])), Some(&json!({ "stopped": true }))).map_err(Error::Other)? as i32;
    let injected_stop = host.injected("isStopped");
    let is_stop = if injected_stop { truthy(Some(&host.call("isStopped", json!([]))?)) } else { crate::port::launch::is_stopped(&run, &handoff) };
    if is_stop {
        return Ok(stopped);
    }
    let _lock = acquire_lock(&format!("{run}/handoffs/{handoff}/merge.lock"))?;
    let value = |k: &str| host.value(k).filter(|v| !v.is_null());
    let positive = |k: &str| config.get(k).and_then(Value::as_f64).filter(|v| v.fract() == 0.0 && *v > 0.0 && *v <= 9_007_199_254_740_991.0);
    let number = |k: &str| value(k).and_then(|v| v.as_f64());
    let base_env: Env = match value("env").and_then(|v| v.as_object().cloned()) {
        Some(o) => o.iter().map(|(k, v)| (k.clone(), js_str(Some(v)))).collect(),
        None => super::process_env(),
    };
    let (git_bin, git_timeout, clone_timeout) = (value("gitBin").map(|v| js_str(Some(&v))), number("gitTimeoutMs").or_else(|| positive("gitTimeoutMs")), number("cloneTimeoutMs").or_else(|| positive("cloneTimeoutMs")));
    let (test_timeout, budget, cap) = (number("testTimeoutMs"), number("budgetMs"), number("outputCap"));
    let gh_timeout_ms = number("ghTimeoutMs").map(|v| v as u64).unwrap_or(DEFAULT_GH_TIMEOUT_MS);
    let memo = fwd(config["targetProject"].as_str().unwrap_or(""));
    let repo = config["designatedRepo"].as_str().unwrap_or("").to_string();
    let shared: RefCell<&mut dyn Host> = RefCell::new(host);
    let ctx = Ctx {
        memo: memo.clone(),
        run: run.clone(),
        handoff: handoff.clone(),
        env: base_env,
        git_bin,
        git_timeout_ms: git_timeout,
        clone_timeout_ms: clone_timeout,
        test_timeout_ms: test_timeout,
        budget_ms: budget,
        output_cap: cap,
        default_stopped: true,
        host: &shared,
    };
    let mut s = Script { ctx, repo, env: env.clone(), cfg, config: config.clone(), gh_timeout_ms, deps: None };
    let rows = if kind == Kind::Enqueue { s.enqueue()? } else { s.land()? };
    drop(_lock);
    let lines = rows.iter().map(|r| format_line(Some(r))).collect::<Result<Vec<_>, _>>().map_err(Error::Harness)?;
    shared.borrow_mut().write(&lines.join("\n"));
    // 로컬 반영 뒤 정리: 이슈가 모두 main에 반영된 하달의 브랜치·작업 폴더를 지운다. 실패는 결과를 바꾸지 않는다
    if kind == Kind::Reflect {
        let pruned = (|| -> Result<Value, String> {
            let git = Git::open(env, None, None);
            let proven: HashSet<u64> = proven(&git, &memo, &run).map_err(|_| "Error".to_string())?.into_iter().collect();
            prune_reflected_handoffs(&run, &memo, &proven, &|h| handoff_running(&run, h), &default_git)
        })();
        let mut host = shared.borrow_mut();
        match pruned {
            Ok(result) => {
                let cleaned: Vec<String> = result.get("cleaned").and_then(Value::as_array).into_iter().flatten().map(|v| js_str(Some(v))).collect();
                if !cleaned.is_empty() {
                    host.write_err(&format!("참고: 반영된 하달을 정리했습니다: {}(브랜치·작업 폴더)", cleaned.join(", ")));
                }
                for x in result.get("failed").and_then(Value::as_array).into_iter().flatten() {
                    host.write_err(&format!("참고: {}를 정리하지 못했습니다: {}", js_str(get(x, "handoff")), utf16_prefix(&one_line(&js_str(get(x, "reason"))), 160)));
                }
            }
            Err(e) => host.write_err(&format!("참고: 반영된 하달 정리를 건너뛰었습니다({}).", utf16_prefix(&one_line(&e), 120))),
        }
    }
    let code = exit_code(Some(&Value::Array(rows)), None).map_err(Error::Harness)?;
    Ok(code as i32)
}

pub fn run_script(kind: Kind, argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let result = script(kind, argv, env, host);
    let reason = match result {
        Ok(code) => return Ok(code),
        Err(Error::Stopped) => return exit_code(Some(&json!([])), Some(&json!({ "stopped": true }))).map(|c| c as i32),
        Err(Error::Usage(m)) => format!("인자 오류: {m}"),
        Err(Error::Config(m)) => format!("설정 오류: {m}"),
        Err(Error::Integrity(m)) => format!("무결성 검사 실패: {m}"),
        Err(Error::Harness(m)) => m,
        Err(e) if e.timed_out() => "외부 명령(git 또는 gh)이 제한 시간을 넘겨 중단했습니다. 아무것도 바꾸지 않았습니다.".into(),
        // 그 밖의 오류는 이슈·워커가 고른 문자열이 섞일 수 있어 원문을 싣지 않는다
        Err(Error::Exec(e)) => format!("합치는 중 예기치 못한 오류가 났습니다({}).", e.code.unwrap_or("Error")),
        Err(Error::Other(code)) => format!("합치는 중 예기치 못한 오류가 났습니다({}).", utf16_prefix(&one_line(&code), 30)),
        Err(Error::Thrown(e)) => format!("합치는 중 예기치 못한 오류가 났습니다({}).", utf16_prefix(&one_line(js_trim(&e.name)), 30)),
    };
    host.write_err(&format!("오류: {}", one_line(&reason)));
    Ok(2)
}

/// 시험 전용(어댑터 대조): createLocalSequential().enqueue/land를 그대로 부른 것처럼. 결과나 오류를 JSON 한 줄로 낸다.
fn adapter(land: bool, argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let input: Value = serde_json::from_str(argv.first().map(String::as_str).unwrap_or("null")).map_err(|e| e.to_string())?;
    let value = |k: &str| host.value(k).filter(|v| !v.is_null());
    let text = |k: &str| value(k).map(|v| js_str(Some(&v))).unwrap_or_default();
    let number = |k: &str| value(k).and_then(|v| v.as_f64());
    let (memo, run, handoff) = (text("memo"), text("run"), text("handoff"));
    let git_bin = value("gitBin").map(|v| js_str(Some(&v)));
    let (git_timeout_ms, clone_timeout_ms, test_timeout_ms, budget_ms, output_cap) = (number("gitTimeoutMs"), number("cloneTimeoutMs"), number("testTimeoutMs"), number("budgetMs"), number("outputCap"));
    let outcome = {
        let shared: RefCell<&mut dyn Host> = RefCell::new(&mut *host);
        let ctx = Ctx { memo, run, handoff, env: env.clone(), git_bin, git_timeout_ms, clone_timeout_ms, test_timeout_ms, budget_ms, output_cap, default_stopped: false, host: &shared };
        if land {
            local_land(&input, &ctx)
        } else {
            let items: Vec<u64> = input.as_array().into_iter().flatten().map(Node::issue).collect();
            local_enqueue(&items, &ctx).map(Value::Array)
        }
    };
    let line = match outcome {
        Ok(value) => json!({ "value": value }),
        Err(e) => {
            let code = match &e {
                Error::Exec(x) => x.code.map(str::to_string),
                Error::Other(c) => Some(c.clone()),
                _ => None,
            };
            let (kind, message) = match e {
                Error::Integrity(m) => ("Integrity", m),
                Error::Stopped => ("Stopped", "stopped".into()),
                Error::Harness(m) => ("Harness", m),
                Error::Config(m) => ("Config", m),
                Error::Usage(m) => ("Usage", m),
                Error::Exec(x) => ("Error", format!("Command failed\n{}", x.stderr)),
                Error::Other(m) => ("Error", m),
                Error::Thrown(t) => ("Error", t.message),
            };
            json!({ "error": { "kind": kind, "message": message, "code": code } })
        }
    };
    host.write(&line.to_string());
    Ok(0)
}
pub fn adapter_enqueue(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    adapter(false, argv, env, host)
}
pub fn adapter_land(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    adapter(true, argv, env, host)
}

pub fn main_enqueue(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    run_script(Kind::Enqueue, argv, env, host)
}
pub fn main_land(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    run_script(Kind::Land, argv, env, host)
}
pub fn main_reflect(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    run_script(Kind::Reflect, argv, env, host)
}
