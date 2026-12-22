//! operator/model-exec.mjs의 실행 부분: 실행 파일 찾기와 자식 프로세스 실행(출력은 관찰기로).
use super::exec::{env_get, new_command, node_bin, Env};
use super::observer::Observer;
use crate::jsx::posix_normalize;
use regex::Regex;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::mpsc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

pub const WORKER_TYPES: [&str; 4] = ["claude", "gemini", "muse", "opencode"];
pub const CLIS: [&str; 3] = ["pi", "agy", "claude"];
const MAX_ERR: usize = 64 * 1024;

#[derive(Debug, PartialEq)]
pub struct Launch {
    pub bin: String,
    pub args: Vec<String>,
}

pub fn is_script(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".mjs") || p.ends_with(".js")
}

static SHIM_TARGET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)"%dp0%\\([^"\r\n]+)""#).expect("regex"));

/// npm의 .cmd 셔틀 안의 실제 대상(.js 또는 .exe)을 읽어 푼다.
fn unwrap_cmd_shim(file: &str) -> Option<Launch> {
    let text = String::from_utf8_lossy(&std::fs::read(file).ok()?).into_owned();
    let target = SHIM_TARGET.captures_iter(&text).map(|c| c[1].to_string()).filter(|p| is_script(p) || p.to_ascii_lowercase().ends_with(".exe")).last()?;
    let dir = file.replace('\\', "/");
    let dir = dir.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_else(|| ".".into());
    let joined = posix_normalize(&format!("{dir}/{}", target.replace('\\', "/")));
    let abs = std::path::absolute(&joined).ok()?;
    if !abs.exists() {
        return None;
    }
    let abs = abs.to_string_lossy().into_owned();
    Some(if abs.to_ascii_lowercase().ends_with(".exe") { Launch { bin: abs, args: Vec::new() } } else { Launch { bin: node_bin(), args: vec![abs] } })
}

/// name: "pi" | "agy" | "claude". HARNESS_<NAME>_BIN → PATH의 .exe → PATH의 .cmd 셔틀.
pub fn launcher(name: &str, env: &Env) -> Option<Launch> {
    if let Some(over) = env_get(env, &format!("HARNESS_{}_BIN", name.to_uppercase())).filter(|o| !o.is_empty()) {
        if !Path::new(over).exists() {
            return None;
        }
        return Some(if is_script(over) { Launch { bin: node_bin(), args: vec![over.clone()] } } else { Launch { bin: over.clone(), args: Vec::new() } });
    }
    if Path::new(name).is_absolute() || name.contains(['\\', '/']) {
        return Path::new(name).exists().then(|| Launch { bin: name.to_string(), args: Vec::new() });
    }
    let path = env_get(env, "PATH").cloned().or_else(|| std::env::var("PATH").ok()).unwrap_or_default();
    for dir in path.split(';').filter(|d| !d.is_empty()) {
        let exe = format!("{dir}/{name}.exe");
        if Path::new(&exe).exists() {
            return Some(Launch { bin: exe, args: Vec::new() });
        }
        let cmd = format!("{dir}/{name}.cmd");
        if Path::new(&cmd).exists() {
            if let Some(l) = unwrap_cmd_shim(&cmd) {
                return Some(l);
            }
        }
    }
    None
}

/// 나뉘어 온 UTF-8 조각을 글자 경계에서 잇는다(Node의 setEncoding('utf8')과 같게).
#[derive(Default)]
pub struct Utf8Stream(Vec<u8>);
impl Utf8Stream {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.0.extend_from_slice(bytes);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.0) {
                Ok(s) => {
                    out.push_str(s);
                    self.0.clear();
                    return out;
                }
                Err(e) => {
                    let good = e.valid_up_to();
                    out.push_str(std::str::from_utf8(&self.0[..good]).expect("확인한 앞부분"));
                    match e.error_len() {
                        Some(n) => {
                            out.push('\u{FFFD}');
                            self.0.drain(..good + n);
                        }
                        None => {
                            self.0.drain(..good);
                            return out;
                        }
                    }
                }
            }
        }
    }
    pub fn finish(&mut self) -> String {
        let s = String::from_utf8_lossy(&self.0).into_owned();
        self.0.clear();
        s
    }
}

