//! 오퍼레이터를 다른 컴퓨터에서 돌린다(docs/plans/plan-remote-operator.md). 이 파일은 이 PC 쪽이다.
//! 앱의 설정(HARNESS_OPERATOR_REMOTE가 가리키는 파일)이 켜져 있을 때만 끼어들고, 아니면 명령은 전과 똑같이 이 PC에서 돈다.
pub mod agent;
pub mod files;
pub mod link;
pub mod pipe;
pub mod secrets;
pub mod server;
pub mod wire;

use self::files::{handoff_refs, has_commit, is_handoff, is_handoff_ref, is_record, sha256, write_file};
use self::link::{open, open_as, Link, LinkError, Target};
use crate::job::process_alive;
use crate::jsx::{get, js_str, truthy};
use crate::port::background::{read_bg, write_bg};
use crate::port::cmd::run_operator::edit_no_report;
use crate::port::cmd::{read_json, run_dir, write_pretty};
use crate::port::config::{load_operator_config, LOCAL_CONFIG_NAME};
use crate::port::exec::{block_handle_inheritance, env_get, spawn_detached, Env};
use crate::port::github_flow::one_line;
use crate::port::handoff::next_handoff;
use crate::port::host::Host;
use crate::port::launch::{cleanup_handoff, default_git, fwd, is_stopped};
use crate::port::models;
use crate::port::sys;
use crate::port::worker_slots::read_setting;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::path::Path;
use std::time::{Duration, Instant};

pub const SETTINGS_VAR: &str = "HARNESS_OPERATOR_REMOTE";
/// 이어 붙기만 하는 명령(wait-operator가 띄운다)
pub const ATTACH: &str = "remote-attach";
const SHORT: Duration = Duration::from_secs(60);
const LONG: Duration = Duration::from_secs(600);
/// 끊긴 뒤 이만큼 못 붙으면 이번 기다림을 끝낸다. 하달은 원격에서 계속 돈다.
const GIVE_UP: Duration = Duration::from_secs(30 * 60);

// ---- 설정 ----

/// 앱이 쓰는 설정 파일의 모양: { on, computer: { name, host, user, port }, tokenFile, serverless? }.
/// serverless: true면 서버를 띄우지 않는다(시험용). 옛 설정의 server는 읽지 않는다
pub fn read_target(file: &str) -> Result<Option<Target>, String> {
    if !Path::new(file).exists() {
        return Ok(None);
    }
    let broken = |e: String| format!("원격 오퍼레이터 설정을 읽을 수 없습니다: {e}. 앱 [설정]의 오퍼레이터 컴퓨터에서 다시 고르세요.");
    let v = read_json(file).map_err(broken)?;
    match v.get("on") {
        Some(Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Target::from_value(v.get("computer").unwrap_or(&Value::Null), js_str(v.get("tokenFile"))).map(|t| Some(Target { server: v.get("serverless") != Some(&Value::Bool(true)), ..t })).map_err(broken),
        _ => Err(broken("모양이 다릅니다".into())),
    }
}
/// 하달을 원격으로 보낼 것인가. 설정이 깨졌으면 이 PC에서 대신 돌지 않는다.
pub fn target_of(env: &Env) -> Result<Option<Target>, String> {
    env_get(env, SETTINGS_VAR).filter(|f| !f.is_empty()).map_or(Ok(None), |f| read_target(f))
}

// ---- 하달 기록(remote.json) ----

fn record_file(run: &str, handoff: &str) -> String {
    format!("{run}/handoffs/{handoff}/remote.json")
}
fn read_record(run: &str, handoff: &str) -> Option<Value> {
    read_json(&record_file(run, handoff)).ok().filter(Value::is_object)
}
/// 아직 결과를 받지 않은 원격 하달의 기록
pub fn open_record(run: &str, handoff: &str) -> Option<Value> {
    read_record(run, handoff).filter(|r| r["state"] != "done")
}
fn record_target(r: &Value) -> Result<Target, String> {
    Target::from_value(r.get("computer").unwrap_or(&Value::Null), String::new())
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).filter(|x| !x.is_null()).map(|x| js_str(Some(x))).unwrap_or_default()
}
fn current_exe() -> String {
    std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).unwrap_or_default()
}
/// 이 실행 폴더의 원격 사본 번호
pub fn run_id(run: &str, repo: &str) -> String {
    Sha1::digest(format!("{}\n{repo}", fwd(run).to_lowercase())).iter().take(4).map(|b| format!("{b:02x}")).collect()
}

