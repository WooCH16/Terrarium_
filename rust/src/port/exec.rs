//! 바깥 프로그램 실행(Node의 execFileSync에 해당): 셸 없이 인자 배열로, 시간 상한과 출력 상한을 두고, 실패하면 종료 코드·stdout·stderr를 돌려준다.
use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Stdio};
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

fn reader(mut r: impl Read + Send + 'static, max: usize) -> std::thread::JoinHandle<(Vec<u8>, bool)> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        let mut over = false;
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            if out.len() + n > max {
                over = true;
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
        (out, over)
    })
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
    let out = reader(child.stdout.take().expect("stdout"), opts.max_buffer);
    let err = reader(child.stderr.take().expect("stderr"), opts.max_buffer);
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.code(),
            Ok(None) => {}
            Err(_) => return Err(fail("EUNKNOWN")),
        }
        if opts.timeout.is_some_and(|t| started.elapsed() > t) {
            timed_out = true;
            let _ = child.kill();
            break child.wait().ok().and_then(|s| s.code());
        }
        if out.is_finished() && err.is_finished() {
            break child.wait().ok().and_then(|s| s.code());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let (stdout, over_out) = out.join().unwrap_or_default();
    let (stderr, over_err) = err.join().unwrap_or_default();
    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    if over_out || over_err {
        let _ = child.kill();
        return Err(ExecError { code: Some("ENOBUFS"), status, stdout, stderr });
    }
    if timed_out {
        return Err(ExecError { code: Some("ETIMEDOUT"), status, stdout, stderr });
    }
    if status != Some(0) {
        return Err(ExecError { code: None, status, stdout, stderr });
    }
    Ok(stdout)
}