/// taskkill로 프로세스 트리를 끝낸다.
pub fn kill_tree(pid: u32) {
    let root = std::env::var("SystemRoot").ok().filter(|r| !r.is_empty()).unwrap_or_else(|| "C:\\Windows".into());
    let _ = super::exec::exec_file(
        &format!("{root}\\System32\\taskkill.exe"),
        &["/T".into(), "/F".into(), "/PID".into(), pid.to_string()],
        super::exec::Opts { timeout: Some(Duration::from_secs(5)), ..Default::default() },
    );
}

pub struct Capture<'a> {
    pub bin: &'a str,
    pub args: &'a [String],
    pub cwd: Option<&'a str>,
    pub env: Option<&'a Env>,
    pub stdin: &'a str,
    /// 0이면 제한 없음
    pub timeout_ms: u64,
}

#[derive(Default)]
pub struct Captured {
    pub code: Option<i32>,
    pub stderr: String,
    pub timed_out: bool,
    pub spawn_error: Option<String>,
}

enum Chunk {
    Out(Vec<u8>),
    Err(Vec<u8>),
}

fn pump(mut r: impl Read + Send + 'static, tx: mpsc::Sender<Chunk>, wrap: fn(Vec<u8>) -> Chunk) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 || tx.send(wrap(buf[..n].to_vec())).is_err() {
                break;
            }
        }
    });
}

/// on_pid가 Err를 내면 자식을 끝내고 그 말을 spawn_error로 낸다.
pub fn run_capture(spec: Capture, observer: &mut Observer, on_pid: Option<&mut dyn FnMut(u32) -> Result<(), String>>) -> Captured {
    let spawn_fail = |m: String| Captured { spawn_error: Some(m), ..Default::default() };
    let mut cmd = match new_command(spec.bin) {
        Ok(c) => c,
        Err(code) => return spawn_fail(format!("spawn {code}")),
    };
    cmd.args(spec.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(dir) = spec.cwd {
        cmd.current_dir(dir);
    }
    if let Some(env) = spec.env {
        crate::port::exec::set_env(&mut cmd, env);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return spawn_fail(format!("spawn {} {}", spec.bin, if e.kind() == std::io::ErrorKind::NotFound { "ENOENT".to_string() } else { e.to_string() })),
    };
    crate::job::tie_to_parent(&child);
    let pid = child.id();
    let (tx, rx) = mpsc::channel();
    pump(child.stdout.take().expect("stdout"), tx.clone(), Chunk::Out);
    pump(child.stderr.take().expect("stderr"), tx, Chunk::Err);
    let mut stdin = child.stdin.take().expect("stdin");
    let input = spec.stdin.to_string();
    std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let kill = |child: &mut std::process::Child| {
        kill_tree(pid);
        let _ = child.kill();
    };
    if let Some(f) = on_pid {
        if let Err(message) = f(pid) {
            kill(&mut child);
            let _ = child.wait();
            return spawn_fail(crate::jsx::utf16_prefix(&message, 200));
        }
    }
    let started = Instant::now();
    let mut out = Utf8Stream::default();
    let mut stderr = Vec::new();
    let mut status = None;
    let mut killed_at: Option<Instant> = None;
    let mut open = true;
    loop {
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(Chunk::Out(b)) => observer.write(&out.push(&b)),
            Ok(Chunk::Err(b)) => {
                if stderr.len() < MAX_ERR {
                    stderr.extend(b);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                open = false;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if status.is_none() {
            status = child.try_wait().ok().flatten();
        }
        if status.is_some() && !open {
            break;
        }
        match killed_at {
            None if spec.timeout_ms > 0 && started.elapsed() > Duration::from_millis(spec.timeout_ms) => {
                kill(&mut child);
                killed_at = Some(Instant::now());
            }
            // close가 오지 않으면 잠시 뒤 강제로 마무리한다
            Some(at) if at.elapsed() > Duration::from_secs(2) => break,
            _ => {}
        }
    }
    let tail = out.finish();
    if !tail.is_empty() {
        observer.write(&tail);
    }
    let timed_out = killed_at.is_some();
    let code = match status.and_then(|s| s.code()) {
        Some(c) if !(timed_out && open) => Some(c),
        _ => Some(1),
    };
    Captured { code, stderr: String::from_utf8_lossy(&stderr).into_owned(), timed_out, spawn_error: None }
}