// ---- 하네스 보내기 ----

/// 원격에 둘 파일(경로 → 내용)과 그 묶음의 번호. 시험과 시늉 도구는 뺀다.
pub fn harness_files(harness_dir: &str) -> Result<(String, Vec<(String, Vec<u8>)>), String> {
    let mut out = Vec::new();
    let mut whole = String::new();
    for (rel, _, _) in files::list(harness_dir) {
        if ["test/", "e2e/", "stubs/"].iter().any(|p| rel.starts_with(p)) || rel.split('/').any(|p| p == ".env" || p.ends_with(".log")) {
            continue;
        }
        let mut body = std::fs::read(format!("{harness_dir}/{rel}")).map_err(|e| format!("하네스 파일을 읽지 못했습니다({rel}): {e}"))?;
        if rel == "operator/operator.config.json" {
            let config = secrets::remote_config(serde_json::from_slice(&body).map_err(|e| e.to_string())?);
            body = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?.into_bytes();
        }
        whole.push_str(&format!("{rel} {}\n", sha256(&body)));
        out.push((rel, body));
    }
    if !out.iter().any(|(p, _)| p == "bin/terrarium-harness.exe") {
        return Err("하네스 실행 파일이 없어 원격으로 보낼 수 없습니다.".into());
    }
    Ok((sha256(whole.as_bytes())[..12].to_string(), out))
}
fn send_harness(link: &mut Link, harness_dir: &str) -> Result<String, LinkError> {
    let (id, list) = harness_files(harness_dir).map_err(LinkError::Refused)?;
    let shas: Map<String, Value> = list.iter().map(|(p, b)| (p.clone(), json!(sha256(b)))).collect();
    let ask = json!({ "op": "sync", "harness": id, "files": shas });
    let missing = link.ask(&ask, &[], LONG)?.head;
    for path in missing["missing"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some((_, body)) = list.iter().find(|(p, _)| p == path) {
            link.ask(&json!({ "op": "put", "harness": id, "path": path }), body, LONG)?;
        }
    }
    let left = link.ask(&ask, &[], LONG)?.head;
    if left["missing"].as_array().is_none_or(|m| !m.is_empty()) {
        return Err(LinkError::Refused("하네스 파일을 원격에 모두 두지 못했습니다(그 컴퓨터의 백신이 지웠을 수 있습니다).".into()));
    }
    Ok(id)
}

// ---- 하달 ----

