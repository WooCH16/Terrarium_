//! 원격 컴퓨터 쪽. `<홈>/.terrarium-remote/agent-<해시>.exe remote-agent`로 떠서 표준 입출력으로 부탁을 받는다.
//! 하달은 고치지 않은 run-operator를 분리 실행한다. 연결이 끊겨도 하달은 계속 돈다.
//! 토큰은 begin의 머리로만 들어와 자식의 환경 변수로만 나간다. 파일에 쓰지 않는다.
use super::files::{self, git, handoff_refs, is_handoff, is_safe_rel, sha256, write_file};
use super::secrets::{CLAUDE_TOKEN, CLAUDE_WORKER_TOKEN};
use super::wire::{recv, send, Msg};
use crate::jsx::{get, js_str};
use crate::port::background::{last_wait_file, start_and_wait, wait_for, Entry, Start, Waited};
use crate::port::cmd::run_operator::edit_no_report;
use crate::port::exec::{exec_file, Env, Opts};
use crate::port::launch::{cleanup_handoff, default_git, fwd, handoff_running, is_stopped};
use crate::port::config::LOCAL_CONFIG_NAME;
use crate::port::model_exec::launcher;
use crate::port::models::MODELS_FILE;
use crate::port::sys;
use crate::port::worker_slots::{setting_file, write_setting};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::Path;
use std::time::{Duration, Instant};

pub const PROTOCOL: u64 = 1;
const EXE: &str = "bin/terrarium-harness.exe";

fn text(head: &Value, key: &str) -> String {
    head.get(key).filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default()
}
fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub struct Agent {
    pub root: String,
    pub env: Env,
    /// 오퍼레이터 서버 안이면 그 서버가 뜬 시각(server.rs)
    pub server: Option<String>,
}

