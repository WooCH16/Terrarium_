//! operator/background.mjs: 오래 걸리는 명령을 분리 실행하고 정해진 시간까지만 기다린다. 파일 모양은 원본과 같다.
//! 분리 실행의 명령줄은 [실행 파일, 명령 이름, --bg-…, 번호, 인자…]이다(원본은 [node, 진입 파일, …]).
use super::exec::{block_handle_inheritance, env_get, spawn_detached, spawn_hidden, spawn_outside_job, Env};
use super::launch::{fwd, handoff_running};
use super::merge::with_mutex;
use super::sys;
use crate::job::process_alive;
use crate::jsx::{get, js_str, truthy};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::time::Duration;

pub const WAITING: i32 = 8;
/// 분리 실행한 워커가 오퍼레이터의 답을 기다리는 중
pub const ASKING: i32 = 5;
/// 도는 하달과 겹쳐 시작하지 않음(결정 8-80, 8-81)
pub const OCCUPIED: i32 = 9;
/// 작업 하달의 대기 기록 이름. 도는 하달을 모두 적은 `running`도 이 파일에 있다
pub const HANDOFF_RECORD: &str = "last-wait";
/// 한 실행 폴더에서 동시에 도는 작업 하달의 수(ADR 0019). 이 PC와, 다른 컴퓨터에서 돌릴 때
pub const MOST_HERE: usize = 2;
pub const MOST_REMOTE: usize = 4;
/// 띄운 뒤 pid가 적히기까지 기다려 주는 시간
const STARTING_MS: i64 = 60 * 1000;
const DEFAULT_WAIT_MS: f64 = 9.0 * 60.0 * 1000.0;
const MAX_LIFE_MS: i64 = 8 * 60 * 60 * 1000;

