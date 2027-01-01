//! agy-coordinator: 실행 폴더에서 코디네이터를 Antigravity CLI(agy)로 띄운다(ADR 0025).
//!   terrarium-harness agy-coordinator [--status <파일>] [--fresh] [agy에 그대로 넘길 인자…]
//! 훅이 없어도 닫혀 있게 띄우는 것과 그 확인은 agy_closed.rs에 있다.
use super::agy_closed::{ensure_closed, headless, must_sign_in, said, Place, Role, FOLDER, NOTE};
use super::agy_tools::{hide, STATUS};
use super::setup::remove_tree;
use crate::jsx::js_str;
use crate::port::exec::{set_env, Env};
use crate::port::launch::fwd;
use crate::port::model_exec::launcher;
use crate::port::models;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::process::Command;
use std::time::Duration;

pub const COMMAND: &str = "agy-coordinator";
/// 함께 부른 어드바이저마다 폴더를 나눈다
static TURN: AtomicUsize = AtomicUsize::new(0);
const ADVISOR_TIME: Duration = Duration::from_secs(30 * 60);
const COORDINATOR_NOTE: &str = "Bash의 run_in_background: true는 run_command의 WaitMsBeforeAsync를 1000으로 두는 것이다: 부른 뒤 무엇을 시작했는지 한 줄로 말하고 차례를 끝내면, 명령이 끝났을 때 알림이 온다. 사용자에게는 사용자가 쓴 언어로 답한다. Agent 도구의 subagent_type: advisor → mcp_terrarium_advisor(description, prompt). Skill 도구는 없다: 아래 목록의 SKILL.md를 read_file로 읽고 그대로 따른다. CronCreate가 없어 이슈 loop는 걸 수 없다: 사용자가 원하면 Claude 코디네이터에서만 된다고 알린다. 압축을 알리는 메시지가 없다: 앞의 대화가 요약으로 바뀐 것이 보이면 스스로 \"압축 후 검증\"을 한다.";

/// agy로 코디네이터를 띄울 수 없는 까닭. 확인과 로그인은 띄울 때 본다.
pub fn refusal(id: &str) -> Option<String> {
    (!models::via_agy(id)).then(|| format!("코디네이터로 쓸 수 없는 모델입니다: {id}"))
}

fn read(file: &str) -> Result<String, String> {
    std::fs::read_to_string(file).map(|t| t.trim_start_matches('\u{feff}').replace("\r\n", "\n")).map_err(|e| format!("{file}을 읽지 못했습니다: {e}"))
}
/// 맨 앞의 `---` 묶음과 나머지
fn front(text: &str) -> (&str, &str) {
    text.strip_prefix("---\n").and_then(|t| t.split_once("\n---\n")).unwrap_or(("", text))
}
/// 이 역할의 스킬 목록: 이름, 언제 부르는지, 파일
fn skills(run: &str, role: &str) -> String {
    let dir = format!("{run}/.claude/skills");
    let mut names: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(&format!("{role}-"))).collect();
    names.sort();
    let line = |n: &String| {
        let file = format!("{dir}/{n}/SKILL.md");
        let text = read(&file).ok()?;
        let what = front(&text).0.lines().find_map(|l| l.strip_prefix("description:")).unwrap_or("").trim().to_string();
        Some(format!("- {n}: {what} 파일: {file}"))
    };
    let lines: Vec<String> = names.iter().filter_map(line).collect();
    if lines.is_empty() { String::new() } else { format!("\n\n# 스킬 목록\n\n{}", lines.join("\n")) }
}
fn instructions(run: &str, role: Role) -> Result<String, String> {
    let (file, note) = match role {
        Role::Coordinator => (format!("{run}/CLAUDE.md"), format!("{NOTE} {COORDINATOR_NOTE}")),
        _ => (format!("{run}/.claude/agents/advisor.md"), format!("{NOTE} 마지막 답에는 지침이 돌려주라고 한 줄만 쓴다.")),
    };
    let text = read(&file)?;
    Ok(format!("# 이 세션의 도구\n\n{note}\n\n{}{}", front(&text).1.trim(), skills(run, role.name())))
}

