//! worker/pi-ask.js 중 agy 워커가 쓰는 부분: 결정으로 보이는 명령 가려내기, package.json 의존성, 오퍼레이터에게 묻기.
//! pi-ask.js는 Pi 확장이라 JavaScript로 남는다. 두 벌이 어긋나지 않는지는 무작위 대조(scripts/parity/fuzz-ask.mjs)로 본다.
//! 승인(auto_approve)은 곧 실행이므로, 판단이 갈리면 막거나 묻는 쪽으로 기운다.
use crate::jsx::{js_str, js_trim};
use crate::port::exec::{env_get, Env};
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

const MAX_ANSWER_BYTES: u64 = 16 * 1024;
const POLL_MS: f64 = 2000.0;
const STALE_LOCK: Duration = Duration::from_secs(10);

/// 자바스크립트의 \s(공백·줄바꿈). Rust의 \s와 U+FEFF·U+0085에서 다르다.
pub const JS_WS: &str = r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

static SEGMENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&&|\|\||[;|\n]").expect("regex"));
static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("\"[^\"]*\"|'[^']*'|[^{JS_WS}]+")).expect("regex"));
static GROUPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[;|&\n(){}`]").expect("regex"));
static SH_FLAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^-[A-Za-z]*c$").expect("regex"));
static CMD_FLAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:/{1,2}[A-Za-z])*?/{1,2}[CcKk]").expect("regex"));
static FILE_FLAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^-[Ff]([Ii]([Ll]([Ee])?)?)?$").expect("regex"));
static ASSIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*=").expect("regex"));
static EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.(exe|cmd|bat|ps1)$").expect("regex"));
// 원본은 대소문자를 가리지 않는다(ASCII): 소문자로 바꾼 글에 대고 본다
static TEST_PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|[\\/])(tests?|__tests__|specs?)([\\/]|$)|\.(test|spec)\.[a-z0-9]+$|_test\.(go|py|rb)$|(^|[\\/])test_[^\\/]*\.py$").expect("regex"));
static ISSUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[1-9][0-9]*$").expect("regex"));

/// path.win32.basename
pub fn win_basename(path: &str) -> &str {
    let b = path.as_bytes();
    let start = if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() { 2 } else { 0 };
    let rest = path[start..].trim_end_matches(['/', '\\']);
    rest.rsplit(['/', '\\']).next().unwrap_or("")
}

fn unquote(t: &str) -> &str {
    let b = t.as_bytes();
    let quoted = b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && b[b.len() - 1] == b[0];
    if quoted { &t[1..t.len() - 1] } else { t }
}

/// 홑 &를 명령을 나누는 줄바꿈으로 바꾼다. 출력 돌리기(2>&1, &>)의 &는 그대로 둔다.
fn split_ampersands(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut i, mut plain) = (0, 0);
    while i < b.len() {
        if b[i] == b'&' && b.get(i + 1) == Some(&b'&') {
            i += 2;
            continue;
        }
        if b[i] == b'&' && (i == 0 || b[i - 1] != b'>') && b.get(i + 1) != Some(&b'>') {
            out.push_str(&text[plain..i]);
            out.push('\n');
            plain = i + 1;
        }
        i += 1;
    }
    out.push_str(&text[plain..]);
    out
}

fn plain_args<'a>(args: &[&'a str], value_flags: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        if value_flags.contains(&a) {
            i += 2;
            continue;
        }
        if !a.starts_with('-') {
            out.push(a);
        }
        i += 1;
    }
    out
}

fn manager_verbs(bin: &str) -> Option<&'static [&'static str]> {
    Some(match bin {
        "npm" => &["install", "i", "add", "isntall"],
        "pnpm" | "bun" => &["add", "install", "i"],
        "yarn" | "cargo" | "poetry" => &["add"],
        "gem" | "conda" => &["install"],
        "composer" => &["require"],
        "go" => &["get"],
        _ => return None,
    })
}

/// 명령 한 줄에서 결정으로 보이는 것. 없으면 None. 돌려주는 값: { category, command }
/// 셸마다 나누는 법이 달라 다섯 가지로 나눠 보고, 하나라도 결정으로 보이면 묻는다(pi-ask.js와 같은 순서).
pub fn classify_command(command: Option<&Value>) -> Option<Value> {
    let text = match command {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    classify_text(&text, 0)
}
fn classify_text(text: &str, depth: usize) -> Option<Value> {
    classify_in(SEGMENTS.split(text), depth)
        .or_else(|| classify_in(SEGMENTS.split(&split_ampersands(text)), depth))
        .or_else(|| classify_in(split_outside_quotes(text, false).into_iter(), depth))
        .or_else(|| classify_in(split_outside_quotes(text, true).into_iter(), depth))
        .or_else(|| classify_in(GROUPS.split(text), depth))
}
const MAX_DEPTH: usize = 3;
/// 명령을 통째로 넘겨받는 셸이면 넘겨받는 명령. 어디부터 명령인지 모르면 몇 가지를 낸다.
fn handed_over(bin: &str, args: &[&str]) -> Vec<String> {
    let mut list = args.to_vec();
    match bin {
        "bash" | "sh" | "dash" | "zsh" | "ksh" | "cmd" => {
            let flag: &Regex = if bin == "cmd" { &CMD_FLAG } else { &SH_FLAG };
            let Some(at) = args.iter().position(|a| flag.is_match(a)) else { return Vec::new() };
            list = args[at + 1..].to_vec();
            let glued = if bin == "cmd" { &args[at][flag.find(args[at]).map_or(0, |m| m.end())..] } else { "" };
            if !glued.is_empty() {
                list.insert(0, glued);
            }
        }
        "powershell" | "pwsh" => list.truncate(args.iter().position(|a| FILE_FLAG.is_match(a)).unwrap_or(args.len())), // 뒤는 스크립트의 인자다
        "wsl" | "env" | "eval" | "iex" | "invoke-expression" => {}
        _ => return Vec::new(),
    }
    let mut out = Vec::new();
    for i in 0..list.len() {
        if list[i].starts_with('-') {
            continue;
        }
        out.push(unquote(&list[i..].join(" ")).to_string());
        // 깃발 바로 뒤는 그 깃발의 값일 수 있어 하나 더 본다
        if i == 0 || !list[i - 1].starts_with('-') || out.len() == 4 {
            break;
        }
    }
    out
}
/// 따옴표 밖의 기호에서만 나눈다. escapes면 \와 `로 이스케이프한 글자도 뺀다.
fn split_outside_quotes(text: &str, escapes: bool) -> Vec<&str> {
    let b = text.as_bytes();
    let escape = |i: usize| escapes && matches!(b[i], b'\\' | b'`');
    let mut out = Vec::new();
    let (mut i, mut from) = (0, 0);
    while i < b.len() {
        match b[i] {
            _ if escape(i) => i += 1,
            c @ (b'"' | b'\'') => {
                let mut end = i + 1;
                while end < b.len() && b[end] != c {
                    end += if c == b'"' && escape(end) { 2 } else { 1 };
                }
                if end < b.len() {
                    i = end; // 닫히지 않은 따옴표는 그냥 글자로 본다
                }
            }
            c if matches!(c, b';' | b'|' | b'\n') || (c == b'&' && (i == 0 || b[i - 1] != b'>') && b.get(i + 1) != Some(&b'>')) => {
                out.push(&text[from..i]);
                from = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(&text[from..]);
    out
}
fn classify_in<'a>(segments: impl Iterator<Item = &'a str>, depth: usize) -> Option<Value> {
    const PIP_VALUES: [&str; 11] = ["-r", "--requirement", "-e", "--editable", "-c", "--constraint", "-i", "--index-url", "--target", "-t", "--target"];
    for seg in segments {
        let seg = js_trim(seg);
        let mut w: Vec<&str> = WORDS.find_iter(seg).map(|m| unquote(m.as_str())).collect();
        while w.first().is_some_and(|x| ASSIGN.is_match(x)) {
            w.remove(0);
        }
        if matches!(w.first(), Some(&"sudo") | Some(&"&")) {
            w.remove(0);
        }
        let Some(first) = w.first() else { continue };
        let bin = EXT.replace(&win_basename(first).to_lowercase(), "").into_owned();
        let mut rest: &[&str] = &w[1..];
        if depth < MAX_DEPTH {
            if let Some(inner) = handed_over(&bin, rest).iter().find_map(|t| classify_text(t, depth + 1)) {
                return Some(inner);
            }
        }
        let python = bin == "python" || bin == "python3" || bin == "py";
        if python && rest.first() == Some(&"-m") && rest.get(1) == Some(&"pip") {
            rest = &rest[2..];
        }
        let found = |category: &str| Some(json!({ "category": category, "command": seg }));
        let is_pip = bin == "pip" || bin == "pip3" || (python && w.get(1) == Some(&"-m"));
        if is_pip || (bin == "uv" && rest.first() == Some(&"pip")) {
            let r = if bin == "uv" { &rest[1..] } else { rest };
            if r.first() == Some(&"install") && plain_args(&r[1..], &PIP_VALUES).iter().any(|a| *a != ".") {
                return found("새 외부 패키지 설치");
            }
            continue;
        }
        if bin == "uv" && rest.first() == Some(&"add") {
            return found("새 외부 패키지 설치");
        }
        if bin == "dotnet" && rest.first() == Some(&"add") && rest.contains(&"package") {
            return found("새 외부 패키지 설치");
        }
        if let Some(verbs) = manager_verbs(&bin) {
            if rest.first().is_some_and(|v| verbs.contains(v)) && !plain_args(&rest[1..], &[]).is_empty() {
                return found("새 외부 패키지 설치");
            }
        }
        let del: Option<&[&str]> = if ["rm", "del", "erase", "rmdir", "rd", "unlink", "remove-item", "ri"].contains(&bin.as_str()) {
            Some(rest)
        } else if bin == "git" && rest.first() == Some(&"rm") {
            Some(&rest[1..])
        } else {
            None
        };
        if del.is_some_and(|d| plain_args(d, &[]).iter().any(|a| TEST_PATH.is_match(&a.to_ascii_lowercase()))) {
            return found("기존 시험 지우기");
        }
    }
    None
}

// ---- JSON.parse가 받는 글만 받아, 위 두 층의 모양만 남긴다 ----
// serde_json은 짝 없는 대리 문자·아주 큰 수·깊은 중첩을 거부한다. 거부하면 "의존성 없음"(승인)이 되므로 직접 읽는다.
#[derive(Debug, Clone, PartialEq)]
pub enum Shallow {
    Null,
    Other,
    /// 문자열(UTF-16 길이)·배열(길이): Object.keys가 자리 번호를 낸다
    Indexed(usize),
    Object(Vec<(Vec<u16>, Shallow)>),
}

struct Json<'a> {
    b: &'a [u8],
    at: usize,
}
impl Json<'_> {
    fn space(&mut self) {
        while matches!(self.b.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let hit = self.b.get(self.at) == Some(&c);
        if hit {
            self.at += 1;
        }
        hit
    }
    fn string(&mut self) -> Option<Vec<u16>> {
        if !self.eat(b'"') {
            return None;
        }
        let mut out = Vec::new();
        let mut plain = self.at;
        loop {
            let c = *self.b.get(self.at)?;
            if c == b'"' || c == b'\\' {
                out.extend(std::str::from_utf8(&self.b[plain..self.at]).ok()?.encode_utf16());
                self.at += 1;
                if c == b'"' {
                    return Some(out);
                }
                let e = *self.b.get(self.at)?;
                self.at += 1;
                out.push(match e {
                    b'"' | b'\\' | b'/' => e as u16,
                    b'b' => 8,
                    b'f' => 12,
                    b'n' => 10,
                    b'r' => 13,
                    b't' => 9,
                    b'u' => {
                        let hex = self.b.get(self.at..self.at + 4)?;
                        if !hex.iter().all(u8::is_ascii_hexdigit) {
                            return None;
                        }
                        self.at += 4;
                        u16::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?
                    }
                    _ => return None,
                });
                plain = self.at;
            } else if c < 0x20 {
                return None;
            } else {
                self.at += 1;
            }
        }
    }
    fn digits(&mut self) -> usize {
        let start = self.at;
        while self.b.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        self.at - start
    }
    /// 문자열이 아닌 낱값
    fn scalar(&mut self) -> Option<Shallow> {
        for (word, value) in [("true", Shallow::Other), ("false", Shallow::Other), ("null", Shallow::Null)] {
            if self.b[self.at..].starts_with(word.as_bytes()) {
                self.at += word.len();
                return Some(value);
            }
        }
        if self.b.get(self.at) == Some(&b'-') {
            self.at += 1;
        }
        if self.b.get(self.at) == Some(&b'0') {
            self.at += 1;
        } else if self.digits() == 0 {
            return None;
        }
        if self.b.get(self.at) == Some(&b'.') {
            self.at += 1;
            if self.digits() == 0 {
                return None;
            }
        }
        if matches!(self.b.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.b.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return None;
            }
        }
        Some(Shallow::Other)
    }
}

/// JSON.parse(text)가 성공하면 두 층까지의 모양, 실패하면 None. 재귀하지 않는다.
pub fn shallow_json(text: &str) -> Option<Shallow> {
    struct Frame {
        object: bool,
        keys: Vec<(Vec<u16>, Shallow)>,
        key: Vec<u16>,
        count: usize,
    }
    let mut p = Json { b: text.as_bytes(), at: 0 };
    let mut stack: Vec<Frame> = Vec::new();
    loop {
        // 값 하나를 읽는다. 여는 괄호면 쌓고 첫 항목으로 간다
        p.space();
        let mut value = match p.b.get(p.at)? {
            b'{' | b'[' => {
                let object = p.b[p.at] == b'{';
                p.at += 1;
                if p.eat(if object { b'}' } else { b']' }) {
                    if object { Shallow::Object(Vec::new()) } else { Shallow::Indexed(0) }
                } else {
                    let mut frame = Frame { object, keys: Vec::new(), key: Vec::new(), count: 0 };
                    if object {
                        frame.key = p.string()?;
                        if !p.eat(b':') {
                            return None;
                        }
                    }
                    stack.push(frame);
                    continue;
                }
            }
            b'"' => Shallow::Indexed(p.string()?.len()),
            _ => p.scalar()?,
        };
        // 다 읽은 값을 담고, 닫히는 괄호를 따라 올라간다
        loop {
            let depth = stack.len();
            let Some(frame) = stack.last_mut() else {
                p.space();
                return (p.at == p.b.len()).then_some(value);
            };
            frame.count += 1;
            if frame.object && depth <= 2 {
                let key = std::mem::take(&mut frame.key);
                match frame.keys.iter_mut().find(|(k, _)| *k == key) {
                    Some(slot) => slot.1 = value,
                    None => frame.keys.push((key, value)),
                }
            }
            if p.eat(b',') {
                if frame.object {
                    frame.key = p.string()?;
                    if !p.eat(b':') {
                        return None;
                    }
                }
                break;
            }
            if !p.eat(if frame.object { b'}' } else { b']' }) {
                return None;
            }
            let done = stack.pop()?;
            value = if done.object { Shallow::Object(done.keys) } else { Shallow::Indexed(done.count) };
        }
    }
}

/// Object.keys의 순서: 자리 번호 모양이 먼저(오름차순), 나머지는 들어온 순서
fn object_keys(v: &Shallow) -> Vec<Vec<u16>> {
    match v {
        Shallow::Indexed(n) => (0..*n).map(|i| i.to_string().encode_utf16().collect()).collect(),
        Shallow::Object(entries) => {
            let index = |k: &[u16]| String::from_utf16(k).ok().and_then(|s| s.parse::<u32>().ok().filter(|n| *n != u32::MAX && n.to_string() == s));
            let mut numbers: Vec<(u32, Vec<u16>)> = entries.iter().filter_map(|(k, _)| index(k).map(|n| (n, k.clone()))).collect();
            numbers.sort_by_key(|x| x.0);
            numbers.into_iter().map(|x| x.1).chain(entries.iter().filter(|(k, _)| index(k).is_none()).map(|(k, _)| k.clone())).collect()
        }
        _ => Vec::new(),
    }
}

fn dep_keys(text: &str) -> Option<Vec<Vec<u16>>> {
    let j = shallow_json(text)?;
    let mut out: Vec<Vec<u16>> = Vec::new();
    for name in ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"] {
        let name: Vec<u16> = name.encode_utf16().collect();
        let Shallow::Object(entries) = &j else { continue };
        let Some((_, v)) = entries.iter().find(|(k, _)| *k == name) else { continue };
        for key in object_keys(v) {
            if !out.contains(&key) {
                out.push(key);
            }
        }
    }
    Some(out)
}