pub fn is_token(t: &str) -> bool {
    t.len() == 12 && t.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
fn file_of(run: &str, token: &str) -> String {
    format!("{}/handoffs/bg/{token}.json", fwd(run))
}

pub fn wait_ms_of(env: &Env) -> f64 {
    let v = env_get(env, "HARNESS_BG_WAIT_MS").and_then(|s| {
        let t = s.trim();
        if t.is_empty() { Some(0.0) } else { t.parse::<f64>().ok() }
    });
    v.filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(DEFAULT_WAIT_MS)
}

pub fn write_bg(run: &str, token: &str, data: &Value) -> Result<(), String> {
    let f = file_of(run, token);
    fs::create_dir_all(format!("{}/handoffs/bg", fwd(run))).map_err(|e| e.to_string())?;
    let tmp = format!("{f}.{}.tmp", std::process::id());
    fs::write(&tmp, data.to_string()).map_err(|e| e.to_string())?;
    // 기다리는 쪽이 읽는 순간에는 교체가 실패할 수 있다: 잠깐 쉬고 다시
    let mut tries = 0;
    loop {
        match fs::rename(&tmp, &f) {
            Ok(()) => return Ok(()),
            Err(e) if tries < 50 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// record: 하달은 last-wait, 조사는 last-wait-research.
pub fn last_wait_file(run: &str, record: &str) -> String {
    format!("{}/handoffs/{record}.json", fwd(run))
}
pub fn write_last_wait(run: &str, record: &str, data: &Value) -> Result<(), String> {
    let f = last_wait_file(run, record);
    fs::create_dir_all(format!("{}/handoffs", fwd(run))).map_err(|e| e.to_string())?;
    fs::write(format!("{f}.tmp"), data.to_string()).map_err(|e| e.to_string())?;
    fs::rename(format!("{f}.tmp"), &f).map_err(|e| e.to_string())
}

/// 도는 작업 하달 하나
struct Live {
    token: String,
    args: Vec<String>,
    entry: Value,
}
impl Live {
    fn value(args: &[String], flag: &str) -> Option<String> {
        args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
    }
    fn issues(args: &[String]) -> Vec<String> {
        Live::value(args, "--issues").map(|l| l.split(',').map(String::from).collect()).unwrap_or_default()
    }
}
/// 아직 도는 작업 하달. 끝났거나 프로세스가 죽은 것은 뺀다. 원격 하달은 이 PC의 프로세스가 죽어도 그쪽에서 돌므로 결과를 받을 때까지 둔다. 예전 버전이 쓴 파일에는 마지막 하나만 있다.
fn live_handoffs(run: &str) -> Vec<Live> {
    let Some(last) = fs::read(last_wait_file(run, HANDOFF_RECORD)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return Vec::new() };
    let mut entries = get(&last, "running").and_then(Value::as_array).cloned().unwrap_or_default();
    if !entries.iter().any(|e| e.get("token") == last.get("token")) {
        entries.push(json!({ "token": last.get("token"), "args": last.get("args"), "startedAt": last.get("startedAt") }));
    }
    let alive = |token: &str| -> Option<bool> {
        let d = read_bg(run, token).filter(|d| !truthy(get(d, "done")))?;
        let age = sys::now_ms() - get(&d, "startedAt").and_then(Value::as_str).and_then(ms_from_iso)?;
        Some(match get(&d, "pid").and_then(Value::as_u64) {
            Some(pid) => age <= MAX_LIFE_MS && (process_alive(pid as u32) || super::remote::waited_for(run, pid).is_some()),
            None => age <= STARTING_MS,
        })
    };
    entries
        .into_iter()
        .filter_map(|entry| {
            let token = get(&entry, "token").and_then(Value::as_str).filter(|t| is_token(t) && alive(t) == Some(true))?.to_string();
            let args = get(&entry, "args").and_then(Value::as_array).map(|a| a.iter().map(|x| js_str(Some(x))).collect()).unwrap_or_default();
            Some(Live { token, args, entry })
        })
        .collect()
}
/// 지금 시작하면 안 되는 까닭과, 기다릴 하달. 괜찮으면 None.
fn overlap<'a>(run: &str, live: &'a [Live], args: &[String], most: usize) -> Option<(String, Vec<&'a Live>)> {
    let mine = Live::issues(args);
    if let Some((n, l)) = live.iter().find_map(|l| Live::issues(&l.args).into_iter().find(|n| mine.contains(n)).map(|n| (n, l))) {
        return Some((format!("이슈 #{n}은 도는 하달({})에 이미 있습니다", l.args.join(" ")), vec![l]));
    }
    if let Some(base) = Live::value(args, "--base").filter(|b| super::remote::files::is_handoff(b) && (handoff_running(run, b) || super::remote::unreceived(run, b))) {
        return Some((format!("시작 지점 {base}이 아직 돕니다"), live.iter().collect()));
    }
    (live.len() >= most).then(|| {
        let shown: Vec<String> = live.iter().map(|l| l.args.join(" ")).collect();
        (format!("하달 {}개가 이미 돕니다({}). 동시에 {most}개까지입니다", live.len(), shown.join(" / ")), live.iter().collect())
    })
}

pub fn read_bg(run: &str, token: &str) -> Option<Value> {
    serde_json::from_slice(&fs::read(file_of(run, token)).ok()?).ok()
}

/// toISOString 모양만 읽는다(이 파일들은 하네스만 쓴다).
pub fn ms_from_iso(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 24 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[23] != b'Z' {
        return None;
    }
    let n = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + n(11, 13)?) * 60 + n(14, 16)?) * 60_000 + n(17, 19)? * 1000 + n(20, 23)?)
}

pub enum Waited {
    Done { lines: Vec<String>, err_lines: Vec<String>, code: i32 },
    Dead,
    Asking(Value),
    Waiting,
}

fn done_of(d: &Value) -> Option<Waited> {
    if !truthy(get(d, "done")) {
        return None;
    }
    let list = |k: &str| get(d, k).and_then(Value::as_array).map(|a| a.iter().map(|x| js_str(Some(x))).collect()).unwrap_or_default();
    Some(Waited::Done { lines: list("lines"), err_lines: list("errLines"), code: get(d, "code").and_then(Value::as_i64).unwrap_or(0) as i32 })
}

pub fn wait_for(run: &str, token: &str, wait_ms: f64, poll_ms: u64, launcher_pid: Option<u32>) -> Waited {
    let until = sys::now_ms().saturating_add(wait_ms.min(1e15) as i64);
    let pid_of = |d: &Option<Value>| d.as_ref().and_then(|d| get(d, "pid")).and_then(Value::as_u64).filter(|p| *p != 0).map(|p| p as u32);
    loop {
        let d = read_bg(run, token);
        if let Some(d) = &d {
            if let Some(done) = done_of(d) {
                return done;
            }
            // 워커가 답을 기다리는데 답 파일이 아직 없으면 바로 알린다
            if let Some(asking) = get(d, "asking") {
                if get(asking, "answer").and_then(Value::as_str).is_some_and(|a| !Path::new(a).exists()) {
                    return Waited::Asking(asking.clone());
                }
            }
            if get(d, "startedAt").and_then(Value::as_str).and_then(ms_from_iso).is_some_and(|at| sys::now_ms() - at > MAX_LIFE_MS) {
                return Waited::Dead;
            }
        }
        let pid = pid_of(&d).or(launcher_pid);
        if let Some(pid) = pid {
            if !process_alive(pid) {
                std::thread::sleep(Duration::from_millis(500));
                let again = read_bg(run, token);
                if let Some(done) = again.as_ref().and_then(done_of) {
                    return done;
                }
                if pid_of(&again).is_some_and(|p| p != pid && process_alive(p)) {
                    continue;
                }
                return Waited::Dead;
            }
        }
        if sys::now_ms() >= until {
            return Waited::Waiting;
        }
        std::thread::sleep(Duration::from_millis(poll_ms));
    }
}

