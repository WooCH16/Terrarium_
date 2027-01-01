//! 바깥 프로그램 실행(Node의 execFileSync에 해당): 셸 없이 인자 배열로, 시간 상한과 출력 상한을 두고, 실패하면 종료 코드·stdout·stderr를 돌려준다.
use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Env = HashMap<String, String>;

#[derive(Debug)]
pub struct ExecError {
    /// "ETIMEDOUT", "ENOBUFS", "ENOENT" 같은 코드(종료 코드로 실패했으면 없음)
    pub code: Option<&'static str>,
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// libuv가 Windows에서 환경을 새로 지정할 때도 부모에게서 채우는 변수(src/win/process.c의 required_vars).
const REQUIRED_VARS: [&str; 11] = ["HOMEDRIVE", "HOMEPATH", "LOGONSERVER", "PATH", "SYSTEMDRIVE", "SYSTEMROOT", "TEMP", "USERDOMAIN", "USERNAME", "USERPROFILE", "WINDIR"];

/// Node의 spawn(…, { env })처럼 자식의 환경을 정한다.
pub fn set_env(cmd: &mut Command, env: &HashMap<String, String>) {
    cmd.env_clear().envs(env);
    if cfg!(windows) {
        for name in REQUIRED_VARS {
            if env_get(env, name).is_none() {
                if let Some(value) = std::env::var_os(name) {
                    cmd.env(name, value);
                }
            }
        }
    }
}

pub struct Opts<'a> {
    pub env: Option<&'a HashMap<String, String>>,
    pub timeout: Option<Duration>,
    pub max_buffer: usize,
    pub cwd: Option<&'a str>,
    /// 표준 입력으로 줄 글. 없으면 입력을 닫아 둔다
    pub input: Option<&'a str>,
}
impl Default for Opts<'_> {
    fn default() -> Self {
        // execFileSync의 기본 출력 상한
        Opts { env: None, timeout: None, max_buffer: 1024 * 1024, cwd: None, input: None }
    }
}

/// 파이프 하나를 따로 읽는다. 모은 것은 공유하고, 끝났는지·상한을 넘었는지만 알린다.
struct Pipe {
    data: Arc<Mutex<Vec<u8>>>,
    done: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
}
impl Pipe {
    fn read(mut r: impl Read + Send + 'static, max: usize) -> Pipe {
        let p = Pipe { data: Arc::default(), done: Arc::default(), over: Arc::default() };
        let (data, done, over) = (p.data.clone(), p.done.clone(), p.over.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = r.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut out = data.lock().expect("buffer");
                if out.len() + n > max {
                    over.store(true, Ordering::SeqCst);
                    break;
                }
                out.extend_from_slice(&buf[..n]);
            }
            done.store(true, Ordering::SeqCst);
        });
        p
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.data.lock().expect("buffer")).into_owned()
    }
}

/// 환경 변수 찾기. Windows의 환경 변수 이름은 대소문자를 가리지 않는다(Node의 process.env와 같게).
pub fn env_get<'a>(env: &'a HashMap<String, String>, name: &str) -> Option<&'a String> {
    env.get(name).or_else(|| if cfg!(windows) { env.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v) } else { None })
}
/// HARNESS_GH_BIN처럼 .mjs/.js를 가리키면 node로 실행하는 규칙. (실행 파일, 앞에 붙일 인자)
pub fn script_aware(path: &str) -> (String, Vec<String>) {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".mjs") || lower.ends_with(".js") {
        ("node".to_string(), vec![path.to_string()])
    } else {
        (path.to_string(), Vec::new())
    }
}

/// process.execPath에 해당: PATH의 node.exe(없으면 이름 그대로).
pub fn node_bin() -> String {
    std::env::var("PATH")
        .ok()
        .and_then(|path| path.split(';').filter(|d| !d.is_empty()).map(|d| std::path::Path::new(d.trim_end_matches(['\\', '/'])).join("node.exe")).find(|p| p.is_file()))
        .map(|p| p.to_string_lossy().replace('/', "\\"))
        .unwrap_or_else(|| "node".to_string())
}

/// 콘솔 창 없이 띄울 명령. .cmd·.bat은 Node의 spawn처럼 거부한다(셸을 거치면 인자가 셸 문법으로 읽힌다).
pub fn new_command(bin: &str) -> Result<Command, &'static str> {
    let lower = bin.to_ascii_lowercase();
    if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        return Err("EINVAL");
    }
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(cmd)
}

