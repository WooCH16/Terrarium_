//! 이 PC에서 원격 에이전트로 가는 통로: ssh 하나를 띄워 표준 입출력으로 말한다. 에이전트가 없으면 scp로 한 번 올린다.
use super::agent::PROTOCOL;
use super::files::sha256;
use super::wire::{recv, send, Msg};
use crate::jsx::{js_str, js_trim, utf16_prefix};
use crate::port::exec::{env_get, exec_file, new_command, script_aware, set_env, Env, Opts};
use crate::port::sys;
use serde_json::Value;
use std::io::{BufReader, Read};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 이만큼 아무 바이트도 오지 않으면 끊긴 것으로 본다(에이전트는 10초마다 살아 있음을 알린다).
const QUIET: Duration = Duration::from_secs(90);

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub host: String,
    pub user: String,
    pub port: Option<u64>,
    pub token_file: String,
    /// 그 컴퓨터에 오퍼레이터 서버를 켜 두고 그것으로 하달한다
    pub server: bool,
}
impl Target {
    /// 앱이 쓴 설정. 앱의 목록 검사(check_computers)를 다시 거쳐 명령줄에 들어갈 값을 믿는다.
    pub fn from_value(v: &Value, token_file: String) -> Result<Target, String> {
        let list = crate::app::services::check_computers(Some(&Value::Array(vec![v.clone()])))?;
        let text = |k: &str| js_str(list[0].get(k));
        Ok(Target { name: text("name"), host: text("host"), user: text("user"), port: list[0]["port"].as_u64(), token_file, server: false })
    }
}

/// 통로가 안 열리거나 끊긴 것(Lost)은 하달의 결과가 아니다. 원격이 거절한 것(Refused)과 나눈다.
#[derive(Debug)]
pub enum LinkError {
    Lost(String),
    Refused(String),
}
impl LinkError {
    pub fn text(self) -> String {
        match self {
            LinkError::Lost(m) | LinkError::Refused(m) => m,
        }
    }
}

fn options(t: &Target) -> Vec<String> {
    let mut o = Vec::new();
    for v in ["BatchMode=yes", "ConnectTimeout=15", "ServerAliveInterval=15", "ServerAliveCountMax=4", "StrictHostKeyChecking=accept-new", "ForwardAgent=no", "ClearAllForwardings=yes"] {
        o.extend(["-o".to_string(), v.to_string()]);
    }
    if !t.user.is_empty() {
        o.extend(["-o".to_string(), format!("User={}", t.user)]);
    }
    if let Some(p) = t.port {
        o.extend(["-o".to_string(), format!("Port={p}")]);
    }
    o
}
/// 시험의 가짜는 HARNESS_SSH_BIN·HARNESS_SCP_BIN(.mjs면 node로)
fn tool(env: &Env, var: &str, name: &str) -> (String, Vec<String>) {
    env_get(env, var).filter(|b| !b.is_empty()).map(|b| script_aware(b)).unwrap_or_else(|| (name.to_string(), Vec::new()))
}

fn explain(t: &Target, stderr: &str) -> String {
    let has = |s: &str| stderr.contains(s);
    let why = if has("Permission denied") {
        "SSH 키로 로그인하지 못했습니다. 그 컴퓨터에 이 PC의 공개 키를 등록하고 사용자 이름을 확인하세요".to_string()
    } else if has("Host key verification failed") || has("REMOTE HOST IDENTIFICATION") {
        "그 주소의 컴퓨터가 전에 접속한 컴퓨터와 다릅니다. 맞는지 확인한 뒤 known_hosts를 고치세요".into()
    } else if has("timed out") || has("refused") || has("No route") || has("Could not resolve") {
        "그 컴퓨터에 닿지 못했습니다. 전원, 네트워크(Tailscale), SSH 서버를 확인하세요".into()
    } else {
        let line = stderr.lines().map(js_trim).rfind(|l| !l.is_empty()).unwrap_or("이유를 받지 못함");
        format!("연결하지 못했습니다: {}", utf16_prefix(line, 200))
    };
    format!("원격 컴퓨터 {}: {why}.", t.name)
}

