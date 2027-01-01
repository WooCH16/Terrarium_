//! worker/agy-guard.mjs(agy 워커의 PreToolUse 훅), worker/agy-mcp.mjs(ask_operator), compact-notice.mjs.
use crate::guard;
use crate::jsx::{get, js_str, truthy};
use crate::port::agy::AGY_DIRS;
use crate::port::ask::*;
use crate::port::exec::Env;
use crate::port::host::Host;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

// ---- agy-guard ----
static TRAILING: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("[.{JS_WS}]+$")).expect("regex"));

/// 경로를 푸는 두 방식. Literal은 원본(Node: \\?\ 를 붙여 이름을 글자 그대로), Win32는 실제로 열 때처럼(이름 끝의 점·공백을 뗀다).
/// 둘 다 통과해야 승인한다: 원본이 막는 것은 모두 막고, `out-link./a`처럼 점 하나로 링크를 숨기는 길도 막는다.
#[derive(Clone, Copy)]
enum Reading {
    Literal,
    Win32,
}
const READINGS: [Reading; 2] = [Reading::Literal, Reading::Win32];

/// 있는 가장 가까운 상위까지 링크를 풀어, 링크를 거친 바깥 쓰기를 잡는다.
fn real(path: &str, reading: Reading) -> String {
    let start = guard::resolve(path);
    let mut rest: Vec<String> = Vec::new();
    let mut cur = start.clone();
    loop {
        let opened = match reading {
            Reading::Literal if cur.as_bytes().get(1) == Some(&b':') => format!(r"\\?\{cur}"),
            _ => cur.clone(),
        };
        if let Ok(real) = crate::port::launch::real_path(&opened) {
            return rest.iter().fold(real, |acc, seg| format!("{}\\{seg}", acc.trim_end_matches('\\')));
        }
        let Some((parent, name)) = guard::split_parent(&cur) else { return start };
        rest.insert(0, name);
        cur = parent;
    }
}
fn climbs(rel: &str) -> bool {
    rel == ".." || rel.starts_with("..\\")
}
fn inside(root: &str, path: &str) -> bool {
    READINGS.iter().all(|&reading| {
        let rel = guard::relative(&real(root, reading), &real(path, reading));
        !climbs(&rel) && !guard::is_rooted(&rel)
    })
}
fn write_refusal(path: Option<&Value>, worktree: &str) -> Option<&'static str> {
    let Some(path) = path.and_then(Value::as_str).filter(|p| !p.is_empty()) else { return Some("쓸 경로를 알 수 없다.") };
    let guarded = |s: &str| {
        let name = TRAILING.replace(s.split(':').next().unwrap_or(""), "").to_lowercase();
        name == ".git" || name == ".claude" || AGY_DIRS.contains(&name.as_str())
    };
    let target = guard::resolve_from(worktree, path);
    READINGS.iter().find_map(|&reading| {
        let rel = guard::relative(&real(worktree, reading), &real(&target, reading));
        if rel.is_empty() || climbs(&rel) || guard::is_rooted(&rel) {
            return Some("작업 폴더 밖에는 쓰지 않는다.");
        }
        rel.split(['\\', '/']).any(guarded).then_some(".git, .claude와 agy 설정 폴더(.agents 등)는 고치지 않는다.")
    })
}