/// 이 프로세스의 표준 입출력 핸들을 자식에게 물려주지 않게 한다. Rust의 Command는 상속 가능한 핸들을 모두 물려주므로,
/// 분리 실행을 띄우기 전에 부르지 않으면 분리된 프로세스가 부르는 쪽의 출력 파이프를 끝까지 쥔다.
pub fn block_handle_inheritance() {
    #[cfg(windows)]
    unsafe {
        extern "system" {
            fn GetStdHandle(which: u32) -> isize;
            fn SetHandleInformation(handle: isize, mask: u32, flags: u32) -> i32;
        }
        for which in [-10i32, -11, -12] {
            let h = GetStdHandle(which as u32);
            if h != 0 && h != -1 {
                SetHandleInformation(h, 1 /* HANDLE_FLAG_INHERIT */, 0);
            }
        }
    }
}

fn spawn_quiet(bin: &str, args: &[String], env: &Env, flags: u32) -> std::io::Result<std::process::Child> {
    let mut cmd = Command::new(bin);
    set_env(&mut cmd, env);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(flags);
    }
    cmd.spawn()
}
/// 분리 실행(부모가 끝나도 산다). Node의 { detached: true, stdio: 'ignore' }.
/// 부르는 쪽의 작업 개체에서도 빠져나온다: agy는 명령이 끝나면 그 명령의 작업 개체를 통째로 끝낸다(문제 113). 허락하지 않으면 안에 남는다.
pub fn spawn_detached(bin: &str, args: &[String], env: &Env) -> std::io::Result<std::process::Child> {
    spawn_outside_job(bin, args, env).or_else(|_| spawn_quiet(bin, args, env, 0x0000_0008 | 0x0000_0200)) // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
}
/// 부르는 쪽의 작업 개체(Job)에서도 빠져나온 분리 실행. Windows의 SSH 서버는 연결이 끊기면 그 연결의 작업 개체를 통째로 끝낸다.
/// 작업 개체가 빠져나가기를 허락하지 않으면 실패한다.
pub fn spawn_outside_job(bin: &str, args: &[String], env: &Env) -> std::io::Result<std::process::Child> {
    spawn_quiet(bin, args, env, 0x0000_0008 | 0x0000_0200 | 0x0100_0000) // … | CREATE_BREAKAWAY_FROM_JOB
}
/// 숨은 콘솔을 가진 자식. 부모가 죽으면 같이 끝난다(Node가 분리하지 않은 자식을 다루는 것과 같게).
pub fn spawn_hidden(bin: &str, args: &[String], env: &Env) -> std::io::Result<std::process::Child> {
    let child = spawn_quiet(bin, args, env, 0x0800_0000)?;
    crate::job::tie_to_parent(&child);
    Ok(child)
}