/// package.json에 새 의존성을 더하면 그 이름들, 아니면 None.
pub fn added_dependencies(path: &str, before: Option<&str>, after: &str) -> Option<Vec<String>> {
    if win_basename(path).to_lowercase() != "package.json" {
        return None;
    }
    let a = dep_keys(after)?;
    let b = dep_keys(before.unwrap_or("{}")).unwrap_or_default();
    let added: Vec<String> = a.into_iter().filter(|k| !b.contains(k)).map(|k| String::from_utf16_lossy(&k)).collect();
    (!added.is_empty()).then_some(added)
}

// ---- 오퍼레이터에게 묻기 ----
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Text(String),
    None,
    Limit,
}

/// Number(글) > 0 이면 그 값
fn positive(env: &Env, name: &str) -> Option<f64> {
    let t = js_trim(env_get(env, name)?);
    let v = match t.get(..2).map(str::to_ascii_lowercase).as_deref() {
        Some("0x") => u64::from_str_radix(&t[2..], 16).ok().map(|n| n as f64),
        Some("0o") => u64::from_str_radix(&t[2..], 8).ok().map(|n| n as f64),
        Some("0b") => u64::from_str_radix(&t[2..], 2).ok().map(|n| n as f64),
        _ if t == "Infinity" || t == "+Infinity" => Some(f64::INFINITY),
        _ if t.bytes().all(|c| c.is_ascii_digit() || b".eE+-".contains(&c)) => t.parse::<f64>().ok(),
        _ => None,
    };
    v.filter(|v| *v > 0.0)
}

