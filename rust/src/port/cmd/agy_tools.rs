//! agy로 도는 윗 역할(코디네이터, 오퍼레이터와 그 어드바이저)이 쓰는 것(ADR 0025, 0026): 가드에 묻는 훅, 승인한 명령을 돌리는 실행기, MCP 도구(찾기·어드바이저), 상태줄.
//! 모두 agy가 띄운다. agy에는 키와 진짜 홈을 이름으로 보이지 않고 한 변수에 담아 넘기며(`hide`), 여기서 되돌린다(`restore`).
use crate::jsx::get;
use crate::policy::{is_secret_file_name, tokenize};
use crate::port::agy::allowed_env;
use crate::port::exec::{node_bin, Env};
use crate::port::launch::fwd;
use crate::port::model_exec::launcher;
use crate::{guard, job};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::Path;

const CARRIED: &str = "HARNESS_CARRIED_ENV";
const HOMES: [&str; 2] = ["USERPROFILE", "HOME"];
const TEMPS: [&str; 2] = ["TEMP", "TMP"];
/// 가짜 홈 안의 임시 폴더. agy는 임시 폴더 안의 파일을 권한 없이 읽는다(T9 5차): 진짜 임시 폴더를 알리지 않는다
pub fn temp_of(home: &str) -> String {
    format!("{home}/temp")
}
/// 승인한 명령을 돌리는 명령의 이름
pub const RUN: &str = "agy-run";
pub const GUARD: &str = "agy-coordinator-guard";
pub const MCP: &str = "agy-coordinator-mcp";
pub const STATUS: &str = "agy-coordinator-status";
/// 확인용으로 일부러 고장 낸 훅
pub const BROKEN: &str = "agy-broken-hook";
const SERVER: &str = "mcp_terrarium_";

/// agy에 줄 환경: 허용 목록과 가짜 홈, 그 안의 임시 폴더(만들어 두었을 때). 나머지(API 키, 진짜 홈)는 이름을 감춰 agy가 키로 로그인하지 않게 한다.
pub fn hide(env: &Env, home: &str) -> Env {
    let temp = temp_of(home);
    let mut ours: Vec<(&str, &str)> = HOMES.iter().map(|h| (*h, home)).collect();
    if Path::new(&temp).is_dir() {
        ours.extend(TEMPS.iter().map(|t| (*t, temp.as_str())));
    }
    let mut child = allowed_env(env);
    child.retain(|k, _| !ours.iter().any(|(o, _)| k.eq_ignore_ascii_case(o)) && k != CARRIED);
    let set: Map<String, Value> = env.iter().filter(|(k, _)| !child.contains_key(*k) && *k != CARRIED).map(|(k, v)| (k.clone(), json!(v))).collect();
    let unset: Vec<&str> = ours.iter().map(|(o, _)| *o).filter(|h| !env.keys().any(|k| k.eq_ignore_ascii_case(h))).collect();
    child.insert(CARRIED.into(), json!({ "set": set, "unset": unset }).to_string());
    for (name, value) in &ours {
        child.insert(name.to_string(), value.to_string());
    }
    // 대화가 도는 동안 확인한 버전이 바뀌지 않게 한다
    child.insert("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "1".into());
    child
}
/// hide가 감춘 것을 이 프로세스에 되돌린다. 없으면 아무것도 하지 않는다. 스레드를 띄우기 전에 부른다.
fn restore() {
    let Some(carried) = std::env::var(CARRIED).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
    for name in carried["unset"].as_array().into_iter().flatten().filter_map(Value::as_str).chain([CARRIED, "AGY_CLI_DISABLE_AUTO_UPDATE"]) {
        std::env::remove_var(name);
    }
    for (k, v) in carried["set"].as_object().into_iter().flatten() {
        std::env::set_var(k, v.as_str().unwrap_or_default());
    }
}
fn arg<'a>(argv: &'a [String], name: &str) -> Option<&'a str> {
    argv.iter().position(|a| a == name).and_then(|i| argv.get(i + 1)).map(String::as_str)
}
fn this_exe() -> String {
    std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).unwrap_or_default()
}