pub struct Link {
    child: Child,
    input: Option<ChildStdin>,
    messages: Receiver<Result<Msg, String>>,
    last: Arc<AtomicI64>,
    name: String,
    /// 서버에 붙었는지, 못 붙었으면 까닭: { state, why?, pid?, startedAt? }. 서버를 쓰지 않으면 null
    pub server: Value,
}
impl Drop for Link {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

enum Opened {
    Ready(Link),
    /// ssh는 붙었는데 에이전트가 없다
    NoAgent(String),
}

fn try_open(t: &Target, agent: &str, mode: &str, env: &Env) -> Result<Opened, LinkError> {
    let (bin, mut args) = tool(env, "HARNESS_SSH_BIN", "ssh");
    args.push("-T".into());
    args.extend(options(t));
    args.extend([t.host.clone(), format!(".terrarium-remote\\{agent} remote-agent {mode}").trim_end().to_string()]);
    let mut cmd = new_command(&bin).map_err(|e| LinkError::Lost(e.into()))?;
    set_env(&mut cmd, env);
    let mut child = cmd.args(&args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| LinkError::Lost(format!("ssh를 실행하지 못했습니다: {e}")))?;
    crate::job::tie_to_parent(&child);
    let stderr = Arc::new(Mutex::new(Vec::new()));
    let (mut err, kept) = (child.stderr.take().expect("stderr"), stderr.clone());
    let errors = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = err.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut k = kept.lock().expect("stderr");
            if k.len() < 16 * 1024 {
                k.extend_from_slice(&buf[..n]);
            }
        }
    });
    let last = Arc::new(AtomicI64::new(sys::now_ms()));
    let (tx, messages) = channel();
    let (out, touched) = (child.stdout.take().expect("stdout"), last.clone());
    std::thread::spawn(move || {
        let mut r = BufReader::with_capacity(256 * 1024, out);
        loop {
            let m = recv(&mut r, &|| touched.store(sys::now_ms(), Ordering::SeqCst));
            let more = matches!(m, Ok(Some(_)));
            if let Some(m) = m.transpose() {
                if tx.send(m).is_err() {
                    break;
                }
            }
            if !more {
                break;
            }
        }
    });
    let mut link = Link { input: child.stdin.take(), child, messages, last, name: t.name.clone(), server: Value::Null };
    match link.next(Duration::from_secs(60)) {
        Ok(m) if m.head.get("hello").and_then(Value::as_u64) == Some(PROTOCOL) => {
            link.server = m.head.get("server").cloned().unwrap_or(Value::Null);
            Ok(Opened::Ready(link))
        }
        Ok(_) => Err(LinkError::Refused(format!("원격 컴퓨터 {}의 프로그램이 이 앱과 맞지 않습니다.", t.name))),
        Err(e) => {
            drop(link.input.take());
            let mut code = None;
            for _ in 0..50 {
                code = link.child.try_wait().ok().flatten();
                if code.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if code.is_some() {
                let _ = errors.join();
            }
            let said = String::from_utf8_lossy(&stderr.lock().expect("stderr")).into_owned();
            match code.and_then(|c| c.code()) {
                Some(255) => Err(LinkError::Lost(explain(t, &said))),
                Some(_) => Ok(Opened::NoAgent(said)),
                None => Err(e),
            }
        }
    }
}

/// 에이전트까지 연다. 서버를 켜 두기로 했으면 그 서버에 붙는다(없으면 그쪽에서 띄운다).
pub fn open(t: &Target, exe: &str, env: &Env) -> Result<Link, LinkError> {
    open_as(t, if t.server { super::server::JOIN } else { "" }, exe, env)
}
/// 에이전트가 없으면 폴더를 만들고 실행 파일을 올린 뒤 한 번 더 연다. mode는 remote-agent의 인자(server.rs).
pub fn open_as(t: &Target, mode: &str, exe: &str, env: &Env) -> Result<Link, LinkError> {
    let bytes = std::fs::read(exe).map_err(|e| LinkError::Refused(format!("하네스 실행 파일을 읽지 못했습니다({exe}): {e}")))?;
    let agent = format!("agent-{}.exe", &sha256(&bytes)[..12]);
    if let Opened::Ready(link) = try_open(t, &agent, mode, env)? {
        return Ok(link);
    }
    let run = |var: &str, name: &str, extra: Vec<String>| {
        let (bin, mut args) = tool(env, var, name);
        args.extend(options(t));
        args.extend(extra);
        exec_file(&bin, &args, Opts { env: Some(env), timeout: Some(Duration::from_secs(600)), ..Default::default() })
    };
    // 실패해도 그대로 간다(폴더가 이미 있음, 다른 하달이 먼저 올림). 명령은 cmd와 PowerShell에서 같게 읽히는 것만 쓴다
    let there = |command: String| run("HARNESS_SSH_BIN", "ssh", vec!["-T".into(), t.host.clone(), command]).is_ok();
    there("mkdir .terrarium-remote".into());
    // 여럿이 한꺼번에 처음 붙을 수 있다: 각자 다른 이름으로 올려, 도는 파일을 덮거나 올리다 만 파일을 실행하지 않는다
    let part = format!("{agent}.{}-{}.tmp", std::process::id(), sys::now_ms());
    let host = if t.host.contains(':') { format!("[{}]", t.host) } else { t.host.clone() };
    run("HARNESS_SCP_BIN", "scp", vec!["-q".into(), exe.to_string(), format!("{host}:.terrarium-remote/{part}")]).map_err(|e| LinkError::Lost(explain(t, &e.stderr)))?;
    // 이름 바꾸기는 하나만 이긴다. 진 쪽은 이긴 쪽의 프로그램을 쓰고 자기 것을 지운다
    let rename = format!("ren .terrarium-remote\\{part} {agent}");
    let won = there(rename.clone());
    let mut opened = try_open(t, &agent, mode, env)?;
    if !won {
        // 그 이름의 파일이 있는데 돌지 않는다: 망가진 것이면 내 것으로 바꾼다(도는 파일은 지워지지 않는다)
        if matches!(opened, Opened::NoAgent(_)) && there(format!("del .terrarium-remote\\{agent}")) && there(rename) {
            opened = try_open(t, &agent, mode, env)?;
        }
        there(format!("del .terrarium-remote\\{part}"));
    }
    match opened {
        Opened::Ready(link) => Ok(link),
        // Windows가 정책으로 막으면 이 말이 들어 있다(나머지 글자는 그 컴퓨터의 코드 페이지라 깨져 보인다)
        Opened::NoAgent(said) if said.contains("Device Guard") => Err(LinkError::Refused(format!("원격 컴퓨터 {}의 Windows가 서명 없는 이 프로그램을 막았습니다(스마트 앱 컨트롤 또는 앱 제어 정책). 판정은 앱 버전마다 달라질 수 있습니다. 다른 컴퓨터를 고르거나 이 PC에서 돌리세요.", t.name))),
        Opened::NoAgent(said) => {
            let line = said.lines().map(js_trim).find(|l| !l.is_empty()).unwrap_or("이유를 받지 못함").to_string();
            Err(LinkError::Refused(format!("원격 컴퓨터 {}에서 프로그램을 실행하지 못했습니다(그 컴퓨터가 막았을 수 있습니다): {}", t.name, utf16_prefix(&line, 200))))
        }
    }
}

