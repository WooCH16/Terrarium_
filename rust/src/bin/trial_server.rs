//! 3단계 시험용 서버 시제품(제품 코드가 아니다, docs/plan-rust-harness.md 3단계).
//! 서버 하나가 오퍼레이터·워커 세션을 Job 개체로 묶어 맡고, 세션별 역할 판정(policy)을 한곳에서 낸다.
//!   trial-server serve --config <harness.json>   로컬(127.0.0.1) JSON 줄 서버. 시작하면 stdout에 {"port":..,"control":".."} 한 줄.
//!   trial-server check                           훅 클라이언트: 표준입력의 훅 입력을 서버에 묻고 종료 0/2. 서버를 못 찾으면 2(닫힘).
//! 요청은 JSON 한 줄, 응답도 한 줄. 세션을 시작·중지하는 명령(start·kill·status)은 서버를 띄운 쪽만 아는 control 토큰이 있어야 하고,
//! 세션은 자기 세션 토큰으로 check만 할 수 있다.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use terrarium_harness::guard::{merge_config, role_overrides, RealDeps};
use terrarium_harness::jsx::{get, js_str};
use terrarium_harness::policy::decide;

// ---- Job 개체(kernel32) ----
#[repr(C)]
#[derive(Default)]
struct BasicLimit {
    per_process_user_time: i64,
    per_job_user_time: i64,
    limit_flags: u32,
    min_ws: usize,
    max_ws: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}
#[repr(C)]
#[derive(Default)]
struct IoCounters([u64; 6]);
#[repr(C)]
#[derive(Default)]
struct ExtendedLimit {
    basic: BasicLimit,
    io: IoCounters,
    process_mem: usize,
    job_mem: usize,
    peak_process: usize,
    peak_job: usize,
}
extern "system" {
    fn CreateJobObjectW(attrs: *mut u8, name: *const u16) -> *mut u8;
    fn SetInformationJobObject(job: *mut u8, class: i32, info: *mut u8, len: u32) -> i32;
    fn AssignProcessToJobObject(job: *mut u8, process: *mut u8) -> i32;
    fn TerminateJobObject(job: *mut u8, code: u32) -> i32;
}
#[derive(Clone, Copy)]
struct Job(usize);
impl Job {
    /// 핸들이 닫히면(서버가 죽으면) 안의 프로세스를 모두 끝낸다.
    fn new() -> Result<Job, String> {
        unsafe {
            let h = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if h.is_null() {
                return Err("CreateJobObject 실패".into());
            }
            let mut info = ExtendedLimit::default();
            info.basic.limit_flags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            if SetInformationJobObject(h, 9, &mut info as *mut _ as *mut u8, std::mem::size_of::<ExtendedLimit>() as u32) == 0 {
                return Err("SetInformationJobObject 실패".into());
            }
            Ok(Job(h as usize))
        }
    }
    fn assign(&self, child: &Child) -> Result<(), String> {
        use std::os::windows::io::AsRawHandle;
        unsafe { if AssignProcessToJobObject(self.0 as *mut u8, child.as_raw_handle() as *mut u8) == 0 { Err("AssignProcessToJobObject 실패".into()) } else { Ok(()) } }
    }
    fn terminate(&self) {
        unsafe { TerminateJobObject(self.0 as *mut u8, 1) };
    }
}

const ENV_PASS: [&str; 24] = [
    "PATH", "PATHEXT", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "TEMP", "TMP", "HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "HOMEDRIVE", "HOMEPATH",
    "USERNAME", "LANG", "TERM", "TZ", "PROGRAMFILES", "PROGRAMDATA", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "OS", "COMPUTERNAME",
];

struct Session {
    token: String,
    config: Value,
    job: Job,
    child: Child,
}
struct State {
    control: String,
    base_config: Value,
    sessions: HashMap<String, Session>,
}

fn rand_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut s = String::new();
    for _ in 0..4 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0));
        s.push_str(&format!("{:016x}", h.finish()));
    }
    s
}

