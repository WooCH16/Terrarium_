//! 오퍼레이터 서버(docs/adr/0022): 첫 하달이 원격 컴퓨터에 띄우고, 도는 하달과 붙은 연결이 없는 채로 IDLE이 지나면 스스로 내려간다.
//! 연결마다 뜨는 remote-agent는 표준 입출력을 서버의 파이프에 이어 준다. 서버를 띄우지 못하면 그 자리에서 전처럼 처리한다.
//! 토큰이 든 부탁(begin)만은 remote-agent가 직접 처리해, 서버에는 토큰이 들어가지 않는다.
//! 하달은 서버 안에 갇히지 않는다(분리 실행이고 상태는 파일에 있다). 서버가 죽거나 바뀌어도 도는 하달은 그대로 간다.
use super::agent::{direct, running_all, serve, Agent, PROTOCOL};
use super::files::{sha256, write_file};
use super::pipe::{end_same_program, Listener, Pipe};
use super::wire::{recv, send};
use crate::job::process_alive;
use crate::jsx::js_str;
use crate::port::exec::{spawn_outside_job, Env};
use crate::port::launch::fwd;
use crate::port::sys;
use serde_json::{json, Map, Value};
use std::io::{BufReader, ErrorKind, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const COMMAND: &str = "operator-server";
/// remote-agent의 첫 인자. 없으면 서버를 쓰지 않는다
pub const JOIN: &str = "server";
/// 떠 있는지만 본다. 띄우지 않는다
pub const PEEK: &str = "server-look";
/// 서버를 끝낸다. 도는 하달은 그대로 둔다
pub const OFF: &str = "server-off";

/// 서버가 이 안에 답하지 않으면 멈춘 것으로 본다
const ANSWER: Duration = Duration::from_secs(10);
/// 띄운 서버가 듣기 시작할 때까지
const START: Duration = Duration::from_secs(15);
/// 이만큼마다 물러날 때인지 본다
const LOOK: Duration = Duration::from_secs(5);
/// 할 일이 없는 채로 이만큼 지나면 내려간다. 이어지는 하달 사이에는 떠 있게 한다. 시험은 IDLE_VAR(ms)로 줄인다
const IDLE: Duration = Duration::from_secs(10 * 60);
const IDLE_VAR: &str = "TERRARIUM_SERVER_IDLE_MS";

fn me() -> (String, String) {
    let exe = std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).unwrap_or_default();
    let root = exe.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
    (exe, root)
}
/// 실행 파일마다 다른 이름. 파일 이름에 해시가 있어 앱의 버전마다 서버가 따로 뜬다.
fn pipe_name(exe: &str) -> String {
    format!(r"\\.\pipe\terrarium-operator-{}", &sha256(exe.to_lowercase().as_bytes())[..24])
}
fn record_file(root: &str) -> String {
    format!("{root}/server.json")
}
fn recorded_pid(root: &str) -> Option<u32> {
    serde_json::from_slice::<Value>(&std::fs::read(record_file(root)).ok()?).ok()?.get("pid")?.as_u64().map(|p| p as u32)
}

// ---- 서버 ----

