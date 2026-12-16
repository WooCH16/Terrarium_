//! operator/push-branch.mjs: 허용된 이슈 브랜치·통합 브랜치를 대상 원격에 올리고 Actions가 연 PR과 CI 결과를 읽는다.
//! 종료 코드: 0 CI 통과, 1 CI 실패, 2 설정·인자·검사 실패(올리지 않음), 4 대상 원격·워크플로 없음, 5 기다림 한도 초과.
use super::merge_adapter::{gh_run, issue_data, state_of};
use crate::jsx::{get, js_str, js_trim, str_or_empty, utf16_prefix};
use crate::policy::PUSH_BRANCH;
use crate::port::exec::Env;
use crate::port::gh_deps::GhDeps;
use crate::port::github_flow::{ci_wait, find_pr, fwd, has_workflow, one_line, poll, read_checks, read_run, target_of, Gh, RemoteGit, WORKFLOW_HANDOFF, WORKFLOW_ISSUE};
use crate::port::host::Host;
use crate::port::merge::*;
use crate::port::sys;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

static INTEG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^integration/h[1-9][0-9]{0,8}$").expect("regex"));
static SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{40}$").expect("regex"));
static HANDOFF_REF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h([1-9][0-9]{0,8})/issue-([1-9][0-9]{0,8})$").expect("regex"));
const GH_TIMEOUT: Duration = Duration::from_secs(60);
const REMOTE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

struct Args {
    branch: String,
    handoff: String,
    issue: Option<u64>,
}
fn parse_args(argv: &[String]) -> Result<Args, Error> {
    if argv.len() != 2 || argv[0] != "--branch" {
        return Err(Error::Usage("사용법: --branch <h<N>/issue-<번호> | integration/h<N>> (다른 인자는 받지 않습니다)".into()));
    }
    let branch = argv[1].clone();
    if !PUSH_BRANCH.is_match(&branch) {
        return Err(Error::Usage("--branch는 h<N>/issue-<번호> 또는 integration/h<N> 모양만 받습니다(main, train/*, 그 밖의 브랜치는 올리지 않습니다).".into()));
    }
    if let Some(handoff) = branch.strip_prefix("integration/") {
        return Ok(Args { handoff: handoff.into(), issue: None, branch });
    }
    let (handoff, rest) = branch.split_once('/').unwrap_or_default();
    let issue = rest.strip_prefix("issue-").and_then(|n| n.parse().ok());
    Ok(Args { handoff: handoff.into(), issue, branch })
}

/// 강제 push 인자는 여기서만: integration/h<N> 한 모양과 40자리 예상 원격 끝일 때만.
pub fn force_push_args(remote: &str, branch: &str, expect: &str) -> Result<Vec<String>, Error> {
    if !INTEG.is_match(branch) {
        return Err(Error::Harness(format!("강제 push는 integration/h<N>만 합니다({}는 거부).", one_line(branch))));
    }
    if !SHA.is_match(expect) {
        return Err(Error::Harness("강제 push에는 예상 원격 끝(40자리 해시)이 있어야 합니다.".into()));
    }
    Ok(vec!["push".into(), "--porcelain".into(), format!("--force-with-lease=refs/heads/{branch}:{expect}"), remote.into(), format!("refs/heads/{branch}:refs/heads/{branch}")])
}