/// 막을 이유, 두면 None. Err는 판단하지 못한 이유(Node의 오류 코드나 이름).
fn judge(payload: &Value, worktree: Option<&str>, read_roots: &[String], asker: &Asker) -> Result<Option<String>, String> {
    let name = get(payload, "toolCall").and_then(|c| get(c, "name")).and_then(Value::as_str).unwrap_or("");
    let empty = Value::Object(Map::new());
    let args = get(payload, "toolCall").and_then(|c| get(c, "args")).filter(|a| !a.is_null()).unwrap_or(&empty);
    let arg = |k: &str| get(args, k);
    let folder = || worktree.ok_or_else(|| "ERR_INVALID_ARG_TYPE".to_string());
    let permit = |found: String| -> Result<Option<String>, String> {
        let r = asker.ask("허용 여부", &permission_question(&found)).map_err(|_| "Error".to_string())?;
        Ok((!allowed(&r)).then(|| refusal(&found, &r)))
    };
    let say = |m: &str| Ok(Some(m.to_string()));
    if name == "read_file" || name == "view_file" {
        let Some(path) = arg("Path").and_then(Value::as_str).filter(|p| !p.is_empty()) else { return say("읽을 경로를 알 수 없다.") };
        let worktree = folder()?;
        let target = guard::resolve_from(worktree, path);
        let ok = std::iter::once(worktree).chain(read_roots.iter().map(String::as_str)).any(|root| inside(root, &target));
        return if ok { Ok(None) } else { say("작업 폴더 밖은 읽지 않는다.") };
    }
    if name == "call_mcp_tool" && arg("ServerName").and_then(Value::as_str) == Some("terrarium") && arg("ToolName").and_then(Value::as_str) == Some("ask_operator") {
        return Ok(None);
    }
    if name == "run_command" {
        if arg("BypassSandbox") == Some(&Value::Bool(true)) || arg("BypassSandbox").is_some_and(|v| js_str(Some(v)).to_lowercase() == "true") {
            return say("샌드박스 밖 실행은 하지 않는다.");
        }
        return match classify_command(arg("CommandLine")) {
            Some(c) => permit(command_found(&c)),
            None => Ok(None),
        };
    }
    if name == "write_file" || name == "edit_file" {
        // 원본처럼 경로 모양을 먼저 본다(작업 폴더 인자가 없으면 그때 오류)
        if arg("Path").and_then(Value::as_str).is_none_or(str::is_empty) {
            return say("쓸 경로를 알 수 없다.");
        }
        let worktree = folder()?;
        if let Some(no) = write_refusal(arg("Path"), worktree) {
            return say(no);
        }
        let shown = arg("Path").and_then(Value::as_str).unwrap_or("");
        let path = guard::resolve_from(worktree, shown);
        // `package.json.`·`package.json::$DATA`도 윈도우에서는 그 파일이다: 원본은 놓치지만 여기서는 묻는다
        let file = TRAILING.replace(win_basename(&path).split(':').next().unwrap_or(""), "").to_lowercase();
        if file != "package.json" {
            return Ok(None);
        }
        let before = std::fs::read(&path).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
        let mut after = arg("Content").and_then(Value::as_str).map(str::to_string);
        if name == "edit_file" {
            let parts = (before.as_deref(), arg("Target").and_then(Value::as_str), arg("Replacement").and_then(Value::as_str));
            let (Some(old), Some(target), Some(replacement)) = parts else { return say("package.json을 고친 결과를 확인할 수 없다. 파일 전체를 써라.") };
            if !old.contains(target) {
                return say("package.json을 고친 결과를 확인할 수 없다. 파일 전체를 써라.");
            }
            after = Some(old.replacen(target, replacement, 1));
        }
        let added = after.and_then(|a| added_dependencies("package.json", before.as_deref(), &a));
        return match added {
            Some(added) => permit(dependency_found(shown, &added)),
            None => Ok(None),
        };
    }
    say("이 워커가 쓸 수 없는 도구다. 파일 읽기·쓰기·고치기, 명령 실행, ask_operator만 쓴다.")
}

pub fn guard_main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let mut raw = Vec::new();
    let reason = std::io::stdin()
        .read_to_end(&mut raw)
        .map_err(|_| "Error".to_string())
        .and_then(|_| serde_json::from_str::<Value>(&String::from_utf8_lossy(&raw)).map_err(|_| "SyntaxError".to_string()))
        .and_then(|payload| judge(&payload, argv.first().map(String::as_str), argv.get(1..).unwrap_or(&[]), &Asker::new(env)))
        .unwrap_or_else(|code| Some(format!("안전장치가 판단하지 못했다({code}).")));
    let line = match reason {
        Some(reason) => json!({ "decision": "deny", "reason": reason }),
        None => json!({ "decision": "auto_approve" }),
    };
    host.write(&line.to_string());
    Ok(0)
}

// ---- agy-mcp ----
fn reply(line: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn handle(message: &Value, asker: &Asker) -> Option<Value> {
    let id = message.as_object().and_then(|m| m.get("id"))?;
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params");
    let ok = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
    let no = |code: i64, text: &str| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text } });
    Some(match method {
        "initialize" => {
            let mut result = Map::new();
            if let Some(v) = params.and_then(|p| get(p, "protocolVersion")) {
                result.insert("protocolVersion".into(), v.clone());
            }
            result.insert("capabilities".into(), json!({ "tools": {} }));
            result.insert("serverInfo".into(), json!({ "name": "terrarium", "version": "1" }));
            ok(Value::Object(result))
        }
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({ "tools": [{ "name": "ask_operator", "description": ASK_DESCRIPTION, "inputSchema": {
            "type": "object",
            "properties": { "question": { "type": "string", "description": "정해지지 않은 것, 고를 수 있는 것(가, 나 …)과 각각 무엇이 달라지는지, 권하는 것과 이유" } },
            "required": ["question"],
            "additionalProperties": false,
        } }] })),
        "tools/call" => {
            if params.and_then(|p| get(p, "name")).and_then(Value::as_str) != Some("ask_operator") {
                return Some(no(-32602, "unknown tool"));
            }
            let question = params.and_then(|p| get(p, "arguments")).and_then(|a| get(a, "question")).filter(|q| !q.is_null()).map(|q| js_str(Some(q))).unwrap_or_default();
            let r = asker.ask("질문", &question).unwrap_or(Answer::None);
            ok(json!({ "content": [{ "type": "text", "text": tool_text(&r, asker.limit) }] }))
        }
        _ => no(-32601, "method not found"),
    })
}