fn str_of<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    get(v, k).and_then(|x| x.as_str())
}

fn handle(state: &Arc<Mutex<State>>, addr: &str, req: Value) -> Value {
    let cmd = str_of(&req, "cmd").unwrap_or("");
    let token = str_of(&req, "token").unwrap_or("");
    let mut st = state.lock().unwrap();
    match cmd {
        "check" => {
            let id = str_of(&req, "session").unwrap_or("");
            let Some(s) = st.sessions.get(id).filter(|s| s.token == token && !token.is_empty()) else {
                return json!({ "allow": false, "reason": "알 수 없는 세션이거나 토큰이 맞지 않는다" });
            };
            let deps = RealDeps { config: &s.config, visibility_stub: Some("PRIVATE".into()) };
            let input = get(&req, "input").cloned().unwrap_or(Value::Null);
            match decide(&input, &s.config, &deps) {
                Ok(d) => json!({ "allow": d.allow, "reason": d.reason }),
                Err(e) => json!({ "allow": false, "reason": format!("판정 중 오류: {e}") }),
            }
        }
        "start" | "kill" | "status" => {
            if token != st.control {
                return json!({ "ok": false, "error": "control 토큰이 맞지 않는다" });
            }
            match cmd {
                "status" => {
                    let mut out = Vec::new();
                    for (id, s) in st.sessions.iter_mut() {
                        out.push(json!({ "id": id, "alive": matches!(s.child.try_wait(), Ok(None)) }));
                    }
                    json!({ "ok": true, "sessions": out })
                }
                "kill" => {
                    let id = str_of(&req, "id").unwrap_or("");
                    match st.sessions.get(id) {
                        Some(s) => {
                            s.job.terminate();
                            json!({ "ok": true })
                        }
                        None => json!({ "ok": false, "error": "없는 세션" }),
                    }
                }
                _ => start(&mut *st, state, addr, &req),
            }
        }
        _ => json!({ "ok": false, "error": "알 수 없는 명령" }),
    }
}