struct Count(Arc<AtomicUsize>);
impl Drop for Count {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn main() -> i32 {
    let (exe, root) = me();
    // 먼저 뜬 서버가 있으면 그쪽을 쓴다
    let Ok(mut door) = Listener::claim(&pipe_name(&exe)) else { return 3 };
    let (pid, started) = (std::process::id(), sys::iso_from_ms(sys::now_ms()));
    let record = json!({ "pid": pid, "exe": exe, "startedAt": started });
    if write_file(&record_file(&root), record.to_string().as_bytes()).is_err() {
        return 1;
    }
    let open = Arc::new(AtomicUsize::new(0));
    let idle = std::env::var(IDLE_VAR).ok().and_then(|v| v.parse().ok()).map_or(IDLE, Duration::from_millis);
    let mut busy = Instant::now();
    loop {
        match door.accept(LOOK.min(idle)) {
            Ok(Some(pipe)) => {
                open.fetch_add(1, Ordering::SeqCst);
                let (count, root, started) = (Count(open.clone()), root.clone(), started.clone());
                std::thread::spawn(move || {
                    let _count = count;
                    answer(pipe, root, started);
                });
            }
            Ok(None) => {}
            Err(_) => std::thread::sleep(Duration::from_secs(1)),
        }
        if open.load(Ordering::SeqCst) > 0 {
            busy = Instant::now();
            continue;
        }
        // 다른 버전의 서버가 떴으면 붙은 연결이 없을 때 물러난다
        if recorded_pid(&root).is_some_and(|p| p != pid) {
            return 0;
        }
        if busy.elapsed() >= idle {
            if running_all(&root).is_empty() {
                leave(&root);
            }
            busy = Instant::now();
        }
    }
}

/// 연결 하나. 첫 말로 그 순간의 환경 변수를 받는다: 서버가 뜬 뒤에 깔린 프로그램도 찾게 한다.
fn answer(pipe: Pipe, root: String, started: String) {
    let mut out = pipe.clone();
    let mut input = BufReader::with_capacity(256 * 1024, pipe);
    let Ok(Some(hello)) = recv(&mut input, &|| {}) else { return };
    let env: Env = hello.head.get("env").and_then(Value::as_object).into_iter().flatten().map(|(k, v)| (k.clone(), js_str(Some(v)))).collect();
    if send(&mut out, &json!({ "hello": PROTOCOL, "pid": std::process::id(), "startedAt": started }), &[]).is_err() {
        return;
    }
    let agent = Agent { root, env, server: Some(started) };
    serve(&agent, &mut input, &mut out);
}

/// 끝난다: 할 일이 없을 때와 `quit`(답을 보낸 뒤). 받아 적던 연결은 끊기고, 이 PC가 서버 없이 다시 붙는다.
pub fn leave(root: &str) -> ! {
    if recorded_pid(root) == Some(std::process::id()) {
        let _ = std::fs::remove_file(record_file(root));
    }
    std::process::exit(0)
}

// ---- 잇는 쪽 ----

enum Greeting {
    Ready(BufReader<Pipe>, Value),
    Hung,
    Missing,
    Refused(String),
}
fn greet(name: &str, env: &Env) -> Greeting {
    let mut pipe = match Pipe::connect(name) {
        Ok(p) => p,
        Err(e) if e.kind() == ErrorKind::NotFound => return Greeting::Missing,
        Err(e) if e.kind() == ErrorKind::TimedOut => return Greeting::Hung,
        Err(e) => return Greeting::Refused(e.to_string()),
    };
    let env: Map<String, Value> = env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let mut input = BufReader::with_capacity(256 * 1024, pipe.clone());
    input.get_mut().limit = Some(ANSWER);
    let asked = Instant::now();
    if send(&mut pipe, &json!({ "op": "hello", "env": env }), &[]).is_err() {
        return Greeting::Missing;
    }
    match recv(&mut input, &|| {}) {
        Ok(Some(m)) if m.head.get("hello").and_then(Value::as_u64) == Some(PROTOCOL) => {
            input.get_mut().limit = None;
            Greeting::Ready(input, json!({ "pid": m.head["pid"], "startedAt": m.head["startedAt"] }))
        }
        Ok(Some(_)) => Greeting::Refused("서버의 답이 이 프로그램과 맞지 않습니다".into()),
        // 물러나던 서버와 엇갈렸으면 없는 것과 같다
        Ok(None) => Greeting::Missing,
        Err(_) if asked.elapsed() >= ANSWER => Greeting::Hung,
        Err(_) => Greeting::Missing,
    }
}

/// 서버에 붙는다. 없으면 띄우고, 답하지 않으면 끝내고 다시 띄운다(하달은 서버와 따로 돈다). 실패는 (상태, 까닭).
fn join(env: &Env) -> Result<(BufReader<Pipe>, Value), (&'static str, String)> {
    let (exe, root) = me();
    let name = pipe_name(&exe);
    let mut started = None;
    let mut replaced = false;
    loop {
        let asked = recorded_pid(&root);
        match greet(&name, env) {
            Greeting::Ready(pipe, mut info) => {
                info["state"] = json!(if started.is_some() { "started" } else { "ok" });
                return Ok((pipe, info));
            }
            Greeting::Refused(why) => return Err(("failed", why)),
            // 기다리는 동안 다른 하달이 이미 갈아 끼웠다: 새 서버를 끝내지 않고 다시 묻는다
            Greeting::Hung if !replaced && (recorded_pid(&root) != asked || asked.is_some_and(|p| !process_alive(p))) => {}
            Greeting::Hung if !replaced => {
                replaced = true;
                if !asked.is_some_and(end_same_program) {
                    return Err(("hung", "멈춘 서버를 끝내지 못했습니다".into()));
                }
            }
            Greeting::Hung => return Err(("hung", "서버가 답하지 않습니다".into())),
            Greeting::Missing => match started {
                None => {
                    spawn_outside_job(&exe, &[COMMAND.into()], env).map_err(|e| ("failed", format!("연결이 끊겨도 도는 서버를 띄우지 못했습니다: {e}")))?;
                    started = Some(Instant::now());
                }
                Some(at) if at.elapsed() > START => return Err(("failed", "서버를 띄웠지만 듣지 않습니다".into())),
                Some(_) => std::thread::sleep(Duration::from_millis(50)),
            },
        }
    }
}

fn peek(env: &Env) -> Value {
    match greet(&pipe_name(&me().0), env) {
        Greeting::Ready(_, mut info) => {
            info["state"] = json!("ok");
            info
        }
        Greeting::Missing => json!({ "state": "off" }),
        Greeting::Hung => json!({ "state": "hung", "why": "서버가 답하지 않습니다. 다음 하달이 다시 띄웁니다" }),
        Greeting::Refused(why) => json!({ "state": "failed", "why": why }),
    }
}

fn turn_off(env: &Env) -> Value {
    let (exe, root) = me();
    let pid = recorded_pid(&root);
    match greet(&pipe_name(&exe), env) {
        Greeting::Ready(mut pipe, info) => {
            pipe.get_mut().limit = Some(ANSWER);
            let _ = send(&mut pipe.get_ref().clone(), &json!({ "op": "quit" }), &[]);
            let _ = recv(&mut pipe, &|| {});
            let until = Instant::now() + ANSWER;
            while info["pid"].as_u64().is_some_and(|p| process_alive(p as u32)) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Greeting::Hung if !pid.is_some_and(end_same_program) => return json!({ "state": "hung", "why": "멈춘 서버를 끝내지 못했습니다" }),
        _ => {}
    }
    json!({ "state": "off" })
}

/// remote-agent <server…>: SSH의 표준 입출력을 서버에 잇는다.
pub fn relay(mode: &str, env: &Env) -> i32 {
    if mode == OFF {
        return direct(env, turn_off(env));
    }
    if mode == PEEK {
        return direct(env, peek(env));
    }
    let (mut from, info) = match join(env) {
        Ok(v) => v,
        // 서버 없이 전처럼 처리한다. 까닭은 첫 말에 실어 이 PC가 적는다
        Err((state, why)) => return direct(env, json!({ "state": state, "why": why })),
    };
    let mut out = std::io::stdout();
    if send(&mut out, &json!({ "hello": PROTOCOL, "server": info }), &[]).is_err() {
        return 1;
    }
    let mut to = from.get_ref().clone();
    let agent = Agent { root: me().1, env: env.clone(), server: None };
    std::thread::spawn(move || {
        let mut input = BufReader::with_capacity(256 * 1024, std::io::stdin());
        while let Ok(Some(m)) = recv(&mut input, &|| {}) {
            // 부탁과 답은 번갈아 오므로 서버의 답과 섞이지 않는다
            let sent = if m.head["op"] == "begin" {
                let reply = agent.begin(&m).unwrap_or_else(|e| json!({ "error": e }));
                send(&mut std::io::stdout(), &reply, &[])
            } else {
                send(&mut to, &m.head, &m.body)
            };
            if sent.is_err() {
                break;
            }
        }
        // SSH가 끊겼다: 서버와의 연결도 닫는다
        std::process::exit(0);
    });
    copy(&mut from, &mut out);
    0
}
fn copy(from: &mut dyn Read, to: &mut dyn Write) {
    let mut buf = vec![0u8; 64 * 1024];
    while let Ok(n) = from.read(&mut buf) {
        if n == 0 || to.write_all(&buf[..n]).and_then(|()| to.flush()).is_err() {
            break;
        }
    }
}