/// 하달 번호를 정하고 원격이 그 번호로 시작할 때까지 다른 원격 하달을 기다리게 한다.
/// 쥔 프로세스가 죽으면 운영체제가 푼다. 파일은 남지만, 남은 파일은 아무도 막지 않는다.
struct NumberLock(#[allow(dead_code)] std::fs::File);
impl NumberLock {
    fn take(run: &str) -> Result<NumberLock, String> {
        let file = format!("{run}/handoffs/remote.lock");
        std::fs::create_dir_all(format!("{run}/handoffs")).map_err(|e| e.to_string())?;
        let until = Instant::now() + Duration::from_secs(15 * 60);
        loop {
            if let Some(held) = sys::try_lock_file(&file).map_err(|e| e.to_string())? {
                return Ok(NumberLock(held));
            }
            if Instant::now() > until {
                return Err("다른 원격 하달이 시작 단계에서 끝나지 않아 기다리기를 그만둡니다.".into());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

fn value_after<'a>(argv: &'a [String], flag: &str) -> Option<&'a String> {
    argv.iter().position(|a| a == flag).and_then(|i| argv.get(i + 1))
}

struct Prepared {
    run: String,
    harness_dir: String,
    memo: String,
    project: String,
    repo: String,
    id: String,
    base: Option<String>,
    issues: Vec<String>,
    env: Map<String, Value>,
    models: Option<Value>,
}

fn prepare(argv: &[String], env: &Env, t: &Target, host: &mut dyn Host) -> Result<Prepared, String> {
    crate::port::cmd::run_operator::check_args(argv)?;
    if argv.iter().any(|a| a == "--handoff") {
        return Err("원격 오퍼레이터에서는 하달 이어받기(--handoff)를 쓸 수 없습니다. 새 하달로 다시 시키세요.".into());
    }
    let run = run_dir(env);
    let config_file = format!("{run}/harness.json");
    if !Path::new(&config_file).exists() {
        return Err(format!("실행 폴더에 harness.json이 없습니다: {run}"));
    }
    let config = read_json(&config_file)?;
    let harness_dir = fwd(&js_str(config.get("harnessDir")));
    let mut operator = load_operator_config(&format!("{harness_dir}/operator/operator.config.json"), None).map_err(|e| format!("설정 오류: {e}"))?;
    // 고른 모델도 함께 간다. 꺼진 회사의 키는 보내지 않는다
    let models = models::read(&run)?;
    if let Some(m) = &models {
        models::apply(&mut operator, m);
    }
    // 오퍼레이터를 맡은 회사는 워커에서 꺼져 있어도 키가 가야 한다
    let other = crate::port::launch::other_model("work", &run, env)?;
    if let Some(id) = other.as_ref().filter(|id| models::via_agy(id)) {
        return Err(format!("다른 컴퓨터에서는 Antigravity 오퍼레이터를 쓸 수 없습니다({id}). 그쪽에는 agy 로그인을 두지 않습니다. 앱 [설정]의 오퍼레이터 탭에서 다른 모델을 고르거나, 오퍼레이터 컴퓨터에서 이 PC를 고르세요."));
    }
    let company = other.and_then(|id| models::pi_upper_company(&id));
    let mut keys_for = operator;
    if let (Some(c), Some(on)) = (company, keys_for["allowedModels"].as_array_mut()) {
        if !on.contains(&json!(c)) {
            on.push(json!(c));
        }
    }
    let (mut tokens, notes) = secrets::gather(&secrets::remote_config(keys_for), company.is_none(), &t.token_file, &run, &harness_dir, env)?;
    for n in notes {
        host.write_err(&format!("원격에서 못 쓰는 모델 — {n}"));
    }
    if let Some(m) = env_get(env, "HARNESS_OPERATOR_MODEL") {
        tokens.insert("HARNESS_OPERATOR_MODEL".into(), json!(m));
    }
    let (memo, repo) = (fwd(&js_str(config.get("targetProject"))), js_str(config.get("designatedRepo")));
    let id = run_id(&run, &repo);
    let project = memo.rsplit('/').next().unwrap_or("project").to_string();
    let base = value_after(argv, "--base").cloned();
    let issues = value_after(argv, "--issues").map(|l| l.split(',').map(String::from).collect()).unwrap_or_default();
    Ok(Prepared { run, harness_dir, memo, project, repo, id, base, issues, env: tokens, models })
}

/// 원격에서 하달을 시작시킨다. 돌려주는 값은 원격의 대기 번호.
fn begin(link: &mut Link, p: &Prepared, handoff: &str, argv: &[String]) -> Result<String, LinkError> {
    let refuse = LinkError::Refused;
    let harness = send_harness(link, &p.harness_dir)?;
    let mut refs: Map<String, Value> = Map::new();
    let main = files::git(&p.memo, &["rev-parse", "--verify", "refs/heads/main"]).map_err(|_| refuse(format!("대상 프로젝트의 main 브랜치를 읽을 수 없습니다: {}", p.memo)))?;
    refs.insert("main".into(), json!(main));
    let base = p.base.as_ref().filter(|b| Path::new(&format!("{}/handoffs/{b}", p.run)).exists());
    if let Some(b) = base {
        refs.extend(handoff_refs(&p.memo, b).map_err(refuse)?.into_iter().filter(|(n, _)| is_handoff_ref(n, b)));
    }
    let known = link.ask(&json!({ "op": "refs", "run": p.id, "project": p.project }), &[], SHORT)?.head;
    let have: Vec<String> = known["main"].as_str().map(String::from).into_iter().filter(|s| has_commit(&p.memo, s)).collect();
    let bundle = files::bundle(&p.memo, &refs, &have).map_err(refuse)?;

    // Gemini의 agy 구독 로그인은 원격에 없다: Pi와 API 키로 돈다
    let mut local = read_json(&format!("{}/{LOCAL_CONFIG_NAME}", p.run)).ok();
    if let Some(g) = local.as_mut().and_then(|l| l.pointer_mut("/runners/gemini")).and_then(Value::as_object_mut) {
        g.remove("cli");
    }
    let mut trains = Map::new();
    for e in std::fs::read_dir(format!("{}/handoffs", p.run)).into_iter().flatten().flatten() {
        let h = e.file_name().to_string_lossy().into_owned();
        if let Some(t) = Some(&h).filter(|h| is_handoff(h)).and_then(|h| read_json(&format!("{}/handoffs/{h}/train.json", p.run)).ok()) {
            trains.insert(h, t);
        }
    }
    let head = json!({
        "op": "begin", "run": p.id, "harness": harness, "handoff": handoff, "project": p.project, "repo": p.repo, "refs": refs, "base": base,
        "local": local, "models": p.models, "noReport": read_json(&format!("{}/handoffs/no-report.json", p.run)).ok(), "issues": p.issues, "workerLimit": read_setting(&p.run), "trains": trains, "args": argv, "env": p.env,
    });
    Ok(text(&link.ask(&head, &bundle, LONG)?.head, "token"))
}

/// 받은 기록 파일을 이 PC에 적는다. 원격의 pid는 이 PC에서 아무 뜻이 없으므로 이 드라이버의 pid로 바꾼다.
fn save_file(run: &str, handoff: &str, name: &str, body: &[u8]) -> Result<(), String> {
    let rel = ["handoffs", "logs"].iter().find_map(|f| name.strip_prefix(&format!("{f}/{handoff}/")));
    if !rel.is_some_and(|r| is_record(r, body.len() as u64)) {
        return Err("원격이 보낸 파일 이름이 올바르지 않습니다.".into());
    }
    let file = format!("{run}/{name}");
    if rel == Some("session.json") {
        let Ok(mut s) = serde_json::from_slice::<Value>(body) else { return Ok(()) };
        if s.is_object() {
            s["pid"] = json!(std::process::id());
            s["driverPid"] = json!(std::process::id());
            s["pids"] = json!([]);
            return write_file(&file, serde_json::to_string_pretty(&s).unwrap_or_default().as_bytes());
        }
        return Ok(());
    }
    write_file(&file, body)
}

/// 하달의 끝을 이 PC에 적는다: 브랜치, 이슈별 결과 없음 횟수.
fn save_result(p: &Follow, head: &Value, bundle: &[u8]) -> Result<(), String> {
    let refs = head.get("refs").and_then(Value::as_object).cloned().unwrap_or_default();
    if refs.keys().any(|n| !is_handoff_ref(n, &p.handoff)) {
        return Err("원격이 보낸 브랜치 이름이 올바르지 않습니다.".into());
    }
    files::unbundle(&p.memo, bundle, &refs)?;
    if let Some(theirs) = head.get("noReport").and_then(Value::as_object) {
        edit_no_report(&p.run, |mine| {
            for n in &p.issues {
                match theirs.get(n) {
                    Some(v) => drop(mine.insert(n.clone(), v.clone())),
                    None => drop(mine.shift_remove(n)),
                }
            }
        })?;
    }
    Ok(())
}

/// target은 끊긴 뒤 다시 붙을 곳이다. 하달의 상태는 파일에 있으므로 서버 없이 붙는다: 서버가 죽거나 꺼져도 결과를 받는다.
struct Follow {
    run: String,
    memo: String,
    handoff: String,
    id: String,
    project: String,
    base: Option<String>,
    issues: Vec<String>,
    token: String,
    target: Target,
}

/// 끝날 때까지 받아 적는다. 끊기면 다시 붙는다. 결과는 원격 run-operator의 출력과 종료 코드 그대로다.
fn follow(p: &Follow, mut link: Option<Link>, env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let ask = json!({ "op": "follow", "run": p.id, "handoff": p.handoff, "project": p.project, "token": p.token, "base": p.base });
    let mut lost_at: Option<Instant> = None;
    let mut pause = Duration::from_secs(2);
    let done = 'connect: loop {
        let why = match link.take().map_or_else(|| open(&p.target, &current_exe(), env), Ok) {
            Ok(mut l) => match l.send(&ask, &[]) {
                Ok(()) => loop {
                    match l.follow_next() {
                        Ok(m) => {
                            lost_at = None;
                            pause = Duration::from_secs(2);
                            if let Some(name) = m.head.get("file") {
                                save_file(&p.run, &p.handoff, &js_str(Some(name)), &m.body)?;
                            } else if truthy(m.head.get("done")) {
                                link = Some(l);
                                break 'connect m;
                            }
                        }
                        Err(LinkError::Refused(e)) => return Err(e),
                        Err(LinkError::Lost(e)) => break e,
                    }
                },
                Err(e) => e.text(),
            },
            Err(LinkError::Refused(e)) => return Err(e),
            Err(LinkError::Lost(e)) => e,
        };
        if lost_at.get_or_insert_with(Instant::now).elapsed() > GIVE_UP {
            return Err(format!("{why} 하달 {}는 그 컴퓨터에서 계속 돌고 있을 수 있습니다. 연결을 확인한 뒤 같은 대기 번호로 wait-operator를 부르면 이어 받습니다.", p.handoff));
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_secs(60));
    };
    // 멈춘 하달은 stop-operator가 이 PC를 정리한다: 브랜치를 되살리지 않는다
    if !is_stopped(&p.run, &p.handoff) {
        save_result(p, &done.head, &done.body)?;
    }
    if let Some(mut r) = read_record(&p.run, &p.handoff) {
        r["state"] = json!("done");
        r["endedAt"] = json!(sys::iso_from_ms(sys::now_ms()));
        write_pretty(&record_file(&p.run, &p.handoff), &r)?;
    }
    if let Some(l) = link.as_mut() {
        if let Err(e) = l.ask(&json!({ "op": "settle", "run": p.id, "handoff": p.handoff, "project": p.project }), &[], LONG) {
            host.write_err(&format!("원격에 남은 하달 흔적을 지우지 못했습니다: {}", one_line(&e.text())));
        }
    }
    let lines = |k: &str| done.head.get(k).and_then(Value::as_array).into_iter().flatten().map(|l| js_str(Some(l))).collect::<Vec<_>>();
    lines("lines").iter().for_each(|l| host.write(l));
    lines("errLines").iter().for_each(|l| host.write_err(l));
    Ok(done.head.get("code").and_then(Value::as_i64).unwrap_or(2) as i32)
}

fn dispatch(argv: &[String], env: &Env, t: &Target, host: &mut dyn Host) -> Result<i32, String> {
    let p = prepare(argv, env, t, host)?;
    let mut link = open(t, &current_exe(), env).map_err(LinkError::text)?;
    if t.server && !["ok", "started"].contains(&text(&link.server, "state").as_str()) {
        host.write_err(&format!("오퍼레이터 서버를 쓰지 못해 서버 없이 하달합니다: {}", one_line(&text(&link.server, "why"))));
    }
    let lock = NumberLock::take(&p.run)?;
    let handoff = next_handoff(&p.run).map_err(|e| e.to_string())?;
    let folder = format!("{}/handoffs/{handoff}", p.run);
    let computer = json!({ "name": t.name, "host": t.host, "user": t.user, "port": t.port });
    // bgPid: 이 하달을 기다리는 대기 기록(handoffs/bg)의 pid. wait-operator가 다시 붙을 하달을 이것으로 찾는다
    let mut record = json!({ "state": "starting", "computer": computer, "run": p.id, "project": p.project, "base": p.base, "issues": p.issues, "driverPid": std::process::id(), "bgPid": host.parent_pid(), "startedAt": sys::iso_from_ms(sys::now_ms()) });
    let started = write_pretty(&record_file(&p.run, &handoff), &record).map_err(LinkError::Refused).and_then(|()| begin(&mut link, &p, &handoff, argv));
    let token = match started {
        Ok(token) => token,
        Err(LinkError::Refused(e)) => {
            let _ = std::fs::remove_dir_all(&folder);
            return Err(e);
        }
        // 시작 부탁이 닿았는지 모른다: 번호를 다시 쓰지 않게 폴더를 남긴다
        Err(LinkError::Lost(e)) => return Err(format!("{e} 하달 {handoff}가 시작됐는지 알 수 없습니다. 이 번호는 다시 쓰지 않습니다.")),
    };
    record["state"] = json!("running");
    record["token"] = json!(token);
    write_pretty(&record_file(&p.run, &handoff), &record)?;
    drop(lock);
    let f = Follow { run: p.run, memo: p.memo, handoff, id: p.id, project: p.project, base: p.base, issues: p.issues, token, target: Target { server: false, ..t.clone() } };
    let code = follow(&f, Some(link), env, host)?;
    // 원격이 하달을 만들기 전에 끝났다(예: 팀이 섞임): 이 PC에서처럼 번호를 쓰지 않은 것으로 둔다
    if !Path::new(&format!("{folder}/dispatch.json")).exists() && !is_stopped(&f.run, &f.handoff) {
        let _ = std::fs::remove_dir_all(&folder);
    }
    Ok(code)
}

fn said(r: Result<i32, String>, host: &mut dyn Host) -> Result<i32, String> {
    Ok(r.unwrap_or_else(|e| {
        host.write(&format!("오류: {}", one_line(&e)));
        2
    }))
}
/// run-operator의 자리에서 돈다.
pub fn dispatch_main(argv: &[String], env: &Env, host: &mut dyn Host, target: &Target) -> Result<i32, String> {
    let r = dispatch(argv, env, target, host);
    said(r, host)
}

/// remote-attach <하달>: 이미 도는(또는 끝난) 원격 하달에 다시 붙어 결과를 받는다. 토큰은 필요 없다.
pub fn attach_main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let r = (|| {
        let run = run_dir(env);
        let handoff = argv.first().filter(|h| is_handoff(h)).ok_or("하달 이름이 필요합니다.")?.clone();
        let mut r = open_record(&run, &handoff).filter(|r| r["state"] == "running").ok_or("이어 받을 원격 하달이 아닙니다.")?;
        r["driverPid"] = json!(std::process::id());
        r["bgPid"] = json!(host.parent_pid());
        write_pretty(&record_file(&run, &handoff), &r)?;
        let config = read_json(&format!("{run}/harness.json"))?;
        let list = |k: &str| r[k].as_array().into_iter().flatten().map(|v| js_str(Some(v))).collect();
        let f = Follow {
            memo: fwd(&js_str(config.get("targetProject"))),
            id: text(&r, "run"),
            project: text(&r, "project"),
            base: r["base"].as_str().map(String::from),
            issues: list("issues"),
            token: text(&r, "token"),
            target: record_target(&r)?,
            run: run.clone(),
            handoff,
        };
        follow(&f, None, env, host)
    })();
    said(r, host)
}

/// 원격에서 시작했고 결과를 아직 받지 않았는가. 이 PC의 프로세스가 죽었어도 그렇다: 그 하달의 브랜치는 여기에 없다.
pub fn unreceived(run: &str, handoff: &str) -> bool {
    open_record(run, handoff).is_some_and(|r| r["state"] == "running")
}
/// 이 대기(handoffs/bg의 pid)가 기다리던 원격 하달. 결과를 아직 받지 않은 것만.
pub fn waited_for(run: &str, bg_pid: u64) -> Option<(String, Value)> {
    std::fs::read_dir(format!("{run}/handoffs")).ok()?.flatten().find_map(|e| {
        let h = e.file_name().to_string_lossy().into_owned();
        let r = Some(&h).filter(|h| is_handoff(h)).and_then(|h| open_record(run, h))?;
        (r["bgPid"].as_u64() == Some(bg_pid) && r["state"] == "running").then_some((h, r))
    })
}

/// wait-operator 앞에서: 기다리던 원격 하달의 드라이버가 죽었거나 연결을 포기했으면 다시 붙인다.
pub fn revive(argv: &[String], env: &Env) {
    let run = run_dir(env);
    let Some((token, bg)) = value_after(argv, "--wait").filter(|t| crate::port::background::is_token(t)).and_then(|t| Some((t, read_bg(&run, t)?))) else { return };
    let Some(pid) = get(&bg, "pid").and_then(Value::as_u64) else { return };
    let Some((h, r)) = waited_for(&run, pid) else { return };
    if process_alive(r["driverPid"].as_u64().unwrap_or(0) as u32) {
        return;
    }
    block_handle_inheritance();
    if let Ok(child) = spawn_detached(&current_exe(), &[ATTACH.into(), "--bg-token".into(), token.clone(), h], env) {
        let _ = write_bg(&run, token, &json!({ "done": false, "pid": child.id(), "startedAt": sys::iso_from_ms(sys::now_ms()) }));
    }
}

/// stop-operator의 자리에서: 원격 하달이면 멈춘 종료 코드, 아니면 None(이 PC의 stop-operator가 한다).
pub fn stop(argv: &[String], env: &Env, host: &mut dyn Host) -> Option<i32> {
    let run = run_dir(env);
    let [flag, handoff] = argv else { return None };
    if flag != "--handoff" || !is_handoff(handoff) {
        return None;
    }
    let r = open_record(&run, handoff)?;
    let marker = format!("{run}/handoffs/{handoff}/stopped.json");
    let result = (|| {
        let created = !Path::new(&marker).exists();
        write_pretty(&marker, &json!({ "stoppedAt": sys::iso_from_ms(sys::now_ms()) }))?;
        let asked = (|| {
            let mut link = open(&record_target(&r)?, &current_exe(), env).map_err(LinkError::text)?;
            let a = link.ask(&json!({ "op": "stop", "run": r["run"], "handoff": handoff }), &[], Duration::from_secs(180)).map_err(LinkError::text)?.head;
            if a["code"] != 3 {
                return Err(format!("원격에서 하달을 멈추지 못했습니다: {}", one_line(&text(&a, "out"))));
            }
            Ok(())
        })();
        if let Err(e) = asked {
            if created {
                let _ = std::fs::remove_file(&marker);
            }
            return Err(e);
        }
        // 받아 적던 드라이버가 끝나고 나서 이 PC를 정리한다
        let driver = r["driverPid"].as_u64().unwrap_or(0) as u32;
        let until = Instant::now() + Duration::from_secs(60);
        while process_alive(driver) && open_record(&run, handoff).is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(300));
        }
        let config = read_json(&format!("{run}/harness.json"))?;
        cleanup_handoff(handoff, &run, &fwd(&js_str(config.get("targetProject"))), &default_git)?;
        // 받아 적던 드라이버가 이미 없었으면 여기서 닫는다
        if let Some(mut left) = open_record(&run, handoff) {
            left["state"] = json!("done");
            left["endedAt"] = json!(sys::iso_from_ms(sys::now_ms()));
            write_pretty(&record_file(&run, handoff), &left)?;
        }
        Ok(3)
    })();
    Some(said(result, host).unwrap_or(2))
}