fn start(st: &mut State, state: &Arc<Mutex<State>>, addr: &str, req: &Value) -> Value {
    let id = str_of(req, "id").unwrap_or("").to_string();
    if id.is_empty() || st.sessions.contains_key(&id) {
        return json!({ "ok": false, "error": "세션 id가 없거나 이미 있다" });
    }
    // 역할 인자는 guard와 같은 검사를 거친다(잘못되면 시작하지 않는다)
    let mut argv: Vec<String> = Vec::new();
    for (flag, key) in [("--role", "role"), ("--handoff", "handoff"), ("--issue", "issue"), ("--worktree", "worktree")] {
        if let Some(v) = get(req, key) {
            argv.push(flag.into());
            argv.push(js_str(Some(v)));
        }
    }
    let ov = match role_overrides(&argv, false) {
        Ok(Some(o)) => o,
        Ok(None) => return json!({ "ok": false, "error": "role이 필요하다" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let config = merge_config(&st.base_config, &ov);
    let Some(prog) = get(req, "argv").and_then(|a| a.as_array()).and_then(|a| a.first()).and_then(|p| p.as_str()) else {
        return json!({ "ok": false, "error": "argv가 필요하다" });
    };
    let rest: Vec<String> = get(req, "argv").and_then(|a| a.as_array()).map(|a| a.iter().skip(1).map(|x| js_str(Some(x))).collect()).unwrap_or_default();
    let session_token = rand_token();
    let mut cmd = Command::new(prog);
    cmd.args(rest).env_clear();
    // 서버 환경에서 허용 목록만 물려준다(서버가 가진 다른 비밀값은 세션에 보이지 않는다)
    for (k, v) in std::env::vars() {
        if ENV_PASS.contains(&k.to_uppercase().as_str()) {
            cmd.env(k, v);
        }
    }
    if let Some(e) = get(req, "env").and_then(|e| e.as_object()) {
        for (k, v) in e {
            cmd.env(k, js_str(Some(v)));
        }
    }
    cmd.env("HARNESS_SERVER", addr).env("HARNESS_SESSION_ID", &id).env("HARNESS_SESSION_TOKEN", &session_token);
    if let Some(c) = str_of(req, "cwd") {
        cmd.current_dir(c);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let job = match Job::new() {
        Ok(j) => j,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return json!({ "ok": false, "error": format!("시작 못 함: {e}") }),
    };
    if let Err(e) = job.assign(&child) {
        return json!({ "ok": false, "error": e });
    }
    let pid = child.id();
    st.sessions.insert(id.clone(), Session { token: session_token, config, job, child });
    // 세션의 주 프로세스(오퍼레이터)가 끝나면 그 Job의 남은 프로세스(워커)를 모두 정리한다
    let state = Arc::clone(state);
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let mut st = state.lock().unwrap();
        let Some(s) = st.sessions.get_mut(&id) else { return };
        if !matches!(s.child.try_wait(), Ok(None)) {
            s.job.terminate();
            return;
        }
    });
    json!({ "ok": true, "pid": pid })
}

fn serve(config_path: &str) {
    let text = std::fs::read_to_string(config_path).expect("설정을 읽을 수 없다");
    let base_config: Value = serde_json::from_str(&text).expect("설정이 JSON이 아니다");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().unwrap().to_string();
    let control = rand_token();
    let state = Arc::new(Mutex::new(State { control: control.clone(), base_config, sessions: HashMap::new() }));
    println!("{}", json!({ "port": listener.local_addr().unwrap().port(), "control": control }));
    let _ = std::io::stdout().flush();
    for conn in listener.incoming().flatten() {
        let state = Arc::clone(&state);
        let addr = addr.clone();
        std::thread::spawn(move || {
            let mut line = String::new();
            let mut r = BufReader::new(&conn);
            if r.read_line(&mut line).is_err() {
                return;
            }
            let resp = match serde_json::from_str::<Value>(&line) {
                Ok(req) => handle(&state, &addr, req),
                Err(_) => json!({ "ok": false, "error": "요청이 JSON이 아니다" }),
            };
            let _ = writeln!(&conn, "{resp}");
        });
    }
}

fn ask(addr: &str, req: &Value) -> Result<Value, String> {
    let mut s = TcpStream::connect(addr).map_err(|e| format!("서버에 닿지 못했다: {e}"))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
    writeln!(s, "{req}").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| format!("응답을 읽을 수 없다: {e}"))
}

/// 훅 클라이언트: 무엇이 틀려도 종료 2(닫힘).
fn check() -> i32 {
    let mut buf = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut buf);
    let fail = |m: &str| {
        eprintln!("[하네스 가드] 거부: {m}");
        2
    };
    let (Ok(addr), Ok(id), Ok(tok)) = (std::env::var("HARNESS_SERVER"), std::env::var("HARNESS_SESSION_ID"), std::env::var("HARNESS_SESSION_TOKEN")) else {
        return fail("세션 서버 정보(HARNESS_SERVER 등)가 없다");
    };
    let Ok(input) = serde_json::from_slice::<Value>(&buf) else { return fail("입력이 JSON이 아니다") };
    match ask(&addr, &json!({ "cmd": "check", "session": id, "token": tok, "input": input })) {
        Ok(r) if r.get("allow").and_then(|a| a.as_bool()) == Some(true) => 0,
        Ok(r) => fail(r.get("reason").and_then(|x| x.as_str()).unwrap_or("거부")),
        Err(e) => fail(&e),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("serve") => {
            let cfg = args.iter().position(|a| a == "--config").and_then(|i| args.get(i + 1)).expect("--config 필요");
            serve(cfg);
        }
        Some("check") => std::process::exit(check()),
        _ => {
            eprintln!("쓰임: trial-server serve --config <harness.json> | trial-server check");
            std::process::exit(2);
        }
    }
}