pub fn exec_file(bin: &str, args: &[String], opts: Opts) -> Result<String, ExecError> {
    let fail = |code| ExecError { code: Some(code), status: None, stdout: String::new(), stderr: String::new() };
    let mut cmd = Command::new(bin);
    cmd.args(args).stdin(if opts.input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(env) = opts.env {
        set_env(&mut cmd, env);
    }
    if let Some(dir) = opts.cwd {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| fail(if e.kind() == std::io::ErrorKind::NotFound { "ENOENT" } else { "EUNKNOWN" }))?;
    crate::job::tie_to_parent(&child);
    let out = Pipe::read(child.stdout.take().expect("stdout"), opts.max_buffer);
    let err = Pipe::read(child.stderr.take().expect("stderr"), opts.max_buffer);
    if let (Some(text), Some(mut stdin)) = (opts.input.map(str::to_string), child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = std::io::Write::write_all(&mut stdin, text.as_bytes());
        });
    }
    let started = Instant::now();
    let mut status = None;
    // execFileSync처럼: 자식이 끝나고 파이프도 닫혀야 끝. 시간·출력 상한에 닿으면 직접 자식만 끝내고 파이프는 더 기다리지 않는다
    // (손자가 파이프를 쥐고 있어도 돌아온다).
    let failed = loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(s) => status = s,
                Err(_) => return Err(fail("EUNKNOWN")),
            }
        }
        if out.over.load(Ordering::SeqCst) || err.over.load(Ordering::SeqCst) {
            break Some("ENOBUFS");
        }
        if status.is_some() && out.done.load(Ordering::SeqCst) && err.done.load(Ordering::SeqCst) {
            break None;
        }
        if opts.timeout.is_some_and(|t| started.elapsed() > t) {
            break Some("ETIMEDOUT");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    if failed.is_some() && status.is_none() {
        let _ = child.kill();
        status = child.wait().ok();
    }
    let status = status.and_then(|s| s.code());
    let (stdout, stderr) = (out.text(), err.text());
    if failed.is_some() || status != Some(0) {
        return Err(ExecError { code: failed, status, stdout, stderr });
    }
    Ok(stdout)
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn cmd(script: &str, timeout: Option<Duration>, max_buffer: usize) -> (Result<String, ExecError>, Duration) {
        let started = Instant::now();
        let r = exec_file("cmd", &["/d".into(), "/c".into(), script.into()], Opts { env: None, timeout, max_buffer, cwd: None, input: None });
        (r, started.elapsed())
    }

    // cmd를 끝내도 손자(ping)가 stdout 파이프를 쥐고 있다. execFileSync처럼 시간 상한에서 돌아와야 한다.
    #[test]
    fn timeout_does_not_wait_for_a_grandchild_holding_the_pipe() {
        let (r, took) = cmd("ping -n 12 127.0.0.1", Some(Duration::from_secs(1)), 1 << 20);
        assert_eq!(r.err().and_then(|e| e.code), Some("ETIMEDOUT"));
        assert!(took < Duration::from_secs(4), "{took:?}");
    }

    #[test]
    fn a_finished_child_whose_grandchild_holds_the_pipe_also_times_out() {
        let (r, took) = cmd("start /b ping -n 12 127.0.0.1", Some(Duration::from_secs(1)), 1 << 20);
        assert_eq!(r.err().and_then(|e| e.code), Some("ETIMEDOUT"));
        assert!(took < Duration::from_secs(4), "{took:?}");
    }

    #[test]
    fn output_over_the_limit_fails_at_once() {
        let (r, took) = cmd("for /l %i in (1,1,100000) do @echo xxxxxxxxxxxxxxxx", Some(Duration::from_secs(60)), 1000);
        assert_eq!(r.err().and_then(|e| e.code), Some("ENOBUFS"));
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    // 분리 실행한 프로세스가 부르는 쪽의 출력 파이프를 쥐지 않아야 한다. 도우미 시험을 자식으로 띄워 확인한다.
    #[test]
    fn a_detached_grandchild_does_not_hold_the_callers_pipe() {
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let mut env: Env = std::env::vars().collect();
        env.insert("TERRARIUM_TEST_DETACH".into(), "1".into());
        let started = Instant::now();
        let out = exec_file(&exe, &["--exact".into(), "port::exec::tests::helper_detach".into(), "--nocapture".into()], Opts { input: None, env: Some(&env), timeout: Some(Duration::from_secs(8)), max_buffer: 1 << 20, cwd: None });
        assert!(out.is_ok(), "{:?}", out.err().map(|e| (e.code, e.status)));
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[test]
    fn helper_detach() {
        if std::env::var("TERRARIUM_TEST_DETACH").is_err() {
            return;
        }
        block_handle_inheritance();
        let env: Env = std::env::vars().collect();
        spawn_detached("ping", &["-n".into(), "12".into(), "127.0.0.1".into()], &env).unwrap();
    }

    // agy는 명령마다 작업 개체를 만들고 명령이 끝나면 안의 것을 모두 끝낸다. 빠져나가는 것은 허락한다(0x2800, 문제 113).
    #[test]
    fn a_detached_run_outlives_the_job_of_the_command_that_started_it() {
        let t = crate::app::testing::Temp::new("작업 개체");
        let (go, pid) = (t.path("go"), t.path("pid"));
        let job = crate::job::Job::with_flags(0x2000 | 0x0800).unwrap();
        let mut helper = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "port::exec::tests::helper_in_a_job"])
            .envs([("TERRARIUM_TEST_JOB_GO", &go), ("TERRARIUM_TEST_JOB_PID", &pid)])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        job.assign(&helper).unwrap();
        std::fs::write(&go, "").unwrap();
        assert!(helper.wait().unwrap().success());
        let left: u32 = std::fs::read_to_string(&pid).unwrap().parse().unwrap();
        job.terminate();
        std::thread::sleep(Duration::from_millis(300));
        let alive = crate::job::process_alive(left);
        let _ = Command::new("taskkill").args(["/f", "/pid", &left.to_string()]).output();
        assert!(alive, "분리한 실행이 명령의 작업 개체와 함께 끝났다");
    }

    #[test]
    fn helper_in_a_job() {
        let Ok(go) = std::env::var("TERRARIUM_TEST_JOB_GO") else { return };
        while !std::path::Path::new(&go).exists() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let env: Env = std::env::vars().collect();
        let child = spawn_detached("ping", &["-n".into(), "30".into(), "127.0.0.1".into()], &env).unwrap();
        std::fs::write(&env["TERRARIUM_TEST_JOB_PID"], child.id().to_string()).unwrap();
    }

    // 두 단계: 중간 자식(파이프)이 분리 실행을 띄운다. 중간 자식에게 부른 쪽의 출력 핸들이 넘어가면 손자가 그것을 쥔다.
    // 도우미 A는 실제 실행 파일의 main처럼 동작한다(helper_outer).
    #[test]
    fn a_detached_process_two_hops_down_does_not_hold_the_callers_pipe() {
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let mut env: Env = std::env::vars().collect();
        env.insert("TERRARIUM_TEST_OUTER".into(), "1".into());
        let started = Instant::now();
        let out = exec_file(&exe, &["--exact".into(), "port::exec::tests::helper_outer".into(), "--nocapture".into()], Opts { input: None, env: Some(&env), timeout: Some(Duration::from_secs(8)), max_buffer: 1 << 20, cwd: None });
        assert!(out.is_ok(), "{:?}", out.err().map(|e| (e.code, e.status)));
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[test]
    fn helper_outer() {
        if std::env::var("TERRARIUM_TEST_OUTER").is_err() {
            return;
        }
        // 실행 파일의 main이 처음에 하는 일
        block_handle_inheritance();
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let mut env: Env = std::env::vars().collect();
        env.remove("TERRARIUM_TEST_OUTER");
        env.insert("TERRARIUM_TEST_DETACH".into(), "1".into());
        let out = exec_file(&exe, &["--exact".into(), "port::exec::tests::helper_detach".into(), "--nocapture".into()], Opts { env: Some(&env), ..Default::default() });
        assert!(out.is_ok());
    }

    // 부모가 죽으면 분리하지 않은 자식도 끝나야 한다(Node의 libuv 작업 객체와 같게).
    #[test]
    fn a_tied_child_dies_with_its_parent() {
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let mut env: Env = std::env::vars().collect();
        env.insert("TERRARIUM_TEST_TIE".into(), "1".into());
        let out = exec_file(&exe, &["--exact".into(), "port::exec::tests::helper_tie".into(), "--nocapture".into()], Opts { input: None, env: Some(&env), timeout: Some(Duration::from_secs(20)), max_buffer: 1 << 20, cwd: None }).ok().expect("도우미");
        let pid: u32 = out.split("tied=").nth(1).and_then(|s| s.split_whitespace().next()).and_then(|s| s.parse().ok()).expect("pid");
        std::thread::sleep(Duration::from_millis(500));
        assert!(!crate::job::process_alive(pid), "자식 {pid}이 살아 있다");
    }

    #[test]
    fn helper_tie() {
        if std::env::var("TERRARIUM_TEST_TIE").is_err() {
            return;
        }
        let env: Env = std::env::vars().collect();
        block_handle_inheritance();
        let child = spawn_hidden("ping", &["-n".into(), "30".into(), "127.0.0.1".into()], &env).unwrap();
        println!("tied={}", child.id());
    }

    #[test]
    fn exit_code_output_and_missing_program() {
        let (r, _) = cmd("echo out& echo err>&2& exit 3", None, 1 << 20);
        let e = r.err().expect("실패");
        assert_eq!((e.status, e.code, e.stdout.trim(), e.stderr.trim()), (Some(3), None, "out", "err"));
        assert_eq!(cmd("echo ok", None, 1 << 20).0.ok().map(|s| s.trim().to_string()), Some("ok".into()));
        let missing = exec_file("no-such-program-terrarium", &[], Opts::default());
        assert_eq!(missing.err().and_then(|e| e.code), Some("ENOENT"));
    }
}