pub fn report(r: Waited, token: &str, harness_dir: &str, run: Option<&str>, write: &mut dyn FnMut(&str), write_err: &mut dyn FnMut(&str)) -> i32 {
    match r {
        Waited::Done { lines, err_lines, code } => {
            lines.iter().for_each(|l| write(l));
            err_lines.iter().for_each(|l| write_err(l));
            code
        }
        Waited::Dead => {
            write(&format!("오류: 분리 실행(대기 번호 {token})이 결과 없이 끝났습니다. 실행 폴더의 logs/와 handoffs/를 확인하세요."));
            2
        }
        Waited::Asking(a) => {
            let question = js_str(get(&a, "question"));
            let b = question.as_bytes();
            let absolute = question.starts_with('/') || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/');
            let q = if absolute { question } else { format!("{}/{question}", fwd(run.unwrap_or("."))) };
            let kind = if get(&a, "kind").and_then(Value::as_str) == Some("허용 여부") { "명령 실행 허용 여부를" } else { "결정을" };
            write(&format!(
                "질문 중: 이슈 #{} 워커가 {kind} 묻고 기다립니다 | 질문 파일: {q} | 답 파일: {} | 답을 쓴 뒤 이어서 기다리기: node {}/operator/wait-operator.mjs --wait {token}",
                js_str(get(&a, "issue")),
                js_str(get(&a, "answer")),
                fwd(harness_dir)
            ));
            ASKING
        }
        Waited::Waiting => {
            write(&format!("진행 중: 대기 번호 {token} | 이어서 기다리기: node {}/operator/wait-operator.mjs --wait {token}", fwd(harness_dir)));
            WAITING
        }
    }
}

/// 분리 실행할 대상: 지금 실행 파일 + 명령 이름. script는 last-wait에 적는 원본 진입 파일 이름.
pub struct Entry {
    pub exe: String,
    pub command: String,
    pub script: String,
}
impl Entry {
    fn argv(&self, flag: &str, token: &str, rest: &[String]) -> Vec<String> {
        [self.command.clone(), flag.to_string(), token.to_string()].into_iter().chain(rest.iter().cloned()).collect()
    }
}

fn new_token() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let mut x = now ^ (u64::from(std::process::id()) << 32) | 1;
    for _ in 0..3 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
    }
    format!("{:012x}", x & 0xffff_ffff_ffff)
}

pub struct Start<'a> {
    pub run: &'a str,
    pub harness_dir: &'a str,
    pub entry: &'a Entry,
    pub args: &'a [String],
    pub env: &'a Env,
    pub record: Option<&'a str>,
    /// 없으면 HARNESS_BG_WAIT_MS 또는 9분. 0이면 띄우자마자 대기 번호.
    pub wait_ms: Option<f64>,
    /// 참이면 부르는 쪽의 작업 개체 밖에서 띄우고, 못 띄우면 오류로 끝낸다(원격 하달)
    pub outside_job: bool,
    /// 작업 하달이면 동시에 돌 수 있는 수. 도는 하달과 겹치면 띄우지 않는다
    pub most: Option<usize>,
}