impl Link {
    pub fn send(&mut self, head: &Value, body: &[u8]) -> Result<(), LinkError> {
        let lost = format!("원격 컴퓨터 {}와의 연결이 끊겼습니다.", self.name);
        self.input.as_mut().ok_or(()).and_then(|w| send(w, head, body).map_err(|_| ())).map_err(|()| LinkError::Lost(lost))
    }
    /// 다음 말. quiet 동안 바이트가 하나도 없으면 끊긴 것으로 본다.
    pub fn next(&mut self, quiet: Duration) -> Result<Msg, LinkError> {
        let lost = || LinkError::Lost(format!("원격 컴퓨터 {}와의 연결이 끊겼습니다.", self.name));
        let from = sys::now_ms();
        loop {
            match self.messages.recv_timeout(Duration::from_millis(500)) {
                Ok(Ok(m)) => {
                    return match m.head.get("error") {
                        Some(e) => Err(LinkError::Refused(format!("원격 컴퓨터 {}: {}", self.name, js_str(Some(e))))),
                        None => Ok(m),
                    }
                }
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return Err(lost()),
                Err(RecvTimeoutError::Timeout) => {
                    if sys::now_ms() - from.max(self.last.load(Ordering::SeqCst)) > quiet.as_millis() as i64 {
                        return Err(lost());
                    }
                }
            }
        }
    }
    pub fn follow_next(&mut self) -> Result<Msg, LinkError> {
        self.next(QUIET)
    }
    pub fn ask(&mut self, head: &Value, body: &[u8], limit: Duration) -> Result<Msg, LinkError> {
        self.send(head, body)?;
        self.next(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_checked_addresses_reach_the_command_line() {
        let t = Target::from_value(&json!({ "name": "a", "host": "pc.local", "user": "D\\dev", "port": 2222 }), "f".into()).unwrap();
        let o = options(&t);
        assert!(o.contains(&"User=D\\dev".to_string()) && o.contains(&"Port=2222".to_string()) && o.contains(&"BatchMode=yes".to_string()));
        for bad in ["-oProxyCommand=x", "a b", ""] {
            assert!(Target::from_value(&json!({ "name": "a", "host": bad }), "f".into()).is_err(), "{bad}");
        }
    }

    #[test]
    fn ssh_failures_say_what_to_do() {
        let t = Target { name: "작업실".into(), host: "h".into(), user: String::new(), port: None, token_file: String::new(), server: false };
        assert!(explain(&t, "x@h: Permission denied (publickey).").contains("공개 키"));
        assert!(explain(&t, "ssh: connect to host h port 22: Connection timed out").contains("닿지 못했습니다"));
        assert!(explain(&t, "").contains("이유를 받지 못함"));
    }
}