/// 이 실행 폴더에서 도는 하달
fn running(run: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(format!("{run}/handoffs")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.retain(|h| is_handoff(h) && handoff_running(run, h));
    names
}

/// 이 컴퓨터의 모든 실행 폴더에서 도는 하달
pub fn running_all(root: &str) -> Vec<Value> {
    let runs = std::fs::read_dir(format!("{root}/runs")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    runs.flat_map(|id| running(&format!("{root}/runs/{id}")).into_iter().map(move |h| json!({ "run": id, "handoff": h }))).collect()
}

impl Agent {
    fn harness_dir(&self, head: &Value) -> Result<String, String> {
        let id = text(head, "harness");
        hex(&id, 12).then(|| format!("{}/harness/{id}", self.root)).ok_or_else(|| "하네스 번호 모양이 올바르지 않습니다.".into())
    }
    fn run_dir(&self, head: &Value) -> Result<String, String> {
        let id = text(head, "run");
        hex(&id, 8).then(|| format!("{}/runs/{id}", self.root)).ok_or_else(|| "실행 폴더 번호 모양이 올바르지 않습니다.".into())
    }
    fn handoff(head: &Value) -> Result<String, String> {
        let h = text(head, "handoff");
        is_handoff(&h).then(|| h.clone()).ok_or_else(|| "하달 이름이 올바르지 않습니다.".into())
    }

    /// 필요한 프로그램의 버전. 없으면 null.
    fn tools(&self) -> Value {
        let mut out = Map::new();
        for name in ["git", "node", "gh", "claude", "pi"] {
            let found = launcher(name, &self.env).map(|l| (l.bin, l.args)).unwrap_or_else(|| (name.into(), Vec::new()));
            let args: Vec<String> = found.1.into_iter().chain(["--version".to_string()]).collect();
            let version = exec_file(&found.0, &args, Opts { env: Some(&self.env), timeout: Some(Duration::from_secs(30)), ..Default::default() }).ok();
            out.insert(name.into(), json!(version.map(|v| v.lines().next().unwrap_or("").trim().to_string())));
        }
        let (total, free) = sys::memory();
        out.insert("memoryMb".into(), json!([total / 1_048_576, free / 1_048_576]));
        out.insert("cores".into(), json!(sys::cores()));
        Value::Object(out)
    }

    /// 서버의 상태: 언제 떴고 무엇이 도는가. 모델이나 GitHub를 부르지 않는다.
    fn status(&self) -> Value {
        json!({ "pid": std::process::id(), "startedAt": self.server, "handoffs": running_all(&self.root) })
    }

    /// 하네스 파일 목록을 받아 없거나 다른 것의 이름을 돌려준다. 실행 파일은 자기 자신과 같으면 복사한다.
    fn sync(&self, head: &Value) -> Result<Value, String> {
        let dir = self.harness_dir(head)?;
        let me = std::env::current_exe().ok().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        let mut missing = Vec::new();
        for (path, sha) in head.get("files").and_then(Value::as_object).ok_or("파일 목록이 없습니다.")? {
            if !is_safe_rel(path) {
                return Err("하네스 파일 이름이 올바르지 않습니다.".into());
            }
            let file = format!("{dir}/{path}");
            if std::fs::read(&file).is_ok_and(|b| Some(sha256(&b).as_str()) == sha.as_str()) {
                continue;
            }
            if path == EXE && Some(sha256(&me).as_str()) == sha.as_str() {
                write_file(&file, &me)?;
                continue;
            }
            missing.push(json!(path));
        }
        Ok(json!({ "missing": missing }))
    }
    fn put(&self, m: &Msg) -> Result<Value, String> {
        let path = text(&m.head, "path");
        if !is_safe_rel(&path) {
            return Err("하네스 파일 이름이 올바르지 않습니다.".into());
        }
        write_file(&format!("{}/{path}", self.harness_dir(&m.head)?), &m.body)?;
        Ok(json!({}))
    }

    fn project(&self, run: &str, head: &Value) -> Result<String, String> {
        let name = text(head, "project");
        if !is_safe_rel(&name) || name.contains('/') || name.contains(['"', '`', '$', '%']) || ["handoffs", "logs", "worktrees", "issues"].contains(&name.to_lowercase().as_str()) {
            return Err("대상 프로젝트 이름을 원격 폴더 이름으로 쓸 수 없습니다.".into());
        }
        Ok(format!("{run}/{name}"))
    }
    fn refs(&self, head: &Value) -> Result<Value, String> {
        let project = self.project(&self.run_dir(head)?, head)?;
        let main = if Path::new(&format!("{project}/.git")).exists() { git(&project, &["rev-parse", "--verify", "refs/heads/main"]).ok() } else { None };
        Ok(json!({ "main": main }))
    }

    /// 토큰이 들어오는 유일한 부탁이다. 계속 떠 있는 서버는 받지 않고, 연결과 함께 끝나는 프로세스가 처리한다(server.rs의 relay).
    pub fn begin(&self, m: &Msg) -> Result<Value, String> {
        let (head, run, handoff) = (&m.head, self.run_dir(&m.head)?, Agent::handoff(&m.head)?);
        let (harness, project) = (self.harness_dir(head)?, self.project(&run, head)?);
        let refs = head.get("refs").and_then(Value::as_object).cloned().unwrap_or_default();
        let base = Some(text(head, "base")).filter(|b| !b.is_empty());
        if base.as_ref().is_some_and(|b| !is_handoff(b)) || refs.keys().any(|n| n != "main" && !base.as_ref().is_some_and(|b| files::is_handoff_ref(n, b))) {
            return Err("보낸 브랜치 이름이 올바르지 않습니다.".into());
        }
        if handoff_running(&run, &handoff) {
            return Err(format!("원격에서 {handoff}가 아직 돌고 있습니다."));
        }

        // 도는 하달은 이 폴더의 harness.json을 읽는다. 그사이 앱이 바뀌었으면 끝날 때까지 기다린다
        let old = std::fs::read(format!("{run}/harness.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|c| text(&c, "harnessDir")).unwrap_or_default();
        let others = running(&run);
        if !others.is_empty() && !old.is_empty() && old != harness {
            return Err(format!("앱이 업데이트됐는데 원격에서 {}가 옛 버전으로 아직 돌고 있습니다. 그 하달이 끝난 뒤 다시 하달하세요.", others.join(", ")));
        }

        // 대상 프로젝트: main을 체크아웃하지 않아야 다음에 main을 옮길 수 있다
        for d in ["handoffs", "logs", "worktrees", "issues/.drafts"] {
            std::fs::create_dir_all(format!("{run}/{d}")).map_err(|e| e.to_string())?;
        }
        if !Path::new(&format!("{run}/issues/.git")).exists() {
            git(&format!("{run}/issues"), &["init", "-q"])?;
        }
        if !Path::new(&format!("{project}/.git")).exists() {
            std::fs::create_dir_all(&project).map_err(|e| e.to_string())?;
            git(&project, &["init", "-q", "-b", "terrarium-idle"])?;
        }
        files::unbundle(&project, &m.body, &refs)?;
        git(&project, &["checkout", "-q", "-f", "--detach", "refs/heads/main"])?;

        // 번호 맞추기: 앞 번호는 자리를 채우고, 이 번호의 옛 흔적은 지운다
        let number: u64 = handoff[1..].parse().map_err(|_| "하달 번호가 너무 큽니다.")?;
        for n in 1..number {
            std::fs::create_dir_all(format!("{run}/handoffs/h{n}")).map_err(|e| e.to_string())?;
        }
        self.wipe(&run, &project, &handoff)?;
        let _ = std::fs::remove_dir(format!("{run}/handoffs/{handoff}"));

        let config = json!({
            "designatedRepo": text(head, "repo"), "issuesClone": format!("{run}/issues"), "targetProject": project, "projectName": text(head, "project"),
            "worktrees": format!("{run}/worktrees"), "operatorConfig": format!("{harness}/operator/operator.config.json"), "harnessDir": harness, "runDir": run,
        });
        let pretty = |v: &Value| serde_json::to_string_pretty(v).unwrap_or_default().into_bytes();
        write_file(&format!("{run}/harness.json"), &pretty(&config))?;
        for (key, name) in [("local", LOCAL_CONFIG_NAME), ("models", MODELS_FILE)] {
            match head.get(key).filter(|v| v.is_object()) {
                Some(v) => write_file(&format!("{run}/{name}"), &pretty(v))?,
                None => drop(std::fs::remove_file(format!("{run}/{name}"))),
            }
        }
        match head.get("workerLimit").and_then(Value::as_i64) {
            Some(n) => write_setting(&run, Some(n))?,
            None => drop(std::fs::remove_file(setting_file(&run))),
        }
        // 결과 없음 횟수는 이 하달의 이슈만 맞춘다: 함께 도는 하달의 것은 그 하달이 적는다
        let issues: Vec<String> = head.get("issues").and_then(Value::as_array).into_iter().flatten().map(|n| js_str(Some(n))).collect();
        edit_no_report(&run, |all| {
            for n in &issues {
                match head.get("noReport").and_then(|r| r.get(n)) {
                    Some(v) => drop(all.insert(n.clone(), v.clone())),
                    None => drop(all.shift_remove(n)),
                }
            }
        })?;
        for (h, train) in head.get("trains").and_then(Value::as_object).into_iter().flatten().filter(|(h, _)| is_handoff(h)) {
            write_file(&format!("{run}/handoffs/{h}/train.json"), &pretty(train))?;
        }

        let args: Vec<String> = head.get("args").and_then(Value::as_array).into_iter().flatten().map(|a| js_str(Some(a))).collect();
        let entry = Entry { exe: format!("{harness}/{EXE}"), command: "run-operator".into(), script: "run-operator.mjs".into() };
        let env = self.child_env(&run, head);
        let mut said = Vec::new();
        start_and_wait(Start { run: &run, harness_dir: &harness, entry: &entry, args: &args, env: &env, record: Some("last-wait"), wait_ms: Some(0.0), outside_job: true, most: None }, &mut |l| said.push(l.to_string()))?;
        let token = std::fs::read(last_wait_file(&run, "last-wait")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| text(&v, "token")).unwrap_or_default();
        if token.is_empty() {
            return Err("원격에서 하달을 시작하지 못했습니다.".into());
        }
        // 하달 폴더가 생겨야 다음 하달의 번호를 맞출 수 있다
        let until = Instant::now() + Duration::from_secs(120);
        while !Path::new(&format!("{run}/handoffs/{handoff}")).exists() && matches!(wait_for(&run, &token, 0.0, 100, None), Waited::Waiting) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(json!({ "token": token }))
    }
    /// run-operator의 환경: 이 컴퓨터에 있던 Claude·하네스 설정을 빼고 받은 토큰을 넣는다.
    fn child_env(&self, run: &str, head: &Value) -> Env {
        let mut env = self.env.clone();
        let tokens = head.get("env").and_then(Value::as_object).cloned().unwrap_or_default();
        env.retain(|k, _| {
            let up = k.to_uppercase();
            !(["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL", "GITHUB_TOKEN", "HARNESS_RUN_DIR", "HARNESS_FOREGROUND", "HARNESS_BG_WAIT_MS", "HARNESS_OPERATOR_REMOTE"].contains(&up.as_str())
                || up.starts_with("CLAUDE_CODE_")
                || up == CLAUDE_WORKER_TOKEN
                || tokens.contains_key(&up))
        });
        env.extend(tokens.iter().map(|(k, v)| (k.clone(), js_str(Some(v)))));
        if let Some(v) = tokens.get(CLAUDE_TOKEN) {
            env.insert(CLAUDE_WORKER_TOKEN.into(), js_str(Some(v)));
        }
        env.insert("HARNESS_RUN_DIR".into(), run.into());
        // Pi는 저장된 로그인을 환경 변수보다 먼저 쓴다: 빈 설정 폴더를 준다
        env.insert("PI_CODING_AGENT_DIR".into(), format!("{}/pi", self.root));
        env
    }

    /// 하달의 브랜치·작업 폴더·로그를 지운다. handoffs/h<N>은 번호 자리라 빈 폴더로 남긴다.
    fn wipe(&self, run: &str, project: &str, handoff: &str) -> Result<(), String> {
        cleanup_handoff(handoff, run, project, &default_git)?;
        for d in [format!("{run}/logs/{handoff}"), format!("{run}/handoffs/{handoff}")] {
            match std::fs::remove_dir_all(&d) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("지우지 못했습니다({d}): {e}")),
                _ => {}
            }
        }
        std::fs::create_dir_all(format!("{run}/handoffs/{handoff}")).map_err(|e| e.to_string())
    }

    /// 바뀐 기록을 보내다가, 끝나면 결과를 모두 보낸다.
    fn follow(&self, head: &Value, out: &mut dyn Write) -> Result<(), String> {
        let (run, handoff, token) = (self.run_dir(head)?, Agent::handoff(head)?, text(head, "token"));
        if !hex(&token, 12) {
            return Err("대기 번호 모양이 올바르지 않습니다.".into());
        }
        let project = self.project(&run, head)?;
        let mut sent: HashMap<String, (u64, u128)> = HashMap::new();
        let mut push = |out: &mut dyn Write, folder: &str| -> Result<(), String> {
            let dir = format!("{run}/{folder}/{handoff}");
            for (rel, size, at) in files::list(&dir) {
                let name = format!("{folder}/{handoff}/{rel}");
                if !files::is_record(&rel, size) || sent.get(&name) == Some(&(size, at)) {
                    continue;
                }
                let Ok(body) = std::fs::read(format!("{dir}/{rel}")) else { continue };
                send(out, &json!({ "file": name }), &body)?;
                sent.insert(name, (size, at));
            }
            Ok(())
        };
        let mut tick = Instant::now();
        let ended = loop {
            let state = wait_for(&run, &token, 0.0, 100, None);
            push(out, "handoffs")?;
            match state {
                Waited::Waiting | Waited::Asking(_) => {}
                ended => break ended,
            }
            if tick.elapsed() > Duration::from_secs(10) {
                send(out, &json!({ "tick": true }), &[])?;
                tick = Instant::now();
            }
            std::thread::sleep(Duration::from_secs(1));
        };
        push(out, "logs")?;
        let (code, lines, errs) = match ended {
            Waited::Done { lines, err_lines, code } => (code, lines, err_lines),
            _ => (2, vec!["오류: 원격 하달이 결과 없이 끝났습니다.".to_string()], Vec::new()),
        };
        let (refs, bundle) = branches(&run, &project, &handoff, &text(head, "base"))?;
        let no_report = std::fs::read(format!("{run}/handoffs/no-report.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        send(out, &json!({ "done": true, "code": code, "lines": lines, "errLines": errs, "refs": refs, "noReport": no_report }), &bundle)
    }

    /// 이 PC가 결과를 받은 뒤: 원격에 남은 하달의 흔적을 지운다.
    fn settle(&self, head: &Value) -> Result<Value, String> {
        let (run, handoff) = (self.run_dir(head)?, Agent::handoff(head)?);
        if handoff_running(&run, &handoff) {
            return Err(format!("{handoff}가 아직 돌고 있습니다."));
        }
        self.wipe(&run, &self.project(&run, head)?, &handoff)?;
        Ok(json!({}))
    }
    fn stop(&self, head: &Value) -> Result<Value, String> {
        let (run, handoff) = (self.run_dir(head)?, Agent::handoff(head)?);
        let mut env = self.env.clone();
        env.insert("HARNESS_RUN_DIR".into(), run.clone());
        let config: Value = serde_json::from_slice(&std::fs::read(format!("{run}/harness.json")).map_err(|_| "원격 실행 폴더가 없습니다.")?).map_err(|e| e.to_string())?;
        let exe = format!("{}/{EXE}", fwd(&js_str(get(&config, "harnessDir"))));
        let r = exec_file(&exe, &["stop-operator".into(), "--handoff".into(), handoff], Opts { env: Some(&env), timeout: Some(Duration::from_secs(120)), ..Default::default() });
        Ok(match r {
            Ok(o) => json!({ "code": 0, "out": o.trim() }),
            Err(e) => json!({ "code": e.status, "out": e.stdout.trim() }),
        })
    }
    /// 이 PC의 실행 폴더에 해당하는 원격 사본을 모두 지운다.
    fn clean(&self, head: &Value) -> Result<Value, String> {
        let run = self.run_dir(head)?;
        if let Some(h) = running(&run).first() {
            return Err(format!("{h}가 아직 돌고 있어 지우지 않았습니다."));
        }
        match std::fs::remove_dir_all(&run) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("원격 사본을 지우지 못했습니다: {e}")),
            _ => Ok(json!({})),
        }
    }
}

/// 보낼 브랜치와 그 커밋 꾸러미. 멈춘 하달은 stop-operator가 브랜치를 지우는 중일 수 있어 읽지 않는다(이 PC도 받지 않는다).
fn branches(run: &str, project: &str, handoff: &str, base: &str) -> Result<(Map<String, Value>, Vec<u8>), String> {
    if is_stopped(run, handoff) {
        return Ok((Map::new(), Vec::new()));
    }
    let refs = handoff_refs(project, handoff)?;
    let mut have = vec![git(project, &["rev-parse", "refs/heads/main"])?];
    if is_handoff(base) {
        have.extend(handoff_refs(project, base)?.values().map(|v| js_str(Some(v))));
    }
    let bundle = files::bundle(project, &refs, &have)?;
    Ok((refs, bundle))
}

/// remote-agent [server…]. 인자가 있으면 이 컴퓨터의 오퍼레이터 서버에 이어 준다.
pub fn main(args: &[String], env: &Env) -> i32 {
    match args.first() {
        Some(mode) => super::server::relay(mode, env),
        None => direct(env, Value::Null),
    }
}
/// 서버 없이 이 프로세스가 처리한다. server는 서버를 쓰지 못한 까닭.
pub fn direct(env: &Env, server: Value) -> i32 {
    let root = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| fwd(&d.to_string_lossy()))).unwrap_or_default();
    let agent = Agent { root, env: env.clone(), server: None };
    let mut out = std::io::stdout();
    if send(&mut out, &json!({ "hello": PROTOCOL, "server": server }), &[]).is_err() {
        return 1;
    }
    serve(&agent, &mut std::io::BufReader::new(std::io::stdin()), &mut out)
}

