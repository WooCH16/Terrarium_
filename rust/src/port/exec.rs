//! 바깥 프로그램 실행(Node의 execFileSync에 해당): 셸 없이 인자 배열로, 시간 상한과 출력 상한을 두고, 실패하면 종료 코드·stdout·stderr를 돌려준다.
use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct ExecError {
    /// "ETIMEDOUT", "ENOBUFS", "ENOENT" 같은 코드(종료 코드로 실패했으면 없음)
    pub code: Option<&'static str>,
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub struct Opts<'a> {
    pub env: Option<&'a HashMap<String, String>>,
    pub timeout: Option<Duration>,
    pub max_buffer: usize,
}
impl Default for Opts<'_> {
    fn default() -> Self {
        // execFileSync의 기본 출력 상한
        Opts { env: None, timeout: None, max_buffer: 1024 * 1024 }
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

pub fn exec_file(bin: &str, args: &[String], opts: Opts) -> Result<String, ExecError> {
    let fail = |code| ExecError { code: Some(code), status: None, stdout: String::new(), stderr: String::new() };
    let mut cmd = Command::new(bin);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(env) = opts.env {
        cmd.env_clear().envs(env);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| fail(if e.kind() == std::io::ErrorKind::NotFound { "ENOENT" } else { "EUNKNOWN" }))?;
    let out = Pipe::read(child.stdout.take().expect("stdout"), opts.max_buffer);
    let err = Pipe::read(child.stderr.take().expect("stderr"), opts.max_buffer);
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
        let r = exec_file("cmd", &["/d".into(), "/c".into(), script.into()], Opts { env: None, timeout, max_buffer });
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