pub fn mcp_main(_argv: &[String], env: &Env, _host: &mut dyn Host) -> Result<i32, String> {
    let asker = Asker::new(env);
    serve(move |message| handle(message, &asker));
    Ok(0)
}
/// 표준 입출력의 MCP 서버: 한 줄에 JSON 하나. tools/call은 답이 늦을 수 있어 저마다 스레드에서 한다.
pub(super) fn serve(handle: impl Fn(&Value) -> Option<Value> + Send + Sync + 'static) {
    let handle = Arc::new(handle);
    let busy = Arc::new(AtomicUsize::new(0));
    let on_line = |line: &str| {
        // JSON.parse처럼 짝 없는 서로게이트가 든 줄에도 답한다(답이 없으면 부른 쪽이 끝없이 기다린다)
        let Some(message) = crate::port::observer::parse_line(line) else { return };
        // 답을 기다리는 동안에도 ping에는 답해야 한다
        if message.get("method").and_then(Value::as_str) != Some("tools/call") {
            if let Some(response) = handle(&message) {
                reply(&response);
            }
            return;
        }
        let (handle, busy) = (handle.clone(), busy.clone());
        busy.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            if let Some(response) = handle(&message) {
                reply(&response);
            }
            busy.fetch_sub(1, Ordering::SeqCst);
        });
    };
    // readline의 줄 끝: \n, \r\n, \r, U+2028, U+2029
    let mut pending: Vec<u8> = Vec::new();
    let mut input = std::io::stdin().lock();
    let mut chunk = [0u8; 4096];
    loop {
        let n = input.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        pending.extend_from_slice(&chunk[..n]);
        while let Some((end, width)) = line_end(&pending) {
            let line: Vec<u8> = pending.drain(..end + width).take(end).collect();
            on_line(&String::from_utf8_lossy(&line));
        }
    }
    if !pending.is_empty() {
        on_line(&String::from_utf8_lossy(&pending));
    }
    // 입력이 닫히면 끝낸다. 바로 답할 수 있는 것만 잠깐 기다린다
    for _ in 0..20 {
        if busy.load(Ordering::SeqCst) == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
/// (줄 끝의 자리, 줄 끝 문자의 길이). \r\n은 앞의 \r에서 빈 줄 하나가 더 생기지만 빈 줄은 무시된다.
fn line_end(b: &[u8]) -> Option<(usize, usize)> {
    (0..b.len()).find_map(|i| match b[i] {
        b'\n' | b'\r' => Some((i, 1)),
        0xE2 if b.get(i + 1) == Some(&0x80) && matches!(b.get(i + 2), Some(0xA8 | 0xA9)) => Some((i, 3)),
        _ => None,
    })
}

// ---- compact-notice ----
pub fn notice_text(config: Option<&Value>) -> String {
    let mut lines: Vec<String> = [
        "[하네스 알림] 방금 대화 컴팩션이 일어났다. 코디네이터 규칙의 \"압축 후 검증\"을 지금 한다.",
        "1. 보존 노트와 기록 문서를 다시 읽고, 보존 항목이 모두 남았는지 확인한다. 찾지 못한 항목은 추측으로 채우지 않는다.",
        "2. 사용자에게 하는 다음 답은 반드시 아래 셋 중 한 줄로 시작한다(사용자가 무슨 말을 했든):",
        "   컴팩션 복구: 완료 (완료 / 일부 누락 / 복구 실패 중 완료)",
        "   컴팩션 복구: 일부 누락 — <빠진 항목> (완료 / 일부 누락 / 복구 실패 중 일부 누락)",
        "   컴팩션 복구: 복구 실패 — <이유> (완료 / 일부 누락 / 복구 실패 중 복구 실패)",
        "   보존 노트 파일이 없으면 \"컴팩션 복구: 일부 누락 — 보존 노트 없음\"이다.",
    ]
    .map(str::to_string)
    .to_vec();
    let issues = config.and_then(|c| get(c, "issuesClone"));
    let project = config.and_then(|c| get(c, "projectName"));
    if truthy(issues) && truthy(project) {
        lines.push(format!("보존 노트: {}/records/{}-보존.md", js_str(issues), js_str(project)));
        lines.push(format!("기록 문서: {}/records/{}.md", js_str(issues), js_str(project)));
    }
    lines.join("\n")
}

pub fn notice_main(argv: &[String], _env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let config = argv.iter().position(|a| a == "--config").and_then(|i| argv.get(i + 1)).and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    host.write(&notice_text(config.as_ref()));
    Ok(0)
}
