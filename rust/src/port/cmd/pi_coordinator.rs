//! pi-coordinator: 실행 폴더에서 코디네이터를 Pi로 띄운다(ADR 0024). 앱의 터미널과, 앱 없이 쓰는 사람이 같은 명령을 부른다.
//!   terrarium-harness pi-coordinator [--status <파일>] [Pi에 그대로 넘길 인자…]
//! 모델은 실행 폴더의 models.local.json에서 읽는다. 화면과 글쇠는 Pi가 이 콘솔을 그대로 쓴다.
use crate::jsx::js_str;
use crate::port::config::load_operator_config;
use crate::port::exec::{node_bin, Env};
use crate::port::launch::{fwd, pi_keys, pi_program, PI_FLAGS, PI_TOOLS};
use crate::port::models;
use serde_json::{json, Value};
use std::process::Command;

const NOTE: &str = "이 세션의 도구는 지침과 이름이 다르다. 이렇게 읽는다: Bash → bash(timeout은 초), Read → read, Grep → grep, Glob → find(이름으로 찾기)·ls(폴더 안 보기), Write → write, Edit → edit, Agent 도구의 subagent_type: advisor → advisor 도구(description, prompt), Bash의 run_in_background: true → background 도구. Skill 도구는 없다: 목록에 적힌 SKILL.md를 read로 읽고 그대로 따른다. read·grep·find·ls는 실행 폴더, 대상 프로젝트, 하네스 폴더 안의 경로를 꼭 적는다. CronCreate가 없어 이슈 loop는 걸 수 없다: 사용자가 원하면 Claude 코디네이터에서만 된다고 알린다. 사용자에게는 사용자가 쓴 언어로 답한다.";

/// 이 실행 폴더의 코디네이터를 Pi로 띄울 수 없는 까닭. 공개 표시가 필요한 회사는 코디네이터가 볼 것을 가를 수 없어 받지 않는다.
pub fn refusal(run: &str, harness: &str, id: &str) -> Result<Option<String>, String> {
    let Some(company) = models::pi_upper_company(id) else { return Ok(Some(format!("코디네이터로 쓸 수 없는 모델입니다: {id}"))) };
    let cfg = load_operator_config(&format!("{harness}/operator/operator.config.json"), Some(run))?;
    let public_only = cfg.pointer(&format!("/runners/{company}/publicOnly")).and_then(Value::as_bool) == Some(true);
    Ok(public_only.then(|| format!("{id}는 공개해도 되는 일에만 쓰기로 되어 있어 코디네이터로 쓸 수 없습니다. 코디네이터는 대화와 이슈, 대상 프로젝트를 모두 봅니다. 그래도 쓰려면 실행 폴더의 operator.local.json에 {{\"runners\":{{\"{company}\":{{\"publicOnly\":false}}}}}}를 적으세요.")))
}

fn launch(argv: &[String], env: &Env) -> Result<i32, String> {
    let run = super::run_dir(env);
    let config = super::read_json(&format!("{run}/harness.json")).map_err(|e| format!("실행 폴더가 아닙니다({run}): {e}"))?;
    let harness = fwd(&js_str(config.get("harnessDir")));
    let id = models::role_model(&run, "coordinator")?.filter(|id| !models::is_claude_id(id)).ok_or("이 실행 폴더의 코디네이터는 Claude입니다. claude로 여세요.")?;
    if let Some(why) = refusal(&run, &harness, &id)? {
        return Err(why);
    }
    let company = models::pi_upper_company(&id).unwrap_or_default();
    let (bin, pre) = pi_program(env)?;
    let (mut set, unset) = pi_keys(company, &id, &run, &harness, env)?;

    let mut pass = argv.to_vec();
    let status = pass.iter().position(|a| a == "--status").map(|i| {
        pass.remove(i);
        if i < pass.len() { pass.remove(i) } else { String::new() }
    });
    let guard = [node_bin(), format!("{harness}/guard.mjs"), "--config".into(), format!("{run}/harness.json"), "--confined".into()];
    set.push(("HARNESS_PI_GUARD".into(), json!(guard).to_string()));
    let whole: Vec<String> = [bin.clone()].into_iter().chain(pre.iter().cloned()).collect();
    set.push(("HARNESS_PI_SESSION".into(), json!({ "pi": whole, "flags": PI_FLAGS, "model": id, "run": run, "harness": harness, "status": status }).to_string()));

    let mut args = pre;
    args.extend(PI_FLAGS.map(str::to_string));
    args.extend(["--no-approve", "--model", &id, "--tools", &format!("{PI_TOOLS},advisor,background"), "-e", &format!("{harness}/coordinator/pi-coordinator.js")].map(str::to_string));
    args.extend(["--append-system-prompt", &format!("{run}/CLAUDE.md"), "--append-system-prompt", NOTE].map(str::to_string));
    let mut skills: Vec<String> = std::fs::read_dir(format!("{run}/.claude/skills")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("coordinator-")).collect();
    skills.sort();
    args.extend(skills.iter().flat_map(|n| ["--skill".to_string(), format!("{run}/.claude/skills/{n}")]));
    args.extend(pass);

    // 창을 새로 만들지 않고 이 콘솔을 물려준다
    let mut cmd = Command::new(&bin);
    cmd.args(&args).current_dir(&run);
    for name in unset.iter().chain([&"HARNESS_REQUIRE_ROLE".to_string(), &"HARNESS_PI_AGENT".to_string()]) {
        cmd.env_remove(name);
    }
    cmd.envs(set);
    let mut child = cmd.spawn().map_err(|e| format!("Pi를 띄우지 못했습니다: {e}"))?;
    crate::job::tie_to_parent(&child);
    Ok(child.wait().map_err(|e| e.to_string())?.code().unwrap_or(1))
}

pub fn main(argv: &[String], env: &Env) -> i32 {
    launch(argv, env).unwrap_or_else(|e| {
        eprintln!("오류: {e}");
        2
    })
}