fn rebuild_file(run: &str, handoff: &str) -> String {
    format!("{run}/handoffs/{handoff}/rebuilt.json")
}
fn read_rebuilds(run: &str, handoff: &str) -> Vec<Value> {
    std::fs::read(rebuild_file(run, handoff))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|r| SHA.is_match(&str_or_empty(get(r, "from"))) && SHA.is_match(&str_or_empty(get(r, "to"))))
        .collect()
}
fn write_rebuild(run: &str, handoff: &str, record: Value) -> Result<(), Error> {
    let file = rebuild_file(run, handoff);
    let mut list = read_rebuilds(run, handoff);
    list.push(record);
    std::fs::write(format!("{file}.tmp"), serde_json::to_string_pretty(&list).map_err(|_| Error::Other("Error".into()))?)?;
    std::fs::rename(format!("{file}.tmp"), &file)?;
    Ok(())
}
/// 다시 만든 마지막 결과일 때 강제로 덮어도 되는 원격 끝들.
fn leaseable(run: &str, handoff: &str, sha: &str) -> Vec<String> {
    let records = read_rebuilds(run, handoff);
    if records.last().is_none_or(|r| str_or_empty(get(r, "to")) != sha) {
        return Vec::new();
    }
    records.iter().flat_map(|r| [str_or_empty(get(r, "from")), str_or_empty(get(r, "to"))]).filter(|x| x != sha).collect()
}

struct Plan {
    rebuild: bool,
    keep: Vec<Value>,
    returned: Vec<(u64, String)>,
    held: Vec<(u64, String)>,
    labelled: HashSet<u64>,
    superseded: HashSet<u64>,
}