// ---- 오퍼레이터 서버 ----

/// 서버가 떠 있는지 본다. start면 하달처럼 붙는다(없으면 띄운다).
/// { state: ok | off | started | hung | failed | unreachable | refused, why?, startedAt?, handoffs? }
pub fn server_look(t: &Target, exe: &str, env: &Env, start: bool) -> Value {
    let asked = open_as(t, if start { server::JOIN } else { server::PEEK }, exe, env).and_then(|mut l| {
        let mut seen = l.server.clone();
        if ["ok", "started", "off"].contains(&text(&seen, "state").as_str()) {
            let status = l.ask(&json!({ "op": "status" }), &[], SHORT)?.head;
            seen["handoffs"] = status["handoffs"].clone();
        }
        Ok(seen)
    });
    match asked {
        Ok(seen) if seen.is_object() => seen,
        Ok(_) => json!({ "state": "failed", "why": "그 컴퓨터의 프로그램이 서버를 모릅니다" }),
        Err(LinkError::Lost(e)) => json!({ "state": "unreachable", "why": e }),
        Err(LinkError::Refused(e)) => json!({ "state": "refused", "why": e }),
    }
}
/// 서버를 끝낸다. 도는 하달은 그대로 돈다.
pub fn server_off(t: &Target, exe: &str, env: &Env) -> Result<(), String> {
    let l = open_as(t, server::OFF, exe, env).map_err(LinkError::text)?;
    if l.server["state"] == "off" { Ok(()) } else { Err(text(&l.server, "why")) }
}

