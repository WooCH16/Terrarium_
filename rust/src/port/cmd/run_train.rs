//! operator/run-train.mjs: 머지 트레인 시작. main에 쓰는 것은 Actions뿐이고, 이 명령은 로컬 main을 따라가기만 한다.
//! 종료 코드: 0 통과 또는 로컬 흐름 정상, 1 트레인 실패 또는 로컬 흐름의 막힘, 2 설정·인자·순서 실패, 5 기다림 한도 초과.
use super::merge_adapter::{gh_run, issue_data, run_script, Kind};
use super::push_branch::explain;
use crate::jsx::{get, js_str, str_or_empty, utf16_prefix};
use crate::policy::TRAIN_HANDOFFS;
use crate::port::exec::Env;
use crate::port::gh_deps::GhDeps;
use crate::port::github_flow::{find_pr, fwd, has_workflow, one_line, poll, read_run, target_of, train_wait, Gh, RemoteGit, WORKFLOW_TRAIN};
use crate::port::host::Host;
use crate::port::launch::{cleanup_handoff, default_git};
use crate::port::merge::*;
use crate::port::sys;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

static HANDOFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h[1-9][0-9]{0,8}$").expect("regex"));
static TRAIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^train/[0-9]{8}-[0-9]{1,9}$").expect("regex"));
static SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{40}$").expect("regex"));
static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").expect("regex"));
const MARK: &str = "HARNESS_TRAIN_RESULT {";
const TAIL_LINES: usize = 30;
const TAIL_WIDTH: usize = 200;
const GH_TIMEOUT: Duration = Duration::from_secs(60);

fn parse_args(argv: &[String]) -> Result<Vec<String>, Error> {
    let usage = |m: &str| Err(Error::Usage(m.into()));
    if argv.len() != 2 || argv[0] != "--handoffs" {
        return usage("사용법: --handoffs h<N>[,h<M>...] (쌓을 순서, 다른 인자는 받지 않습니다)");
    }
    if !TRAIN_HANDOFFS.is_match(&argv[1]) {
        return usage("--handoffs는 쉼표로 이은 h<번호>(10개까지)여야 합니다(예: h24,h25).");
    }
    let handoffs: Vec<String> = argv[1].split(',').map(str::to_string).collect();
    if handoffs.iter().collect::<HashSet<_>>().len() != handoffs.len() {
        return usage("--handoffs에 같은 하달이 두 번 있습니다.");
    }
    Ok(handoffs)
}

/// 결과 줄의 failure 칸. 모양이 틀리면 null.
fn parse_failure(f: Option<&Value>, handoffs: &[String]) -> Value {
    let Some(f) = f.filter(|f| f.is_object()) else { return Value::Null };
    let stage = f.get("stage").and_then(Value::as_str).filter(|s| ["fetch", "merge", "install", "test", "push"].contains(s));
    let handoff = f.get("handoff").and_then(Value::as_str).filter(|h| handoffs.iter().any(|x| x == h));
    let all: Vec<String> = f
        .get("tail")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|l| utf16_prefix(&one_line(&ANSI.replace_all(l, "")), TAIL_WIDTH))
        .filter(|l| !l.is_empty())
        .collect();
    let tail = &all[all.len().saturating_sub(TAIL_LINES)..];
    if stage.is_none() && tail.is_empty() {
        return Value::Null;
    }
    json!({ "stage": stage, "handoff": handoff, "tail": tail })
}

/// 트레인 워크플로가 실행 기록에 찍은 마지막 결과 줄. 모양이 틀리면 None.
fn parse_train_result(log: &str, handoffs: &[String]) -> Option<Value> {
    let last = log.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).rfind(|l| l.contains(MARK))?;
    let r: Value = serde_json::from_str(&last[last.find(MARK)? + MARK.len() - 1..]).ok()?;
    let known = |v: &Value| v.as_str().is_some_and(|x| HANDOFF.is_match(x) && handoffs.iter().any(|h| h == x));
    let field = |k: &str| r.get(k).filter(|v| !v.is_null());
    let list = |k: &str| match field(k) {
        None => Some(json!([])),
        Some(v) => v.as_array().is_some_and(|a| a.iter().all(known)).then(|| v.clone()),
    };
    let result = r.get("result").and_then(Value::as_str).filter(|s| *s == "merged" || *s == "failed")?;
    let merged = list("merged")?;
    let prefix = list("passingPrefix")?;
    if field("failedHandoff").is_some_and(|v| !known(v)) {
        return None;
    }
    let train = r.get("train").and_then(Value::as_str).filter(|t| TRAIN.is_match(t))?;
    if field("mainAfter").is_some_and(|v| !v.as_str().is_some_and(|s| SHA.is_match(s))) {
        return None;
    }
    Some(json!({ "result": result, "train": train, "merged": merged, "failedHandoff": field("failedHandoff"), "passingPrefix": prefix, "mainAfter": field("mainAfter"), "failure": parse_failure(r.get("failure"), handoffs) }))
}