pub fn start_and_wait(s: Start, write: &mut dyn FnMut(&str)) -> Result<i32, String> {
    let token = new_token();
    let started = sys::iso_from_ms(sys::now_ms());
    let last_wait = |record: &str| write_last_wait(s.run, record, &json!({ "token": token, "script": s.entry.script, "args": s.args, "startedAt": started }));
    let begin = || write_bg(s.run, &token, &json!({ "done": false, "pid": null, "startedAt": started }));
    if let Some(most) = s.most {
        // 살피기와 자리 잡기를 한 잠금 안에서 한다: 같은 순간에 여럿을 불러도 한도를 넘지 않는다
        fs::create_dir_all(format!("{}/handoffs", fwd(s.run))).map_err(|e| e.to_string())?;
        let refused = with_mutex(&last_wait_file(s.run, HANDOFF_RECORD), || {
            let live = live_handoffs(s.run);
            if let Some((why, wait)) = overlap(s.run, &live, s.args, most) {
                return Ok(Ok(Some((why, wait.iter().map(|l| l.token.clone()).collect::<Vec<_>>()))));
            }
            let mut me = json!({ "token": token, "script": s.entry.script, "args": s.args, "startedAt": started });
            let own = json!({ "token": token, "args": s.args, "startedAt": started });
            me["running"] = live.into_iter().map(|l| l.entry).chain([own]).collect();
            Ok(begin().and_then(|()| write_last_wait(s.run, HANDOFF_RECORD, &me)).map(|()| None))
        })
        .map_err(|_| "다른 하달이 시작하는 중인지 확인하지 못했습니다. 잠시 뒤 다시 부르세요.".to_string())??;
        if let Some((why, tokens)) = refused {
            let waits: Vec<String> = tokens.iter().map(|t| format!("node {}/operator/wait-operator.mjs --wait {t}", fwd(s.harness_dir))).collect();
            write(&format!("시작하지 않음: {why}. 그 하달이 끝난 뒤 다시 부르세요 | 도는 하달 기다리기: {}", waits.join(" 또는 ")));
            return Ok(OCCUPIED);
        }
    } else {
        begin()?;
    }
    // 분리된 프로세스가 이 명령의 출력 파이프를 물려받으면 부르는 쪽이 끝을 못 본다
    block_handle_inheritance();
    let argv = s.entry.argv("--bg-launch", &token, s.args);
    let launcher = if s.outside_job {
        Some(spawn_outside_job(&s.entry.exe, &argv, s.env).map_err(|e| format!("연결이 끊겨도 도는 실행을 띄우지 못했습니다: {e}"))?)
    } else {
        spawn_detached(&s.entry.exe, &argv, s.env).ok()
    };
    if let Some(record) = s.record.filter(|_| s.most.is_none()) {
        last_wait(record)?;
    }
    let pid = launcher.as_ref().map(std::process::Child::id);
    let waited = wait_for(s.run, &token, s.wait_ms.unwrap_or_else(|| wait_ms_of(s.env)), 1000, pid);
    // 발사 프로세스의 핸들은 기다림이 끝날 때까지 쥔다(pid 재사용 방지)
    drop(launcher);
    Ok(report(waited, &token, s.harness_dir, Some(s.run), write, &mut |l| eprintln!("{l}")))
}

pub fn run_launcher(run: &str, token: &str, entry: &Entry, argv: &[String], env: &Env) -> Result<i32, String> {
    block_handle_inheritance();
    let child = spawn_detached(&entry.exe, &entry.argv("--bg-token", token, argv), env).ok();
    write_bg(run, token, &json!({ "done": false, "pid": child.map(|c| c.id()), "startedAt": sys::iso_from_ms(sys::now_ms()) }))?;
    Ok(0)
}

pub fn run_detached(run: &str, token: &str, entry: &Entry, argv: &[String], env: &Env) -> Result<i32, String> {
    write_bg(run, token, &json!({ "done": false, "pid": std::process::id(), "startedAt": sys::iso_from_ms(sys::now_ms()) }))?;
    let code = spawn_hidden(&entry.exe, &entry.argv("--bg-run", token, argv), env).ok().and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
    if !read_bg(run, token).is_some_and(|d| truthy(get(&d, "done"))) {
        let shown = code.map(|c| c.to_string()).unwrap_or_else(|| "null".into());
        write_bg(run, token, &json!({ "done": true, "pid": std::process::id(), "lines": [], "errLines": [format!("오류: 분리 실행이 결과 없이 끝났습니다(종료 코드 {shown}).")], "code": 2, "endedAt": sys::iso_from_ms(sys::now_ms()) }))?;
    }
    Ok(code.unwrap_or(2))
}