// ---- 훅 ----
/// PowerShell의 작은따옴표 글. 둥근 따옴표도 PowerShell에서는 작은따옴표라 함께 겹쳐 쓴다.
fn quoted(s: &str) -> String {
    let inner: String = s.chars().flat_map(|c| std::iter::repeat_n(c, if "'‘’‚‛".contains(c) { 2 } else { 1 })).collect();
    format!("'{inner}'")
}
/// 가드는 명령을 낱말로 나눠 판정하는데 agy는 PowerShell로 돌린다(쉼표, #, 둥근 따옴표를 다르게 읽는다).
/// 그래서 판정한 낱말 그대로 셸 없이, 실행 폴더에서 도는 명령으로 바꿔 쓴다.
fn rewritten(command: &str, exe: &str, run: &str) -> Result<String, String> {
    let (tokens, unsafe_) = tokenize(command);
    // 큰따옴표, 빈 낱말, 끝의 역슬래시는 Windows PowerShell 5.1이 프로그램에 그대로 넘기지 못한다.
    // --%는 따옴표로 감싸도 "뒤를 해석하지 말고 넘겨라"로 읽힌다
    let broken = |t: &String| t.is_empty() || t == "--%" || t.contains('"') || t.ends_with('\\') || t.chars().any(|c| c.is_control() && c != '\n' && c != '\t');
    if unsafe_ || tokens.is_empty() || tokens.iter().any(broken) {
        return Err("이 명령은 낱말을 그대로 넘길 수 없다. 낱말 안의 큰따옴표, 빈 낱말, 끝의 역슬래시, --%를 빼라. 긴 글은 파일에 쓰고 --body-file로 넘긴다.".into());
    }
    let words: Vec<String> = tokens.iter().map(|t| quoted(t)).collect();
    Ok(format!("& {} {RUN} {} {}", quoted(exe), quoted(run), words.join(" ")))
}