fn stage_text(stage: &str) -> &'static str {
    match stage {
        "fetch" => "통합 브랜치 읽기",
        "merge" => "쌓기(병합 충돌)",
        "install" => "의존성 설치",
        "test" => "시험 명령",
        _ => "main에 올리기",
    }
}

/// 트레인 통과 뒤 원격 정리를 직접 읽는다.
fn read_remote_cleanup(gh: &Gh, rgit: &RemoteGit, memo: &str, repo: &str, remote: &str, train: &str, branches: &[(String, Vec<String>)]) -> Value {
    let read = || -> Result<Value, String> {
        let out = rgit.run(memo, &["ls-remote", "--heads", remote]).map_err(|e| format!("Command failed\n{}", e.stderr))?;
        let heads: Vec<String> = out.split('\n').filter_map(|l| l.split_whitespace().nth(1)).map(|r| r.strip_prefix("refs/heads/").unwrap_or(r).to_string()).collect();
        let mut handoffs = Map::new();
        let mut left: Vec<String> = Vec::new();
        for (h, list) in branches {
            let integ = format!("integration/{h}");
            let branches_left: Vec<String> = heads.iter().filter(|b| **b == integ || b.starts_with(&format!("{h}/issue-"))).cloned().collect();
            let mut open = Vec::new();
            if let Some(p) = find_pr(gh, repo, &integ, "main", None, "open")? {
                open.push(js_str(p.get("url")));
            }
            for b in list {
                if let Some(p) = find_pr(gh, repo, b, &integ, None, "open")? {
                    open.push(js_str(p.get("url")));
                }
            }
            left.extend(branches_left.iter().cloned().chain(open.iter().cloned()));
            handoffs.insert(h.clone(), json!({ "branchesLeft": branches_left, "openPrs": open }));
        }
        let train_left = heads.iter().any(|h| h == train);
        if train_left {
            left.push(train.into());
        }
        let state = if left.is_empty() { "정리됨".to_string() } else { format!("남음: {}", left.join(", ")) };
        Ok(json!({ "state": state, "trainBranch": if train_left { "남음" } else { "지움" }, "handoffs": handoffs }))
    };
    read().unwrap_or_else(|e| json!({ "state": format!("확인 못 함({})", utf16_prefix(&one_line(&e), 120)), "trainBranch": Value::Null, "handoffs": {} }))
}

/// 로컬 흐름에서 run-reflect의 출력 줄을 모은다.
#[derive(Default)]
struct Collect {
    lines: Vec<String>,
    errors: Vec<String>,
}
impl Host for Collect {
    fn out(&mut self, line: &str) {
        self.lines.extend(line.split('\n').filter(|l| !l.is_empty()).map(str::to_string));
    }
    fn err(&mut self, line: &str) {
        self.errors.push(line.to_string());
    }
}

/// 원격·워크플로가 없는 대상: run-reflect를 순서대로. 앞 하달이 실패(2)하면 뒤 하달은 하지 않는다.
fn local_flow(handoffs: &[String], env: &Env, reason: &str, host: &mut dyn Host) -> Result<i32, Error> {
    let mut results = Vec::new();
    let mut worst = 0;
    for h in handoffs {
        let mut collected = Collect::default();
        let argv = ["--handoff".to_string(), h.clone()];
        let code = run_script(Kind::Reflect, &argv, env, &mut collected).map_err(Error::Other)?;
        let errors: Vec<String> = collected.errors.iter().map(|l| one_line(l)).collect();
        results.push(json!({ "handoff": h, "code": code, "lines": collected.lines, "errors": errors }));
        worst = worst.max(if code == 3 { 1 } else { code });
        if code == 2 {
            break;
        }
    }
    host.write(&json!({ "ci": "none", "flow": "local", "reason": reason, "handoffs": results }).to_string());
    Ok(if worst >= 2 { 2 } else { worst })
}