/// 명령의 출력: 그 자리에서 돌면 화면, 분리 실행의 손자면 모아서 결과 파일에.
pub struct Io {
    bg: Option<(String, String)>,
    pub lines: Vec<String>,
    pub err_lines: Vec<String>,
}
impl Io {
    pub fn console() -> Io {
        Io { bg: None, lines: Vec::new(), err_lines: Vec::new() }
    }
    fn background(run: &str, token: &str) -> Io {
        Io { bg: Some((run.into(), token.into())), lines: Vec::new(), err_lines: Vec::new() }
    }
    pub fn write(&mut self, line: &str) {
        if self.bg.is_some() {
            self.lines.push(line.to_string());
        } else {
            println!("{line}");
        }
    }
    pub fn write_err(&mut self, line: &str) {
        if self.bg.is_some() {
            self.err_lines.push(line.to_string());
        } else {
            eprintln!("{line}");
        }
    }
    fn patch(&self, f: impl FnOnce(&mut Value)) {
        let Some((run, token)) = &self.bg else { return };
        let Some(mut d) = read_bg(run, token).filter(|d| !truthy(get(d, "done"))) else { return };
        f(&mut d);
        let _ = write_bg(run, token, &d);
    }
    /// 워커의 살아 있는 질문을 대기 기록에 남기고 지운다
    pub fn on_ask(&self, info: Value) {
        self.patch(|d| d["asking"] = info);
    }
    pub fn on_answered(&self) {
        self.patch(|d| {
            d.as_object_mut().map(|o| o.shift_remove("asking"));
        });
    }
}

pub fn run_child(run: &str, token: &str, main: &mut dyn FnMut(&[String], &Env, &mut Io) -> Result<i32, String>, argv: &[String], env: &Env) -> Result<i32, String> {
    let mut io = Io::background(run, token);
    let code = match main(argv, env, &mut io) {
        Ok(c) => c,
        Err(e) => {
            io.err_lines.push(format!("오류: {}", crate::jsx::utf16_prefix(&e, 300)));
            2
        }
    };
    let pid = read_bg(run, token).and_then(|d| d.get("pid").filter(|p| !p.is_null()).cloned()).unwrap_or_else(|| json!(std::process::id()));
    write_bg(run, token, &json!({ "done": true, "pid": pid, "lines": io.lines, "errLines": io.err_lines, "code": code, "endedAt": sys::iso_from_ms(sys::now_ms()) }))?;
    Ok(code)
}

/// run-operator·run-research·run-worker의 진입점. detachable(run-worker만): `--detach yes`면 기다리지 않고 대기 번호.
pub struct CliOptions {
    pub record: Option<&'static str>,
    pub detachable: bool,
}

pub fn cli_entry(entry: &Entry, argv: &[String], env: &Env, options: CliOptions, main: &mut dyn FnMut(&[String], &Env, &mut Io) -> Result<i32, String>) -> Result<i32, String> {
    let mut argv = argv.to_vec();
    let mut detach = false;
    if options.detachable && !argv.iter().any(|a| matches!(a.as_str(), "--bg-launch" | "--bg-token" | "--bg-run")) {
        if let Some(i) = argv.iter().position(|a| a == "--detach") {
            if argv.get(i + 1).map(String::as_str) == Some("yes") {
                detach = true;
                argv.drain(i..i + 2);
            }
        }
    }
    let dir = env_get(env, "HARNESS_RUN_DIR").filter(|d| !d.is_empty()).cloned();
    let run = fwd(&dir.unwrap_or_else(|| std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()));
    for flag in ["--bg-launch", "--bg-token", "--bg-run"] {
        let Some(t) = argv.iter().position(|a| a == flag) else { continue };
        let Some(token) = argv.get(t + 1).filter(|t| is_token(t)).cloned() else {
            println!("오류: 대기 번호 모양이 올바르지 않습니다.");
            return Ok(2);
        };
        let rest: Vec<String> = argv.iter().enumerate().filter(|(i, _)| *i != t && *i != t + 1).map(|(_, a)| a.clone()).collect();
        return match flag {
            "--bg-launch" => run_launcher(&run, &token, entry, &rest, env),
            "--bg-token" => run_detached(&run, &token, entry, &rest, env),
            _ => run_child(&run, &token, main, &rest, env),
        };
    }
    let foreground = env_get(env, "HARNESS_FOREGROUND").map(String::as_str) == Some("1");
    let harness_dir = fs::read(format!("{run}/harness.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|c| c.get("harnessDir").map(|h| fwd(&js_str(Some(h)))));
    // 실행 폴더가 아니면 분리하지 않는다: main이 바로 오류를 낸다
    let Some(harness_dir) = harness_dir.filter(|_| !foreground) else {
        let mut io = Io::console();
        return main(&argv, env, &mut io);
    };
    // 다른 컴퓨터에서 돌리면 이 PC에는 받아 적는 프로세스만 뜬다
    let most = if matches!(super::remote::target_of(env), Ok(Some(_))) { MOST_REMOTE } else { MOST_HERE };
    start_and_wait(Start { run: &run, harness_dir: &harness_dir, entry, args: &argv, env, record: options.record, wait_ms: detach.then_some(0.0), outside_job: false, most: (options.record == Some(HANDOFF_RECORD)).then_some(most) }, &mut |l| println!("{l}"))
}