/// 통합 브랜치에 무엇을 남길지(결정 8-35). Ok(Err(이유))면 아무것도 올리지 않는다.
#[allow(clippy::too_many_arguments)]
fn plan_integration(git: &Git, memo: &str, handoff: &str, integ: &str, sha: &str, fetch: &dyn Fn(u64) -> Result<Value, Error>, allowed_of: &dyn Fn(u64, &str, &Value) -> Option<Value>, login: Option<&str>) -> Result<Result<Plan, String>, Error> {
    let mut tips = Vec::new();
    for t in discover_tips(git, memo, handoff)? {
        if !git.is_ancestor(memo, &t.1, "refs/heads/main")? {
            tips.push(t);
        }
    }
    let mut in_integ = Vec::new();
    for t in &tips {
        if git.is_ancestor(memo, &t.1, sha)? {
            in_integ.push(t.clone());
        }
    }
    if in_integ.is_empty() {
        return Ok(Err(format!("{integ}에 합쳐진 이 하달의 이슈가 없습니다. 아무것도 올리지 않았습니다.")));
    }
    let mut data = HashMap::new();
    for t in &tips {
        data.insert(t.0, fetch(t.0)?);
    }
    let mut allowed: HashMap<u64, Value> = HashMap::new();
    for t in &tips {
        if let Some(a) = allowed_of(t.0, &t.1, &data[&t.0]) {
            allowed.insert(t.0, a);
        }
    }
    let blocked: Vec<u64> = tips.iter().map(|t| t.0).filter(|n| !allowed.contains_key(n)).collect();
    let mut why: HashMap<u64, String> = HashMap::new();
    let mut keep: Vec<Value> = in_integ.iter().filter_map(|t| allowed.get(&t.0).cloned()).collect();
    loop {
        let mut dead: Vec<u64> = blocked.clone();
        dead.extend(in_integ.iter().map(|t| t.0).filter(|n| allowed.contains_key(n) && !keep.iter().any(|a| a.issue() == *n)));
        let dead_tips: Vec<&(u64, String)> = tips.iter().filter(|t| dead.contains(&t.0)).collect();
        let by_dep: HashSet<u64> = exclude_dependents(&keep, &dead).iter().map(Node::issue).collect();
        let mut next = Vec::new();
        for a in &keep {
            if !by_dep.contains(&a.issue()) {
                let d = a.depends().into_iter().find(|d| dead.contains(d)).map(|d| d.to_string()).unwrap_or_else(|| "?".into());
                why.insert(a.issue(), format!("반려된 #{d}에 기댄다(의존 절)"));
                continue;
            }
            let own = str_or_empty(get(a, "sha"));
            let mut inside = None;
            for t in &dead_tips {
                if t.1 != own && git.is_ancestor(memo, &t.1, &own)? {
                    inside = Some(t.0);
                    break;
                }
            }
            match inside {
                Some(n) => {
                    why.insert(a.issue(), format!("반려된 #{n}의 커밋을 품는다"));
                }
                None => next.push(a.clone()),
            }
        }
        if next.len() == keep.len() {
            break;
        }
        keep = next;
    }
    let kept: HashSet<u64> = keep.iter().map(Node::issue).collect();
    let mut returned = Vec::new();
    let mut labelled = HashSet::new();
    // 더 뒤 하달에 같은 이슈의 브랜치가 있으면 재작업 중이다: 라벨·댓글은 건드리지 않는다
    let mine: u64 = handoff[1..].parse().unwrap_or(0);
    let mut later: HashMap<u64, String> = HashMap::new();
    for line in git.run(memo, &["for-each-ref", "--format=%(refname:lstrip=2)", "refs/heads/"])?.split('\n') {
        let Some(m) = HANDOFF_REF.captures(js_trim(line)) else { continue };
        if m[1].parse::<u64>().is_ok_and(|h| h > mine) {
            if let Ok(n) = m[2].parse() {
                later.insert(n, format!("h{}", &m[1]));
            }
        }
    }
    let mut superseded = HashSet::new();
    for t in in_integ.iter().filter(|t| !allowed.contains_key(&t.0)) {
        if let Some(h) = later.get(&t.0) {
            superseded.insert(t.0);
            returned.push((t.0, format!("{h}에서 재작업 중")));
            continue;
        }
        let Some(reason) = rejection_of(&data[&t.0], login) else {
            return Ok(Err(format!("{integ}에 아직 판정 전인 #{}의 커밋이 있습니다. 하달의 이슈가 모두 판정(허용·거부)을 받은 뒤에 부르세요. 아무것도 올리지 않았습니다.", t.0)));
        };
        if reason.starts_with("상태가") {
            labelled.insert(t.0);
        }
        returned.push((t.0, reason));
    }
    let held: Vec<(u64, String)> = in_integ.iter().filter(|t| allowed.contains_key(&t.0) && !kept.contains(&t.0)).map(|t| (t.0, why.get(&t.0).cloned().unwrap_or_else(|| "반려된 이슈에 기댄다".into()))).collect();
    let rebuild = !returned.is_empty() || !held.is_empty();
    if rebuild && keep.is_empty() {
        let shown = |list: &[(u64, String)]| {
            let t = list.iter().map(|x| format!("#{}", x.0)).collect::<Vec<_>>().join(", ");
            if t.is_empty() { "없음".to_string() } else { t }
        };
        return Ok(Err(format!("{integ}에 남길 허용된 이슈가 없습니다(반려: {}, 대기: {}). 하달 PR을 열지 않습니다. 반려된 이슈는 새 하달로 재작업합니다. 아무것도 올리지 않았습니다.", shown(&returned), shown(&held))));
    }
    let (ordered, cyclic) = order_allowed(&keep);
    let all: Vec<Value> = ordered.into_iter().chain(cyclic).collect();
    let keep = order_by_ancestry(git, memo, &all, |a| get(a, "sha").and_then(Value::as_str).map(str::to_string))?;
    Ok(Ok(Plan { rebuild, keep, returned, held, labelled, superseded }))
}

fn listed(items: &[(u64, String)]) -> Value {
    Value::Array(items.iter().map(|(issue, reason)| json!({ "issue": issue, "reason": reason })).collect())
}
fn record(run: &str, handoff: &str, data: Value) {
    let mut entry = json!({ "at": sys::iso_from_ms(sys::now_ms()) });
    for (k, v) in data.as_object().into_iter().flatten() {
        entry[k] = v.clone();
    }
    let _ = std::fs::create_dir_all(format!("{run}/handoffs/{handoff}")).and_then(|()| {
        use std::io::Write;
        std::fs::OpenOptions::new().create(true).append(true).open(format!("{run}/handoffs/{handoff}/ci.jsonl"))?.write_all(format!("{entry}\n").as_bytes())
    });
}