fn train(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, Error> {
    let handoffs = parse_args(argv)?;
    let (run, config) = read_run(env).map_err(Error::Harness)?;
    for h in &handoffs {
        if !Path::new(&format!("{run}/handoffs/{h}")).exists() {
            return Err(Error::Harness(format!("하달 {h} 폴더가 없습니다.")));
        }
    }
    let memo = fwd(&js_str(config.get("targetProject")));
    let designated = js_str(config.get("designatedRepo"));
    let gh = Gh::new(env.clone(), GH_TIMEOUT);
    let Some((repo, remote)) = target_of(&config) else { return local_flow(&handoffs, env, "대상 원격이 없어 로컬 흐름(run-reflect)으로 반영했습니다. CI 없음.", host) };
    if !has_workflow(&gh, &repo, WORKFLOW_TRAIN) {
        return local_flow(&handoffs, env, &format!("대상 저장소 main에 {WORKFLOW_TRAIN}가 없어 로컬 흐름(run-reflect)으로 반영했습니다. CI 없음."), host);
    }

    // 1. 반영 순서. 앞에 쌓이는 하달은 먼저 들어가는 것으로 본다
    let git = Git::open(&super::process_env(), None, None);
    let mut ahead = HashSet::new();
    let mut integ_sha = Vec::new();
    for h in &handoffs {
        let tips = discover_tips(&git, &memo, h)?;
        if tips.is_empty() {
            return Err(Error::Harness(format!("{h}의 이슈 브랜치가 없습니다. 아무것도 시작하지 않았습니다.")));
        }
        if let Some(problem) = base_order_problem(&git, &memo, &run, h, &tips, &ahead)? {
            return Err(Error::Harness(problem.replacen("반영하세요", "트레인 앞에 두거나 먼저 반영하세요", 1).replacen("합치지 않았습니다", "시작하지 않았습니다", 1)));
        }
        ahead.insert(h.clone());
        let sha = git.run(&memo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/integration/{h}^{{commit}}")]).ok().filter(|s| !s.is_empty());
        let Some(sha) = sha else { return Err(Error::Harness(format!("{h}의 통합 브랜치가 없습니다. 아무것도 시작하지 않았습니다."))) };
        integ_sha.push(sha);
    }
    // 2. 하달 PR이 열려 있고 머리 커밋이 로컬 통합 브랜치와 같아야 한다
    let mut prs = Map::new();
    for (h, sha) in handoffs.iter().zip(&integ_sha) {
        let pr = find_pr(&gh, &repo, &format!("integration/{h}"), "main", Some(sha), "open").map_err(Error::Other)?;
        let Some(pr) = pr else {
            return Err(Error::Harness(format!("{h}의 열린 하달 PR(integration/{h} → main, 머리 커밋 {})이 없습니다. push-branch --branch integration/{h}를 먼저 부르세요. 아무것도 시작하지 않았습니다.", utf16_prefix(sha, 12))));
        };
        prs.insert(h.clone(), pr.get("url").cloned().unwrap_or(Value::Null));
    }

    // 3. 트레인 시작(쓰기 gh 호출은 이것 하나) → 실행 찾기 → 기다림 → 결과 줄
    let request = unique()[..12].to_string();
    let call = |args: &[&str]| gh_run(env, GH_TIMEOUT.as_millis() as u64, args);
    call(&["workflow", "run", WORKFLOW_TRAIN, "--repo", &repo, "--ref", "main", "-f", &format!("handoffs={}", handoffs.join(",")), "-f", &format!("request={request}")])?;
    let (wait, interval) = train_wait(env);
    let parsed = |out: String| serde_json::from_str::<Value>(if out.is_empty() { "[]" } else { &out }).map_err(|_| Error::Other("SyntaxError".into()));
    let found = poll(
        || -> Result<Option<Value>, Error> {
            let list = parsed(call(&["run", "list", "--repo", &repo, "--workflow", WORKFLOW_TRAIN, "--limit", "20", "--json", "databaseId,displayTitle,status,conclusion,url"])?)?;
            Ok(list.as_array().and_then(|a| a.iter().find(|r| str_or_empty(get(r, "displayTitle")).contains(&request)).cloned()))
        },
        wait,
        interval,
    )?;
    let Some(found) = found else {
        host.write(&json!({ "ci": "timeout", "handoffs": handoffs, "request": request, "reason": "기다림 한도 안에 트레인 실행을 찾지 못했습니다. 대상 저장소의 Actions 탭을 확인하세요. main은 이 스크립트가 바꾸지 않았습니다." }).to_string());
        return Ok(5);
    };
    let id = js_str(found.get("databaseId"));
    let done = poll(
        || -> Result<Option<Value>, Error> {
            let v = parsed(call(&["run", "view", &id, "--repo", &repo, "--json", "status,conclusion,url"])?)?;
            Ok((v.get("status").and_then(Value::as_str) == Some("completed")).then_some(v))
        },
        wait,
        interval,
    )?;
    let Some(done) = done else {
        host.write(&json!({ "ci": "timeout", "handoffs": handoffs, "runUrl": found.get("url"), "reason": "기다림 한도 안에 트레인이 끝나지 않았습니다. 끝난 뒤 결과는 대상 저장소의 실행 요약에 있습니다." }).to_string());
        return Ok(5);
    };
    let run_url = done.get("url").filter(|v| !v.is_null()).or_else(|| found.get("url")).filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default();
    let log = call(&["run", "view", &id, "--repo", &repo, "--log"])?;
    let Some(result) = parse_train_result(&log, &handoffs) else {
        let conclusion = done.get("conclusion").filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_else(|| "?".into());
        return Err(Error::Harness(format!("트레인 실행({})이 결과 줄을 남기지 않았습니다(결론: {}). 대상 저장소의 실행 요약을 확인하세요.", one_line(&run_url), one_line(&conclusion))));
    };
    let train = js_str(result.get("train"));
    let merged: Vec<String> = result["merged"].as_array().into_iter().flatten().map(|v| js_str(Some(v))).collect();
    if result["result"] == "failed" {
        let f = &result["failure"];
        let cause = match f.get("stage").and_then(Value::as_str) {
            Some(stage) => {
                let at = f.get("handoff").and_then(Value::as_str).map(|h| format!("({h})")).unwrap_or_default();
                format!(" 실패 단계: {}{at}.", stage_text(stage))
            }
            None => " 실패 원인은 결과 줄에 없다(옛 워크플로면 failure 칸이 없다. 실행 요약을 본다).".into(),
        };
        let failed = result["failedHandoff"].as_str().unwrap_or("찾지 못함");
        let prefix: Vec<String> = result["passingPrefix"].as_array().into_iter().flatten().map(|v| js_str(Some(v))).collect();
        let prefix = if prefix.is_empty() { "없음".to_string() } else { prefix.join(", ") };
        host.write(&json!({ "ci": "fail", "train": train, "runUrl": run_url, "handoffs": handoffs, "failedHandoff": result["failedHandoff"], "passingPrefix": result["passingPrefix"], "main": "그대로", "prs": prs, "failure": f,
            "reason": format!("트레인 CI 실패. main은 그대로다. 실패 하달: {failed}.{cause} 통과한 앞부분({prefix})만 머지할지는 사용자에게 묻는다(스스로 부분 머지하지 않는다).") }).to_string());
        return Ok(1);
    }

    // 4. 통과: 로컬 main을 원격 main으로 빨리감기만, 반영됨 표시, train.json 기록
    let rgit = RemoteGit::new(env.clone(), Duration::from_secs(5 * 60));
    let mut new_main: Option<String> = None;
    let follow = |new_main: &mut Option<String>| -> Result<String, String> {
        let remote_err = |e: crate::port::exec::ExecError| format!("Command failed\n{}", e.stderr);
        rgit.run(&memo, &["fetch", "--no-tags", &remote, "refs/heads/main"]).map_err(remote_err)?;
        let new = rgit.run(&memo, &["rev-parse", "FETCH_HEAD"]).map_err(remote_err)?;
        *new_main = Some(new.clone());
        let show = |e: Error| explain(e, "");
        let old = git.run(&memo, &["rev-parse", "--verify", "refs/heads/main"]).map_err(show)?;
        if result["mainAfter"].as_str().is_some_and(|m| m != new) {
            return Ok("그대로(원격 main이 트레인 결과와 다름)".into());
        }
        if new == old {
            return Ok("같음".into());
        }
        if git.is_ancestor(&memo, &old, &new).map_err(show)? {
            advance_branch(&git, &memo, "main", &new, Some(&old), true).map_err(show)?;
            return Ok("따라감".into());
        }
        Ok("그대로(로컬 main이 원격 main의 조상이 아님)".into())
    };
    let local_main = follow(&mut new_main).unwrap_or_else(|e| format!("그대로(원격 main을 읽지 못함: {})", utf16_prefix(&one_line(&e), 80)));
    let login = config.get("reviewerLogin").and_then(Value::as_str);
    let mut deps: Option<GhDeps> = None;
    let mut rows = Vec::new();
    let main_now = git.run(&memo, &["rev-parse", "--verify", "refs/heads/main"]).ok();
    for h in &merged {
        let mut landed = Vec::new();
        for (n, sha) in discover_tips(&git, &memo, h)? {
            let data = issue_data(&call, &designated, n, None)?;
            let mut issue = data.clone();
            issue["number"] = json!(n);
            let a = collect_allowed(&[issue], login);
            let on_main = a.len() == 1
                && str_or_empty(get(&a[0], "sha")) == sha
                && match &main_now {
                    Some(m) => git.is_ancestor(&memo, &sha, m)?,
                    None => false,
                };
            if on_main {
                deps.get_or_insert_with(|| GhDeps::with_timeout(&designated, env.clone(), GH_TIMEOUT)).set_state(n, "반영됨").map_err(Error::Other)?;
                landed.push(json!({ "issue": n, "sha": sha }));
            }
            let url = data.get("url").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("https://github.com/{designated}/issues/{n}"));
            rows.push(json!({ "number": n, "state": if on_main { "반영됨" } else { "보류" }, "url": url }));
        }
        let file = format!("{run}/handoffs/{h}/train.json");
        let record = json!({ "train": train, "runUrl": run_url, "at": sys::iso_from_ms(sys::now_ms()), "issues": landed });
        if let Ok(text) = serde_json::to_string_pretty(&record) {
            let _ = std::fs::write(format!("{file}.tmp"), text).and_then(|()| std::fs::rename(format!("{file}.tmp"), &file));
        }
    }
    // 원격 정리 읽기에 쓸 이슈 브랜치 이름은 로컬 정리 전에 모은다
    let mut branches = Vec::new();
    for h in &merged {
        branches.push((h.clone(), discover_tips(&git, &memo, h)?.into_iter().map(|t| format!("{h}/issue-{}", t.0)).collect()));
    }
    // 5. 로컬 정리: 로컬 main이 트레인 결과를 품을 때만
    let mut cleanup = Map::new();
    for h in &merged {
        let what = if local_main != "같음" && local_main != "따라감" {
            format!("그대로(로컬 main: {local_main})")
        } else {
            match cleanup_handoff(h, &run, &memo, &default_git) {
                Ok(()) => "정리함".into(),
                Err(e) => format!("그대로({})", utf16_prefix(&one_line(&e), 120)),
            }
        };
        cleanup.insert(h.clone(), json!(what));
    }
    // 6. 원격 정리 읽기
    let remote_cleanup = read_remote_cleanup(&gh, &rgit, &memo, &repo, &remote, &train, &branches);
    host.write(&json!({ "ci": "pass", "train": train, "runUrl": run_url, "handoffs": handoffs, "merged": merged, "mainAfter": new_main, "localMain": local_main, "rows": rows, "cleanup": cleanup, "remoteCleanup": remote_cleanup }).to_string());
    Ok(0)
}

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    Ok(train(argv, env, host).unwrap_or_else(|e| {
        host.write_err(&format!("오류: {}", one_line(&explain(e, " main은 이 스크립트가 바꾸지 않았습니다."))));
        2
    }))
}