// ---- 띄우기 ----
/// 사용자가 자기 agy에서 첫 화면(약관)을 이미 마쳤으면 그 기록을 이어 쓴다. 아니면 agy가 묻고 사용자가 답한다.
fn carry_onboarding(home: &str, env: &Env) {
    const FILE: &str = ".gemini/antigravity-cli/cache/onboarding.json";
    let done = |file: &str| std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).is_some_and(|v| v["onboardingComplete"] == true);
    let Some((_, real)) = env.iter().find(|(k, _)| k.eq_ignore_ascii_case("USERPROFILE")) else { return };
    let (from, to) = (format!("{real}/{FILE}"), format!("{home}/{FILE}"));
    if done(&from) && !done(&to) {
        if let Some(dir) = Path::new(&to).parent() {
            let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::copy(&from, &to));
        }
    }
}

/// 화면에서 고른 "항상 허용"이 남아 있으면 다음에는 훅 없이도 열린다. agy가 적은 설정을 지우고 대화와 화면 모양, 폴더 신뢰만 남긴다.
fn forget_approvals(home: &str) -> Result<(), String> {
    const KEEP: [&str; 5] = ["trustedWorkspaces", "colorScheme", "lightColorScheme", "darkColorScheme", "altScreenMode"];
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let config = format!("{home}/.gemini/config");
    // 대화는 프로젝트 파일을 가리킨다. 없으면 agy가 이어 열 때마다 "Invalid Project"라고 한다. 이름만 남기고 허용 규칙은 버린다
    let projects: Vec<(String, Value)> = std::fs::read_dir(format!("{config}/projects"))
        .into_iter().flatten().flatten()
        .filter_map(|e| Some((e.file_name().to_string_lossy().into_owned(), serde_json::from_slice::<Value>(&std::fs::read(e.path()).ok()?).ok()?)))
        .map(|(file, v)| (file, json!({ "id": v["id"], "name": v["name"], "projectResources": {} })))
        .filter(|(_, v)| v["id"].is_string() && v["name"].is_string())
        .collect();
    remove_tree(&config).or_else(|e| if gone(&e) { Ok(()) } else { Err(format!("agy의 지난 설정을 지우지 못했습니다: {e}")) })?;
    if !projects.is_empty() {
        std::fs::create_dir_all(format!("{config}/projects")).map_err(|e| e.to_string())?;
    }
    for (file, v) in projects {
        std::fs::write(format!("{config}/projects/{file}"), format!("{v:#}\n")).map_err(|e| e.to_string())?;
    }
    let file = format!("{home}/.gemini/antigravity-cli/settings.json");
    let bytes = match std::fs::read(&file) {
        Ok(b) => b,
        Err(e) if gone(&e) => return Ok(()),
        Err(e) => return Err(format!("{file}을 읽지 못했습니다: {e}")),
    };
    let old: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let kept: serde_json::Map<String, Value> = old.as_object().into_iter().flatten().filter(|(k, _)| KEEP.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    std::fs::write(&file, format!("{:#}\n", Value::Object(kept))).map_err(|e| format!("{file}을 고치지 못했습니다: {e}"))
}

fn launch(argv: &[String], env: &Env) -> Result<i32, String> {
    let run = super::run_dir(env);
    let config = super::read_json(&format!("{run}/harness.json")).map_err(|e| format!("실행 폴더가 아닙니다({run}): {e}"))?;
    let harness = fwd(&js_str(config.get("harnessDir")));
    let id = models::role_model(&run, "coordinator")?.unwrap_or_default();
    if let Some(why) = refusal(&id) {
        return Err(why);
    }
    let exe = std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).map_err(|e| e.to_string())?;
    must_sign_in(env)?;
    ensure_closed(&run, &harness, &exe, &id, env, &mut |line| println!("{line}"))?;

    let mut pass = argv.to_vec();
    let fresh = pass.iter().position(|a| a == "--fresh").map(|i| pass.remove(i)).is_some();
    let status = pass.iter().position(|a| a == "--status").map(|i| {
        pass.remove(i);
        if i < pass.len() { pass.remove(i) } else { String::new() }
    });
    let place = Place { run: &run, harness: &harness, exe: &exe, model: &id, base: format!("{run}/{FOLDER}"), role: Role::Coordinator, guard: Vec::new() };
    let body = instructions(&run, Role::Coordinator)?;
    let conversation = format!("{}/conversation.txt", place.base);
    let status = format!("\"{exe}\" {STATUS} --status \"{}\" --conversation \"{conversation}\"", status.unwrap_or_default());
    forget_approvals(&place.home())?;
    let mut args = place.build(&body, None, Some(status))?;
    carry_onboarding(&place.home(), env);

    // agy는 이어 연 대화에 처음의 지침을 그대로 쓴다. 지침이 바뀌었으면 새 대화로 연다
    let (stamp, now) = (format!("{}/instructions.txt", place.base), format!("{:x}", Sha256::digest(body.as_bytes())));
    let same = std::fs::read_to_string(&stamp).ok().as_deref() == Some(now.as_str());
    let last = std::fs::read_to_string(&conversation).ok().filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).filter(|id| Path::new(&format!("{}/.gemini/antigravity-cli/conversations/{id}.db", place.home())).exists());
    match last {
        Some(id) if same && !fresh => args.extend(["--conversation".into(), id]),
        Some(_) if !fresh => println!("코디네이터의 지침이 바뀌어 새 대화로 시작합니다. 지난 대화는 /resume으로 볼 수 있지만 옛 지침으로 돕니다."),
        _ => {}
    }
    std::fs::write(&stamp, now).map_err(|e| e.to_string())?;
    args.extend(pass);

    let l = launcher("agy", env).ok_or("Antigravity CLI(agy)를 찾지 못했습니다.")?;
    let mut cmd = Command::new(&l.bin);
    cmd.args(l.args).args(&args).current_dir(place.desk());
    set_env(&mut cmd, &hide(env, &place.home()));
    let mut child = cmd.spawn().map_err(|e| format!("agy를 띄우지 못했습니다: {e}"))?;
    crate::job::tie_to_parent(&child);
    Ok(child.wait().map_err(|e| e.to_string())?.code().unwrap_or(1))
}