/// 원격 git: 시험의 가짜가 있으면 그것.
fn remote_git(host: &mut dyn Host, rgit: &RemoteGit, cwd: &str, args: &[&str]) -> Result<String, Error> {
    if host.injected("remoteGit") {
        return Ok(str_or_empty(Some(&host.call("remoteGit", json!([cwd, args]))?)));
    }
    Ok(rgit.run(cwd, args)?)
}
fn remote_sha(host: &mut dyn Host, rgit: &RemoteGit, memo: &str, remote: &str, branch: &str) -> Result<Option<String>, Error> {
    let out = remote_git(host, rgit, memo, &["ls-remote", remote, &format!("refs/heads/{branch}")])?;
    let suffix = format!("\trefs/heads/{branch}");
    let line = out.split('\n').map(js_trim).find(|l| l.ends_with(&suffix));
    Ok(line.and_then(|l| l.split('\t').next()).filter(|s| SHA.is_match(s)).map(str::to_string))
}

fn push(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, Error> {
    let Args { branch, handoff, issue } = parse_args(argv)?;
    let (run, config) = read_run(env).map_err(Error::Harness)?;
    if !Path::new(&format!("{run}/handoffs/{handoff}")).exists() {
        return Err(Error::Harness(format!("하달 {handoff} 폴더가 없습니다.")));
    }
    let memo = fwd(&js_str(config.get("targetProject")));
    let repo = js_str(config.get("designatedRepo"));
    let out = |host: &mut dyn Host, o: Value, code: i32| {
        host.write(&o.to_string());
        Ok::<i32, Error>(code)
    };
    let none = |reason: String| json!({ "branch": branch, "ci": "none", "reason": reason });
    let Some((target_repo, remote)) = target_of(&config) else {
        return out(host, none("대상 원격이 없습니다(harness.json의 targetRepo·targetRemote). 로컬 흐름(run-reflect)으로 돌고 끝 보고에 \"CI 없음\"을 적습니다.".into()), 4);
    };
    let gh = Gh::new(env.clone(), GH_TIMEOUT);
    let workflow = if issue.is_some() { WORKFLOW_ISSUE } else { WORKFLOW_HANDOFF };
    if !has_workflow(&gh, &target_repo, workflow) {
        return out(host, none(format!("대상 저장소 main에 {workflow}가 없습니다. 로컬 흐름(run-reflect)으로 돌고 끝 보고에 \"CI 없음\"을 적습니다. 워크플로는 setup --add-workflows로 PR 하나로 넣습니다.")), 4);
    }

    // 1. 로컬 브랜치와 허용 판정(믿는 git으로 읽는다)
    let git = Git::open(&super::process_env(), None, None);
    let integ = format!("integration/{handoff}");
    let sha_of = |b: &str| git.run(&memo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{b}^{{commit}}")]).ok().filter(|s| !s.is_empty());
    let Some(mut sha) = sha_of(&branch) else { return Err(Error::Harness(format!("대상 프로젝트에 {branch} 브랜치가 없습니다."))) };
    let gh_call = |args: &[&str]| gh_run(env, GH_TIMEOUT.as_millis() as u64, args);
    let fetch = |n: u64| issue_data(&gh_call, &repo, n, None);
    let login = config.get("reviewerLogin").and_then(Value::as_str).map(str::to_string);
    let allowed_of = |n: u64, tip: &str, data: &Value| {
        let mut issue = data.clone();
        issue["number"] = json!(n);
        let mut a = collect_allowed(&[issue], login.as_deref());
        (a.len() == 1 && str_or_empty(get(&a[0], "sha")) == tip).then(|| a.remove(0))
    };
    let mut deps: Option<GhDeps> = None;
    let mut set_state = |n: u64, state: &str| deps.get_or_insert_with(|| GhDeps::with_timeout(&repo, env.clone(), GH_TIMEOUT)).set_state(n, state).map_err(Error::Other);
    let comment = |n: u64, text: &str| gh_call(&["issue", "comment", &n.to_string(), "--repo", &repo, "--body", text]).map(|_| ());

    let issues: Vec<u64>;
    let mut rebuilt = Value::Null;
    match issue {
        Some(issue) => {
            if allowed_of(issue, &sha, &fetch(issue)?).is_none() {
                return Err(Error::Harness(format!("#{issue}에 이 브랜치 끝({})을 허용한 리뷰어 판정이 없습니다. 허용 뒤에만 올립니다. 아무것도 올리지 않았습니다.", utf16_prefix(&sha, 12))));
            }
            issues = vec![issue];
        }
        None => {
            let plan = plan_integration(&git, &memo, &handoff, &integ, &sha, &fetch, &allowed_of, login.as_deref())?.map_err(Error::Harness)?;
            if plan.rebuild {
                // 허용된 이슈만으로 다시 만든다. 충돌하면 아무것도 바꾸지 않는다
                let start = git.run(&memo, &["merge-base", "refs/heads/main", &sha])?;
                let mut built = Vec::new();
                let mut tip = start.clone();
                for a in &plan.keep {
                    let own = str_or_empty(get(a, "sha"));
                    if git.is_ancestor(&memo, &own, &tip)? {
                        continue;
                    }
                    let Some(m) = build_merge(&git, &memo, &tip, &own, &format!("통합: 이슈 #{}", a.issue()))? else {
                        return Err(Error::Harness(format!("{integ}를 허용된 이슈만으로 다시 만들다가 #{}에서 충돌했습니다. 아무것도 바꾸거나 올리지 않았습니다.", a.issue())));
                    };
                    tip.clone_from(&m.commit);
                    built.push(m);
                }
                verify_chain(&git, &memo, &start, &built)?;
                let kept: Vec<u64> = plan.keep.iter().map(Node::issue).collect();
                rebuilt = json!({ "from": sha, "to": tip, "kept": kept, "returned": listed(&plan.returned), "held": listed(&plan.held) });
                // 기록을 먼저 남기고 브랜치를 옮긴다
                let mut entry = json!({ "at": sys::iso_from_ms(sys::now_ms()), "start": start });
                for (k, v) in rebuilt.as_object().into_iter().flatten() {
                    entry[k] = v.clone();
                }
                if let Err(e) = write_rebuild(&run, &handoff, entry) {
                    let why = match e {
                        Error::Other(code) => code,
                        _ => String::new(),
                    };
                    return Err(Error::Harness(format!("다시 만든 기록(handoffs/{handoff}/rebuilt.json)을 쓰지 못해 {integ}를 옮기지 않았습니다: {}", one_line(&why))));
                }
                replace_integration(&git, &memo, &integ, &tip, &sha)?;
                let shown = kept.iter().map(|n| format!("#{n}")).collect::<Vec<_>>().join(", ");
                let note = |why: &str| format!("## 통합 브랜치 다시 만듦 (결정 8-35)\n\n- 하달: {handoff}\n- {integ}: {sha} → {tip} (남긴 이슈: {shown})\n- 이 이슈: {why}\n");
                for (n, reason) in &plan.returned {
                    if plan.superseded.contains(n) {
                        continue;
                    }
                    if !plan.labelled.contains(n) {
                        set_state(*n, "미완료")?;
                    }
                    let done = reason.contains("거부목록") || reason.contains("막힘");
                    let why = if done { format!("{reason}. 이번 하달 PR에서 뺐다. 다시 하달하지 않고 끝 보고의 결정할 것에서 정한다.") } else { format!("반려({reason}). 이번 하달 PR에서 뺐다. 재작업은 새 하달로(재작업 한도에 센다).") };
                    comment(*n, &note(&why))?;
                }
                for (n, reason) in &plan.held {
                    set_state(*n, "대기")?;
                    comment(*n, &note(&format!("허용됐지만 {reason}. 이번 하달 PR에서 빼고 반려된 이슈와 함께 새 하달로 다시 한다.")))?;
                }
                sha = tip;
            } else if let Some(last) = read_rebuilds(&run, &handoff).last().filter(|r| str_or_empty(get(r, "to")) == sha) {
                let or_empty = |k: &str| get(last, k).filter(|v| !v.is_null()).cloned().unwrap_or_else(|| json!([]));
                rebuilt = json!({ "from": get(last, "from"), "to": get(last, "to"), "kept": or_empty("kept"), "returned": or_empty("returned"), "held": or_empty("held") });
            }
            let mut stray: Vec<String> = ["rev-list", "--no-merges", &sha, "^refs/heads/main"].iter().map(|s| s.to_string()).collect();
            stray.extend(plan.keep.iter().map(|a| format!("^{}", str_or_empty(get(a, "sha")))));
            let stray: Vec<&str> = stray.iter().map(String::as_str).collect();
            if !js_trim(&git.run(&memo, &stray)?).is_empty() {
                return Err(Error::Harness(format!("{integ}에 이슈 브랜치 밖의 커밋(병합 커밋이 아닌 것)이 있습니다. 아무것도 올리지 않았습니다.")));
            }
            let mut listed: Vec<u64> = plan.keep.iter().map(Node::issue).collect();
            listed.sort_unstable();
            issues = listed;
        }
    }

    // 2. 올리기. 이슈 PR의 대상(통합 브랜치)이 원격에 없으면 시작점을 먼저 올린다
    let rgit = RemoteGit::new(env.clone(), REMOTE_TIMEOUT);
    let remote_integ = remote_sha(host, &rgit, &memo, &remote, &integ)?;
    if issue.is_some() {
        match &remote_integ {
            Some(tip) if git.is_ancestor(&memo, &sha, tip)? => {
                return out(host, json!({ "branch": branch, "sha": sha, "pushed": "skipped", "pr": Value::Null, "ci": "skipped", "issues": issues, "rebuilt": rebuilt, "reason": format!("원격 {integ}에 이미 들어 있어 이슈 PR이 열리지 않습니다. 하달 PR의 CI를 보세요.") }), 0);
            }
            None => {
                let local = sha_of(&integ);
                let start = git.run(&memo, &["merge-base", "refs/heads/main", local.as_deref().unwrap_or(&sha)])?;
                remote_git(host, &rgit, &memo, &["push", "--porcelain", &remote, &format!("{start}:refs/heads/{integ}")])?;
            }
            _ => {}
        }
    }
    let before = remote_sha(host, &rgit, &memo, &remote, &branch)?;
    // 원격 끝이 다시 만들기 전의 끝일 때만 그 끝을 예상값으로 강제 push한다
    let lease = before.clone().filter(|b| issue.is_none() && *b != sha && leaseable(&run, &handoff, &sha).contains(b));
    let same = before.as_deref() == Some(sha.as_str());
    if !same {
        let args = match &lease {
            Some(expect) => force_push_args(&remote, &branch, expect)?,
            None => vec!["push".into(), "--porcelain".into(), remote.clone(), format!("refs/heads/{branch}:refs/heads/{branch}")],
        };
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        if let Err(e) = remote_git(host, &rgit, &memo, &args) {
            let why = match e {
                Error::Exec(e) => e.stderr,
                Error::Thrown(e) => e.message,
                _ => String::new(),
            };
            let (a, b) = if lease.is_some() { ("원격 끝이 예상과 달라졌거나", "강제 push는 예상한 옛 끝일 때만 합니다") } else { ("빨리감기가 아니거나", "강제로 올리지 않습니다") };
            return Err(Error::Harness(format!("원격에 {branch}를 올리지 못했습니다({a} 권한·네트워크 문제). {b}: {}", utf16_prefix(&one_line(&why), 160))));
        }
    }
    let pushed = if same { "already" } else if lease.is_some() { "forced" } else { "pushed" };

    // 3. Actions가 연 PR과 CI 결과를 기다려 읽는다(읽기만)
    let base = if issue.is_some() { integ.as_str() } else { "main" };
    let (wait, interval) = ci_wait(env);
    let unexpected = |m: String| Error::Other(m);
    let pr = poll(|| find_pr(&gh, &target_repo, &branch, base, Some(&sha), "all"), wait, interval).map_err(unexpected)?;
    let Some(pr) = pr else {
        record(&run, &handoff, json!({ "branch": branch, "sha": sha, "ci": "timeout", "pr": Value::Null }));
        return out(host, json!({ "branch": branch, "sha": sha, "pushed": pushed, "pr": Value::Null, "ci": "timeout", "issues": issues, "rebuilt": rebuilt, "reason": format!("기다림 한도 안에 {branch} → {base} PR이 열리지 않았습니다. 대상 저장소의 Actions 실행과 설정(PR 만들기 허용)을 확인하세요.") }), 5);
    };
    let number = pr.get("number").and_then(Value::as_u64).unwrap_or(0);
    let checks = poll(|| read_checks(&gh, &target_repo, number).map(|r| (r["state"] != "pending").then_some(r)), wait, interval).map_err(unexpected)?;
    let url = js_str(pr.get("url"));
    let Some(result) = checks else {
        record(&run, &handoff, json!({ "branch": branch, "sha": sha, "ci": "timeout", "pr": url }));
        return out(host, json!({ "branch": branch, "sha": sha, "pushed": pushed, "pr": pr, "ci": "timeout", "issues": issues, "rebuilt": rebuilt, "reason": "기다림 한도 안에 CI가 끝나지 않았습니다. 같은 명령을 다시 부르면 이어서 읽습니다(다시 올리지 않습니다)." }), 5);
    };
    let failed: Vec<String> = result["checks"].as_array().into_iter().flatten().filter(|c| c["bucket"] == "fail" || c["bucket"] == "cancel").map(|c| js_str(c.get("name"))).collect();
    let state = js_str(result.get("state"));
    record(&run, &handoff, json!({ "branch": branch, "sha": sha, "ci": state, "pr": url, "failed": failed }));
    if state == "fail" {
        // 관련 이슈를 미완료로 두고 CI 결과를 댓글로 남긴다
        let names = failed.join(", ");
        let names = if names.is_empty() { "(이름 없음)" } else { &names };
        let body = format!("## CI 결과: 실패\n\n- 브랜치: {branch} ({sha})\n- PR: {url}\n- 실패한 검사: {names}\n- 처리: 재작업(새 하달). 재작업 한도에 센다.\n");
        for &n in &issues {
            set_state(n, "미완료")?;
            comment(n, &body)?;
        }
    }
    let code = i32::from(state != "pass");
    out(host, json!({ "branch": branch, "sha": sha, "pushed": pushed, "pr": pr, "ci": state, "checks": result["checks"], "failed": failed, "issues": issues, "rebuilt": rebuilt }), code)
}

/// push-branch·run-train의 오류 문구.
pub fn explain(error: Error, after: &str) -> String {
    match error {
        Error::Usage(m) => format!("인자 오류: {m}"),
        Error::Harness(m) | Error::Config(m) => m,
        Error::Integrity(m) => format!("무결성 검사 실패: {m}"),
        e if e.timed_out() => format!("외부 명령(git 또는 gh)이 제한 시간을 넘겨 중단했습니다.{after}"),
        Error::Exec(e) => format!("예기치 못한 오류({}): {}", e.code.unwrap_or("Error"), utf16_prefix(&one_line(&format!("Command failed\n{}", e.stderr)), 160)),
        Error::Other(m) => format!("예기치 못한 오류(Error): {}", utf16_prefix(&one_line(&m), 160)),
        Error::Thrown(e) => format!("예기치 못한 오류({}): {}", e.name, utf16_prefix(&one_line(&e.message), 160)),
        Error::Stopped => "예기치 못한 오류(Error): stopped".into(),
    }
}

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let _ = state_of;
    Ok(push(argv, env, host).unwrap_or_else(|e| {
        host.write_err(&format!("오류: {}", one_line(&explain(e, ""))));
        2
    }))
}