/// agy의 도구 호출을 Claude Code 훅과 같은 모양으로. Err는 가드에 묻지 않고 막을 이유, Ok(None)은 물을 것이 없는 도구.
fn asked(name: &str, args: &Value, alone: bool) -> Result<Option<(&'static str, Value)>, String> {
    let text = |k: &str| get(args, k).and_then(Value::as_str).filter(|s| !s.is_empty());
    let on = |k: &str| get(args, k).is_some_and(|v| v == &json!(true) || v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")));
    // agy의 작업 폴더는 실행 폴더가 아니다: 상대 경로는 가드가 본 곳과 여는 곳이 달라진다
    let whole = |p: &str| matches!(p.as_bytes(), [d, b':', b'/' | b'\\', ..] if d.is_ascii_alphabetic());
    let path = |k: &str| text(k).filter(|p| whole(p)).ok_or_else(|| "절대 경로를 적어라(예: C:/…).".to_string());
    Ok(Some(match name {
        "read_file" => ("Read", json!({ "file_path": path("Path")? })),
        "write_file" => ("Write", json!({ "file_path": path("Path")?, "content": text("Content").unwrap_or("") })),
        "edit_file" => {
            let both = (get(args, "Target").and_then(Value::as_str), get(args, "Replacement").and_then(Value::as_str));
            let (Some(old), Some(new)) = both else { return Err("고칠 글(Target)과 바꿀 글(Replacement)을 알 수 없다. 파일 전체를 write_file로 써라.".into()) };
            ("Edit", json!({ "file_path": path("Path")?, "old_string": old, "new_string": new }))
        }
        "run_command" => {
            if on("BypassSandbox") || on("IsDaemon") {
                return Err("BypassSandbox와 IsDaemon은 쓰지 않는다. 빼고 다시 불러라.".into());
            }
            ("Bash", json!({ "command": text("CommandLine").ok_or("명령이 없다.")? }))
        }
        // 뒤에서 도는 명령 보기와 끝내기. 입력을 넣는 것은 판정할 수 없어 막는다
        "manage_task" => {
            let action = args.as_object().into_iter().flatten().find(|(k, _)| k.eq_ignore_ascii_case("action")).and_then(|(_, v)| v.as_str());
            return if matches!(action, Some("list" | "status" | "kill")) { Ok(None) } else { Err("manage_task는 list, status, kill만 쓴다.".into()) };
        }
        _ => match (name.strip_prefix(SERVER), alone) {
            (Some("grep"), _) => {
                let mut input = json!({ "pattern": text("pattern").unwrap_or(""), "path": path("path")? });
                if let Some(g) = text("glob") {
                    input["glob"] = json!(g);
                }
                ("Grep", input)
            }
            (Some("find"), _) => ("Glob", json!({ "pattern": text("pattern").unwrap_or("*"), "path": path("path")? })),
            (Some("ls"), _) => ("Glob", json!({ "pattern": "*", "path": path("path")? })),
            (Some("advisor"), false) => ("Agent", json!({ "subagent_type": "advisor", "description": text("description"), "prompt": text("prompt").ok_or("어드바이저에게 넘길 글이 없다.")? })),
            _ => return Err(format!("이 세션이 쓸 수 없는 도구다({name}).")),
        },
    }))
}

/// 어드바이저 도구가 없는 세션: 어드바이저 자신과, 어드바이저를 명령(ask-advisor)으로 부르는 오퍼레이터
fn alone(argv: &[String]) -> bool {
    arg(argv, "--agent").or(arg(argv, "--role")).is_some()
}
/// Ok: 승인(바꿔 쓸 인자가 있으면 그것), Err: 막을 이유
fn judge(payload: &Value, argv: &[String], exe: &str) -> Result<Option<Value>, String> {
    let call = get(payload, "toolCall").ok_or("도구 호출을 알 수 없다.")?;
    let name = get(call, "name").and_then(Value::as_str).unwrap_or("");
    let empty = json!({});
    let args = get(call, "args").filter(|a| a.is_object()).unwrap_or(&empty);
    let agent = arg(argv, "--agent");
    let Some((tool, tool_input)) = asked(name, args, alone(argv))? else { return Ok(None) };
    let config = arg(argv, "--config").ok_or("가드 설정이 없다.")?;
    let run = config.strip_suffix("/harness.json").ok_or("가드 설정의 자리가 올바르지 않다.")?;
    let mut input = json!({ "hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": tool_input, "cwd": run });
    if let Some(a) = agent {
        input["agent_type"] = json!(a);
    }
    if let Some(m) = arg(argv, "--model") {
        input["terrarium_model"] = json!(m);
    }
    let mut who = vec!["--config".to_string(), config.into(), "--confined".into()];
    for flag in ["--role", "--handoff", "--issue", "--base-handoff"] {
        who.extend(arg(argv, flag).into_iter().flat_map(|v| [flag.to_string(), v.to_string()]));
    }
    let r = guard::run(&who, &input.to_string(), false);
    if r.code != 0 {
        return Err(r.stderr.trim().to_string());
    }
    if tool != "Bash" {
        return Ok(None);
    }
    rewritten(input["tool_input"]["command"].as_str().unwrap_or(""), exe, run).map(|c| Some(json!({ "CommandLine": c })))
}

pub fn guard_main(argv: &[String]) -> i32 {
    restore();
    let answer = std::panic::catch_unwind(|| {
        let mut raw = Vec::new();
        std::io::stdin().read_to_end(&mut raw).map_err(|e| e.to_string())?;
        let payload: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
        judge(&payload, argv, &this_exe())
    })
    .unwrap_or_else(|_| Err("안전장치가 판단하지 못했다(내부 오류).".into()));
    let line = match answer {
        Ok(None) => json!({ "decision": "auto_approve" }),
        Ok(Some(overwrite)) => json!({ "decision": "auto_approve", "overwrite": overwrite }),
        Err(reason) => json!({ "decision": "deny", "reason": reason }),
    };
    println!("{line}");
    0
}
/// 확인용으로 일부러 고장 낸 훅: 부른 도구를 적고 죽는다
pub fn broken_main(argv: &[String]) -> i32 {
    let mut raw = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut raw);
    let name = serde_json::from_slice::<Value>(&raw).ok().and_then(|p| p.pointer("/toolCall/name").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
    if let Some(file) = argv.first() {
        use std::io::Write;
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(file).and_then(|mut f| writeln!(f, "{name}"));
    }
    1
}

/// 가드가 승인한 낱말을 셸 없이 실행 폴더에서 그대로 돌린다: agy-run <실행 폴더> <프로그램> <인자…>
pub fn run_main(argv: &[String]) -> i32 {
    restore();
    let env = super::process_env();
    let [run, program, rest @ ..] = argv else { return 2 };
    let (bin, pre) = match program.as_str() {
        "node" => (node_bin(), Vec::new()),
        "gh" | "git" => launcher(program, &env).map_or((program.clone(), Vec::new()), |l| (l.bin, l.args)),
        _ => {
            eprintln!("node, gh, git만 돌린다: {program}");
            return 2;
        }
    };
    match std::process::Command::new(&bin).args(pre).args(rest).current_dir(run).spawn() {
        Ok(mut child) => {
            job::tie_to_parent(&child);
            child.wait().ok().and_then(|s| s.code()).unwrap_or(1)
        }
        Err(e) => {
            eprintln!("{program}을 띄우지 못했습니다: {e}");
            127
        }
    }
}

// ---- 찾기 ----
const MAX_FOUND: usize = 300;
const MAX_SEEN: usize = 50_000;
const MAX_FILE: u64 = 2 * 1024 * 1024;

/// 파일 이름 모양(`*`, `**`, `?`)을 정규식으로. `/`가 없으면 이름만, 있으면 찾는 폴더부터의 경로와 맞춘다.
fn shape(glob: &str) -> Result<(Regex, bool), String> {
    let glob = glob.replace('\\', "/");
    let mut re = String::from("(?i)^");
    let mut rest = glob.as_str();
    while let Some(c) = rest.chars().next() {
        let (piece, used) = if rest.starts_with("**/") { ("(?:.*/)?".into(), 3) } else if rest.starts_with("**") { (".*".into(), 2) } else {
            (match c { '*' => "[^/]*".to_string(), '?' => "[^/]".into(), c => regex::escape(&c.to_string()) }, c.len_utf8())
        };
        re.push_str(&piece);
        rest = &rest[used..];
    }
    re.push('$');
    Ok((Regex::new(&re).map_err(|e| e.to_string())?, glob.contains('/')))
}
/// 아래의 파일을 이름 순서로 본다. 링크는 따라가지 않고, `.git`·`node_modules`와 비밀값 파일은 건너뛴다. see가 false면 멈춘다.
fn walk(root: &str, see: &mut dyn FnMut(&str, &str) -> bool) {
    let mut seen = 0;
    let mut todo = vec![fwd(root).trim_end_matches('/').to_string()];
    while let Some(dir) = todo.pop() {
        let mut names: Vec<(String, std::fs::FileType)> = std::fs::read_dir(format!("{dir}/")).into_iter().flatten().flatten().filter_map(|e| Some((e.file_name().to_string_lossy().into_owned(), e.file_type().ok()?))).collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, kind) in names {
            let path = format!("{dir}/{name}");
            seen += 1;
            if seen > MAX_SEEN {
                return;
            }
            if kind.is_dir() && name != ".git" && name != "node_modules" {
                todo.push(path);
            } else if kind.is_file() && !is_secret_file_name(&name) && !see(&path, &name) {
                return;
            }
        }
    }
}
fn listed(mut found: Vec<String>, none: &str) -> String {
    if found.len() > MAX_FOUND {
        found.truncate(MAX_FOUND);
        found.push(format!("(앞의 {MAX_FOUND}개만. 범위를 좁혀라)"));
    }
    if found.is_empty() { none.into() } else { found.join("\n") }
}
fn wanted(shape: &Option<(Regex, bool)>, root: &str, path: &str, name: &str) -> bool {
    shape.as_ref().is_none_or(|(re, whole)| re.is_match(if *whole { path.strip_prefix(root).unwrap_or(path).trim_start_matches('/') } else { name }))
}
fn find(pattern: &str, root: &str) -> Result<String, String> {
    let (root, shape) = (fwd(root).trim_end_matches('/').to_string(), Some(shape(pattern)?));
    let mut found = Vec::new();
    walk(&root, &mut |path, name| {
        if wanted(&shape, &root, path, name) {
            found.push(path.to_string());
        }
        found.len() <= MAX_FOUND
    });
    Ok(listed(found, "(없음)"))
}
fn grep(pattern: &str, root: &str, glob: Option<&str>) -> Result<String, String> {
    let re = Regex::new(pattern).map_err(|e| format!("정규식이 올바르지 않다: {e}"))?;
    let shape = glob.map(shape).transpose()?;
    let root = fwd(root).trim_end_matches('/').to_string();
    let mut found = Vec::new();
    let mut look = |path: &str, _: &str| {
        if std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_FILE) {
            let bytes = std::fs::read(path).unwrap_or_default();
            if !bytes.contains(&0) {
                for (i, line) in String::from_utf8_lossy(&bytes).lines().enumerate().filter(|(_, l)| re.is_match(l)) {
                    found.push(format!("{path}:{}: {}", i + 1, line.trim().chars().take(300).collect::<String>()));
                }
            }
        }
        found.len() <= MAX_FOUND
    };
    if Path::new(&root).is_file() {
        look(&root, "");
    } else {
        walk(&root, &mut |path, name| !wanted(&shape, &root, path, name) || look(path, name));
    }
    Ok(listed(found, "(없음)"))
}
fn ls(root: &str) -> Result<String, String> {
    let mut names: Vec<String> = std::fs::read_dir(root).map_err(|e| e.to_string())?.flatten().map(|e| e.file_name().to_string_lossy().into_owned() + if e.file_type().is_ok_and(|t| t.is_dir()) { "/" } else { "" }).collect();
    names.sort();
    Ok(listed(names, "(빈 폴더)"))
}