// ---- 연결 확인(앱의 단추) ----

/// { ok, tools?, missing?, error? }
pub fn check(t: &Target, exe: &str, env: &Env) -> Value {
    let asked = open(t, exe, env).and_then(|mut l| l.ask(&json!({ "op": "check" }), &[], Duration::from_secs(180)));
    match asked {
        Ok(m) => {
            let missing: Vec<&str> = ["git", "node", "gh", "claude", "pi"].into_iter().filter(|n| !m.head[*n].is_string()).collect();
            json!({ "ok": missing.is_empty(), "missing": missing, "tools": m.head })
        }
        Err(e) => json!({ "ok": false, "error": e.text() }),
    }
}
/// 이 실행 폴더의 원격 사본(대상 프로젝트, 기록)을 지운다.
pub fn clean(t: &Target, exe: &str, run: &str, env: &Env) -> Result<(), String> {
    let config = read_json(&format!("{run}/harness.json"))?;
    let id = run_id(run, &js_str(config.get("designatedRepo")));
    open(t, exe, env).and_then(|mut l| l.ask(&json!({ "op": "clean", "run": id }), &[], LONG)).map(|_| ()).map_err(LinkError::text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("terrarium-remote-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        fwd(&d.to_string_lossy())
    }

    #[test]
    fn a_lock_left_by_a_dead_dispatch_does_not_block_and_a_held_one_does() {
        let run = dir("lock");
        std::fs::create_dir_all(format!("{run}/handoffs")).unwrap();
        // pid를 쓰기 전에 죽은 하달이 남긴 빈 파일
        std::fs::write(format!("{run}/handoffs/remote.lock"), "").unwrap();
        let take = |run: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            let run = run.to_string();
            std::thread::spawn(move || tx.send(NumberLock::take(&run)));
            rx
        };
        let held = take(&run).recv_timeout(Duration::from_secs(3)).expect("빈 잠금 파일에 막혔다").unwrap();
        let next = take(&run);
        assert!(next.recv_timeout(Duration::from_millis(700)).is_err(), "앞 하달이 쥐고 있는데 들어갔다");
        drop(held);
        drop(next.recv_timeout(Duration::from_secs(3)).expect("놓은 뒤에도 막혔다").unwrap());
        let _ = std::fs::remove_dir_all(run);
    }

    #[test]
    fn off_or_absent_settings_keep_the_operator_here_and_broken_ones_refuse() {
        let d = dir("settings");
        let f = format!("{d}/remote.json");
        let env = |v: &str| -> Env { [(SETTINGS_VAR.to_string(), v.to_string())].into_iter().collect() };
        assert_eq!(target_of(&Env::new()), Ok(None));
        assert_eq!(target_of(&env(&f)), Ok(None));
        let put = |v: &str| std::fs::write(&f, v).unwrap();
        put(r#"{"on":false}"#);
        assert_eq!(target_of(&env(&f)), Ok(None));
        put(r#"{"on":true,"computer":{"name":"a","host":"pc"},"tokenFile":"t"}"#);
        assert_eq!(target_of(&env(&f)).unwrap().unwrap().host, "pc");
        for bad in ["{", "{}", r#"{"on":true}"#, r#"{"on":true,"computer":{"name":"a","host":"-x"}}"#] {
            put(bad);
            assert!(target_of(&env(&f)).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn remote_pids_never_reach_this_pc() {
        let d = dir("pids");
        save_file(&d, "h2", "handoffs/h2/session.json", br#"{"pid":4,"driverPid":5,"pids":[6,7],"mode":"work"}"#).unwrap();
        let s = read_json(&format!("{d}/handoffs/h2/session.json")).unwrap();
        let me = json!(std::process::id());
        assert_eq!((&s["pid"], &s["driverPid"], &s["pids"], &s["mode"]), (&me, &me, &json!([]), &json!("work")));
        for bad in ["handoffs/h3/session.json", "handoffs/h2/../../x", "harness.json", "handoffs/h2/remote.json", "handoffs/no-report.json"] {
            assert!(save_file(&d, "h2", bad, b"{}").is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