fn millis(ms: f64) -> Duration {
    Duration::from_millis(ms.clamp(0.0, 1e12) as u64)
}

/// Number(글)의 pid가 살아 있는가(process.kill(pid, 0))
fn alive(text: &str) -> bool {
    let t = js_trim(text);
    if t.is_empty() {
        return true; // 0: 윈도우에서는 자기 자신
    }
    match t.parse::<f64>() {
        Ok(n) if n == 0.0 => true,
        Ok(n) if n > 0.0 && n.fract() == 0.0 && n <= i32::MAX as f64 => crate::job::process_alive(n as u32),
        _ => false,
    }
}

fn take_lock(lock: &str, until: Instant, poll: Duration) -> std::io::Result<bool> {
    if let Some(parent) = Path::new(lock).parent() {
        std::fs::create_dir_all(parent)?;
    }
    loop {
        match std::fs::create_dir(lock) {
            Ok(()) => {
                std::fs::write(format!("{lock}/pid"), std::process::id().to_string())?;
                return Ok(true);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        let stale = match std::fs::read(format!("{lock}/pid")) {
            Ok(pid) => !alive(&String::from_utf8_lossy(&pid)),
            Err(_) => std::fs::symlink_metadata(lock).and_then(|m| m.modified()).is_ok_and(|at| SystemTime::now().duration_since(at).is_ok_and(|age| age > STALE_LOCK)),
        };
        if stale {
            let _ = std::fs::remove_dir_all(lock);
            continue;
        }
        if Instant::now() >= until {
            return Ok(false);
        }
        std::thread::sleep(poll);
    }
}

pub struct Asker {
    ask_file: String,
    prefix: String,
    issue: String,
    wait: Duration,
    poll: Duration,
    pub limit: f64,
    state: Option<String>,
    /// 한 번에 하나씩 묻는다. 안의 값은 지금까지 물은 횟수.
    count: Mutex<f64>,
}

impl Asker {
    pub fn new(env: &Env) -> Asker {
        let text = |name: &str| env_get(env, name).cloned().unwrap_or_default();
        Asker {
            ask_file: text("HARNESS_ASK_FILE"),
            prefix: text("HARNESS_ANSWER_PREFIX"),
            issue: text("HARNESS_WORKER_ISSUE"),
            wait: millis(positive(env, "HARNESS_ASK_WAIT_MS").unwrap_or(30.0 * 60.0 * 1000.0)),
            poll: millis(positive(env, "HARNESS_ASK_POLL_MS").unwrap_or(POLL_MS)),
            limit: positive(env, "HARNESS_ASK_LIMIT").unwrap_or(3.0),
            state: Some(text("HARNESS_ASK_STATE")).filter(|s| !s.is_empty()),
            count: Mutex::new(0.0),
        }
    }

    pub fn ask(&self, kind: &str, text: &str) -> std::io::Result<Answer> {
        let mut count = self.count.lock().unwrap_or_else(|e| e.into_inner());
        if self.ask_file.is_empty() || self.prefix.is_empty() || !ISSUE.is_match(&self.issue) {
            return Ok(Answer::None);
        }
        let until = Instant::now() + self.wait;
        let Some(state) = &self.state else { return self.exchange(&mut count, kind, text, until) };
        let lock = format!("{state}/lock");
        if !take_lock(&lock, until, self.poll)? {
            return Ok(Answer::None);
        }
        *count = std::fs::read_to_string(format!("{state}/count")).ok().and_then(|s| js_trim(&s).parse::<f64>().ok()).filter(|n| !n.is_nan()).unwrap_or(0.0);
        let result = self.exchange(&mut count, kind, text, until);
        let _ = std::fs::remove_dir_all(&lock);
        result
    }

    fn exchange(&self, count: &mut f64, kind: &str, text: &str, until: Instant) -> std::io::Result<Answer> {
        if *count >= self.limit {
            return Ok(Answer::Limit);
        }
        *count += 1.0;
        if let Some(state) = &self.state {
            std::fs::write(format!("{state}/count"), count.to_string())?;
        }
        let id = format!("{}-{}", std::process::id(), count);
        let answer_file = format!("{}{id}.md", self.prefix);
        let _ = std::fs::remove_file(&answer_file); // 같은 번호의 옛 답은 이번 답이 아니다
        if let Some(parent) = Path::new(&self.ask_file).parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = format!("{}.{}.tmp", self.ask_file, std::process::id());
        std::fs::write(&tmp, ["## 질문 번호", &id, "", "## 종류", kind, "", "## 이슈 번호", &self.issue, "", "## 질문", js_trim(text), ""].join("\n"))?;
        std::fs::rename(&tmp, &self.ask_file)?;
        let result = (|| loop {
            if let Ok(meta) = std::fs::symlink_metadata(&answer_file) {
                if !meta.is_file() || meta.len() > MAX_ANSWER_BYTES {
                    let _ = std::fs::remove_file(&answer_file);
                    return Ok(Answer::None);
                }
                let bytes = std::fs::read(&answer_file)?;
                let answer = js_trim(&String::from_utf8_lossy(&bytes)).to_string();
                let _ = std::fs::remove_file(&answer_file);
                if !answer.is_empty() {
                    return Ok(Answer::Text(answer));
                }
            }
            if Instant::now() >= until {
                return Ok(Answer::None);
            }
            std::thread::sleep(self.poll);
        })();
        let _ = std::fs::remove_file(&self.ask_file);
        result
    }
}

pub const FALLBACK: &str = "고르지 말고 워크트리의 .harness/worker-question.md에 `## 이슈 번호`와 `## 질문`을 쓰고 작업을 끝내라(결과 파일은 쓰지 않는다). 오퍼레이터가 답한 뒤 다시 부른다.";
pub const ASK_DESCRIPTION: &str = "이슈가 정하지 않은 갈림길(목표·완료 기준이 두 가지로 읽혀 동작이 달라짐, 기준끼리 부딪히거나 그대로는 맞출 수 없음, 이슈에 없는 새 패키지·다른 코드가 쓰는 함수·인자·파일 형식 바꾸기·기존 시험 지우기가 필요함)에서 고르지 말고 이 도구로 오퍼레이터에게 묻는다. 답이 올 때까지 기다렸다가 결정을 돌려준다.";

pub fn tool_text(r: &Answer, limit: f64) -> String {
    match r {
        Answer::Text(a) => format!("오퍼레이터 결정:\n{a}\n\n이 결정대로 계속한다. 같은 것을 다시 묻지 않는다."),
        Answer::Limit => format!("이번 실행의 질문 한도({limit}번)에 닿았다. 더 묻지 않는다. {FALLBACK}"),
        Answer::None => format!("오퍼레이터의 답을 받지 못했다. {FALLBACK}"),
    }
}
/// 첫 줄이 `허용`으로 시작하면 실행한다.
pub fn allowed(r: &Answer) -> bool {
    let Answer::Text(a) = r else { return false };
    a.split('\n').map(js_trim).find(|l| !l.is_empty()).is_some_and(|l| l.starts_with("허용"))
}
pub fn permission_question(found: &str) -> String {
    format!("{found}\n\n이슈에 없는 결정이라 실행 전에 허용을 묻는다. 첫 줄에 `허용` 또는 `거부`와 이유를 적어 답한다.")
}
pub fn refusal(found: &str, r: &Answer) -> String {
    match r {
        Answer::Text(a) => format!("오퍼레이터가 허용하지 않았다: {a}"),
        _ => format!("이슈에 없는 결정({})이라 오퍼레이터의 허용 없이는 실행하지 않는다. 이 명령 없이 하거나, {FALLBACK}", found.split(':').next().unwrap_or("")),
    }
}
pub fn command_found(c: &Value) -> String {
    format!("{}: 워커가 다음 명령을 실행하려 한다.\n`{}`", js_str(c.get("category")), js_str(c.get("command")))
}
pub fn dependency_found(path: &str, added: &[String]) -> String {
    format!("새 외부 패키지 설치: 워커가 {path}에 의존성을 더하려 한다: {}", added.join(", "))
}