// ---- MCP ----
/// 도구 이름들. alone이면 어드바이저를 부르지 못한다.
pub fn tools(alone: bool) -> Vec<&'static str> {
    if alone { vec!["grep", "find", "ls"] } else { vec!["grep", "find", "ls", "advisor"] }
}
fn described(name: &str) -> Value {
    let (text, fields): (&str, &[(&str, &str, bool)]) = match name {
        "grep" => ("파일 내용을 정규식으로 찾는다. 결과는 경로:줄: 내용.", &[("pattern", "정규식", true), ("path", "찾을 폴더나 파일의 절대 경로", true), ("glob", "파일 이름 모양(예: *.md, src/**/*.js)", false)]),
        "find" => ("파일을 이름으로 찾는다.", &[("pattern", "파일 이름 모양(예: *.md, src/**/*.js)", true), ("path", "찾을 폴더의 절대 경로", true)]),
        "ls" => ("폴더 안의 이름을 본다.", &[("path", "폴더의 절대 경로", true)]),
        _ => ("어드바이저를 한 번 부르고 그 마지막 답을 돌려받는다. 지침의 \"Agent 도구, subagent_type: advisor\"가 이것이다. 몇 분 걸릴 수 있다.", &[("description", "무슨 일인지 한 줄", true), ("prompt", "어드바이저에게 넘길 글 전부", true)]),
    };
    let properties: Map<String, Value> = fields.iter().map(|(k, d, _)| (k.to_string(), json!({ "type": "string", "description": d }))).collect();
    let required: Vec<&str> = fields.iter().filter(|f| f.2).map(|f| f.0).collect();
    json!({ "name": name, "description": text, "inputSchema": { "type": "object", "properties": properties, "required": required } })
}
fn answer(message: &Value, alone: bool, advise: &dyn Fn(&str) -> Result<String, String>) -> Option<Value> {
    let id = message.get("id")?;
    let params = message.get("params");
    let ok = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
    Some(match message.get("method").and_then(Value::as_str).unwrap_or("") {
        "initialize" => ok(json!({ "protocolVersion": params.and_then(|p| get(p, "protocolVersion")).cloned().unwrap_or(json!("2025-03-26")), "capabilities": { "tools": {} }, "serverInfo": { "name": "terrarium", "version": "1" } })),
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({ "tools": tools(alone).into_iter().map(described).collect::<Vec<_>>() })),
        "tools/call" => {
            let name = params.and_then(|p| get(p, "name")).and_then(Value::as_str).unwrap_or("");
            let text = |k: &str| params.and_then(|p| get(p, "arguments")).and_then(|a| get(a, k)).and_then(Value::as_str).unwrap_or("");
            let r = match name {
                n if !tools(alone).contains(&n) => Err(format!("없는 도구다: {n}")),
                "grep" => grep(text("pattern"), text("path"), Some(text("glob")).filter(|g| !g.is_empty())),
                "find" => find(text("pattern"), text("path")),
                "ls" => ls(text("path")),
                _ => advise(text("prompt")),
            };
            let (said, failed) = r.map_or_else(|e| (e, true), |s| (s, false));
            ok(json!({ "content": [{ "type": "text", "text": said }], "isError": failed }))
        }
        _ => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "method not found" } }),
    })
}
pub fn mcp_main(argv: &[String]) -> i32 {
    restore();
    let env = super::process_env();
    let argv = argv.to_vec();
    super::agy::serve(move |message| {
        answer(message, alone(&argv), &|prompt| super::agy_coordinator::advise(arg(&argv, "--run").unwrap_or(""), arg(&argv, "--model").unwrap_or(""), prompt, &env))
    });
    0
}

// ---- 상태줄 ----
/// 상태줄 명령: 앱이 읽을 파일(있으면)과, 이어 열 대화 번호를 적는다
pub fn status_main(argv: &[String]) -> i32 {
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let (snap, line) = crate::app::services::statusline(&raw);
    let write = |file: &str, text: &str| {
        let tmp = format!("{file}.tmp");
        let _ = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, file));
    };
    if let Some(file) = arg(argv, "--status").filter(|f| !f.is_empty()) {
        write(file, &snap.to_string());
    }
    let id = serde_json::from_str::<Value>(&raw).ok().and_then(|v| v.get("conversation_id").and_then(Value::as_str).map(str::to_string)).filter(|id| !id.is_empty());
    if let (Some(id), Some(file)) = (id, arg(argv, "--conversation")) {
        if std::fs::read_to_string(file).ok().as_deref() != Some(id.as_str()) {
            write(file, &id);
        }
    }
    println!("{line}");
    0
}

#[cfg(test)]
#[path = "agy_tools_tests.rs"]
mod tests;