/// 부탁을 차례로 처리한다. 상대가 닫으면 끝난다.
pub fn serve(agent: &Agent, input: &mut dyn BufRead, out: &mut dyn Write) -> i32 {
    loop {
        let m = match recv(input, &|| {}) {
            Ok(Some(m)) => m,
            Ok(None) => return 0,
            Err(e) => {
                let _ = send(out, &json!({ "error": e }), &[]);
                return 1;
            }
        };
        let answer = match text(&m.head, "op").as_str() {
            "check" => Ok(agent.tools()),
            "status" => Ok(agent.status()),
            "quit" if agent.server.is_some() => {
                let _ = send(out, &json!({}), &[]);
                super::server::leave(&agent.root);
            }
            "sync" => agent.sync(&m.head),
            "put" => agent.put(&m),
            "refs" => agent.refs(&m.head),
            "begin" if agent.server.is_some() => Err("서버는 토큰이 든 부탁을 받지 않습니다.".into()),
            "begin" => agent.begin(&m),
            "settle" => agent.settle(&m.head),
            "stop" => agent.stop(&m.head),
            "clean" => agent.clean(&m.head),
            "follow" => match agent.follow(&m.head, out) {
                Ok(()) => continue,
                Err(e) => Err(e),
            },
            _ => Err("원격 프로그램이 모르는 부탁입니다. 앱을 업데이트하세요.".into()),
        };
        let reply = answer.unwrap_or_else(|e| json!({ "error": e }));
        if send(out, &reply, &[]).is_err() {
            return 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_handoff_sends_no_branches() {
        let run = fwd(&std::env::temp_dir().join(format!("terrarium-stopped-{}", std::process::id())).to_string_lossy());
        let project = format!("{run}/memo");
        std::fs::create_dir_all(format!("{run}/handoffs/h1")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        git(&project, &["init", "-q", "-b", "main"]).unwrap();
        for m in ["1", "2"] {
            git(&project, &["-c", "user.name=t", "-c", "user.email=t@localhost", "commit", "-q", "--allow-empty", "-m", m]).unwrap();
        }
        git(&project, &["branch", "h1/issue-9"]).unwrap();
        git(&project, &["update-ref", "refs/heads/main", "HEAD~1"]).unwrap();
        let (refs, bundle) = branches(&run, &project, "h1", "").unwrap();
        assert!(refs.contains_key("h1/issue-9") && !bundle.is_empty());
        std::fs::write(format!("{run}/handoffs/h1/stopped.json"), "{}").unwrap();
        let (refs, bundle) = branches(&run, &project, "h1", "").unwrap();
        assert!(refs.is_empty() && bundle.is_empty());
        let _ = std::fs::remove_dir_all(run);
    }
}