pub fn main(argv: &[String], env: &Env) -> i32 {
    launch(argv, env).unwrap_or_else(|e| {
        eprintln!("오류: {e}");
        2
    })
}

/// 어드바이저 한 번: 따로 뜨는 agy가 답할 때까지 기다린다
pub fn advise(run: &str, model: &str, prompt: &str, env: &Env) -> Result<String, String> {
    let config = super::read_json(&format!("{run}/harness.json")).map_err(|e| e.to_string())?;
    let harness = fwd(&js_str(config.get("harnessDir")));
    let exe = std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).map_err(|e| e.to_string())?;
    let place = Place { run, harness: &harness, exe: &exe, model, base: format!("{run}/{FOLDER}/advisor-{}-{}", std::process::id(), TURN.fetch_add(1, Ordering::SeqCst)), role: Role::Advisor, guard: Vec::new() };
    let args = place.build(&instructions(run, Role::Advisor)?, None, None)?;
    let r = headless(&place, &args, prompt, env, ADVISOR_TIME);
    let _ = remove_tree(&place.base);
    let out = r.map_err(|e| format!("어드바이저가 끝까지 가지 못했다. {}", e.stderr.trim().chars().take(800).collect::<String>()))?;
    said(&out).filter(|t| !t.is_empty()).ok_or_else(|| "어드바이저가 답하지 않았다.".to_string())
}
