//! app/lib/terminal.mjs: 실행 폴더에서 claude를 의사 터미널(ConPTY)로 띄우고 입출력을 화면의 xterm과 잇는다.
//! ConPTY는 원본의 node-pty와 같게 만든다: 생성 옵션 0(커서를 이어받지 않아 시작할 때 화면을 비운다, win32 입력 모드 없음),
//! 표준 핸들 비움, 같은 따옴표 규칙. 옵션을 고정한 라이브러리(portable-pty)는 화면과 입력이 원본과 달라 쓰지 않는다.
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use terrarium_harness::port::model_exec::Utf8Stream;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, InitializeProcThreadAttributeList, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, INFINITE,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

pub const TOOLS: &str = "Bash Write Edit Read Glob Grep Agent TodoWrite Skill CronCreate CronList CronDelete";
/// 앱을 Claude Code 안에서 띄우면 따라오는 세션 표지. 그대로 넘기면 코디네이터가 자식 세션이 되어 대화가 남지 않는다.
const SESSION_MARKERS: [&str; 15] = ["CLAUDECODE", "CLAUDE_PID", "CLAUDE_EFFORT", "CLAUDE_PLUGIN_DATA", "CLAUDE_CODE_CHILD_SESSION", "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SESSION_ATTENDED", "CLAUDE_CODE_CHILD_NOTES_DIR", "CLAUDE_CODE_MESSAGING_SOCKET", "CLAUDE_CODE_MESSAGING_TOKEN", "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_PLUGIN_DIRS", "CLAUDE_CODE_EXECPATH", "CLAUDE_CODE_FORCE_TERMINAL_IMAGES", "CLAUDE_CODE_SSE_PORT"];

pub fn coordinator_env(env: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    env.filter(|(k, _)| !SESSION_MARKERS.contains(&k.to_uppercase().as_str())).collect()
}

pub fn is_uuid(v: &str) -> bool {
    v.len() == 36 && v.char_indices().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// 이어 열려던 대화가 없다고 하면 새 대화로 다시 띄운다. head는 터미널이 처음 낸 글.
pub fn retry_fresh(resuming: bool, head: &str) -> bool {
    resuming && head.to_lowercase().contains("no conversation found")
}

/// 화면이 보낸 크기가 말이 되는가.
pub fn valid_size(cols: u64, rows: u64) -> bool {
    (10..=500).contains(&cols) && (4..=300).contains(&rows)
}

/// model이 없으면 Claude Code가 정한 모델로 뜬다. 이어 여는 대화에도 붙인다.
pub fn coordinator_args(resume: Option<&str>, session_id: &str, settings_file: &str, model: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = ["--setting-sources", "project,local", "--allowedTools", TOOLS, "--settings", settings_file].iter().map(|a| a.to_string()).collect();
    if let Some(m) = model {
        args.extend(["--model".into(), m.to_string()]);
    }
    match resume {
        Some(id) => args.extend(["--resume".into(), id.to_string()]),
        None => args.extend(["--session-id".into(), session_id.to_string()]),
    }
    args
}

/// node-pty의 argsToCommandLine과 같은 규칙.
fn command_line(file: &str, args: &[String]) -> String {
    let mut out = String::new();
    for (index, arg) in std::iter::once(file).chain(args.iter().map(String::as_str)).enumerate() {
        if index > 0 {
            out.push(' ');
        }
        // 양 끝이 모두 따옴표면 이미 감싼 것으로 보고 더 감싸지 않는다
        let wrapped = arg.starts_with('"') && arg.ends_with('"');
        let quote = arg.is_empty() || (arg.contains(' ') || arg.contains('\t')) && arg.encode_utf16().count() > 1 && !wrapped;
        if quote {
            out.push('"');
        }
        let mut backslashes = 0;
        for c in arg.chars() {
            if c == '\\' {
                backslashes += 1;
                continue;
            }
            if c == '"' {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
            } else {
                out.push_str(&"\\".repeat(backslashes));
            }
            out.push(c);
            backslashes = 0;
        }
        if quote {
            out.push_str(&"\\".repeat(backslashes * 2));
            out.push('"');
        } else {
            out.push_str(&"\\".repeat(backslashes));
        }
    }
    out
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn environment_block(env: &[(String, String)]) -> Vec<u16> {
    let mut block: Vec<u16> = env.iter().flat_map(|(k, v)| wide(&format!("{k}={v}"))).collect();
    block.push(0);
    if block.len() == 1 {
        block.push(0);
    }
    block
}
fn coord(cols: u16, rows: u16) -> COORD {
    COORD { X: cols as i16, Y: rows as i16 }
}

/// (읽는 끝, 쓰는 끝)
fn pipe() -> Result<(OwnedHandle, OwnedHandle), String> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    unsafe {
        CreatePipe(&mut read, &mut write, None, 0).map_err(|e| e.message())?;
        Ok((OwnedHandle::from_raw_handle(read.0), OwnedHandle::from_raw_handle(write.0)))
    }
}
fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

struct Console(HPCON);
impl Drop for Console {
    fn drop(&mut self) {
        // 읽는 스레드가 남은 출력을 비우고 있어야 돌아온다
        unsafe { ClosePseudoConsole(self.0) }
    }
}

pub struct Spawned {
    console: Console,
    writer: File,
    process: OwnedHandle,
    pub pid: u32,
}

/// 의사 콘솔에 붙은 프로세스를 띄운다: (프로세스, pid)
fn start_process(console: &Console, bin: &str, args: &[String], cwd: &str, env: &[(String, String)]) -> Result<(OwnedHandle, u32), String> {
    let mut size = 0usize;
    // 첫 호출은 필요한 크기만 알려 주고 실패한다
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut size) };
    let mut space = vec![0u64; size.div_ceil(8)];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(space.as_mut_ptr().cast::<c_void>());
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    // 부모의 표준 핸들(시험의 파이프 등)을 물려주지 않는다: 의사 콘솔만 쓴다
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = list;
    let mut line = wide(&command_line(bin, args));
    let block = environment_block(env);
    let folder = wide(&cwd.replace('/', "\\"));
    let mut info = PROCESS_INFORMATION::default();
    unsafe {
        InitializeProcThreadAttributeList(Some(list), 1, None, &mut size).map_err(|e| e.message())?;
        let made = UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, Some(console.0 .0 as *const c_void), std::mem::size_of::<HPCON>(), None, None).and_then(|()| {
            CreateProcessW(PCWSTR::null(), Some(PWSTR(line.as_mut_ptr())), None, None, false, EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT, Some(block.as_ptr().cast()), PCWSTR(folder.as_ptr()), &startup.StartupInfo, &mut info)
        });
        DeleteProcThreadAttributeList(list);
        made.map_err(|e| e.message())?;
        drop(OwnedHandle::from_raw_handle(info.hThread.0));
        Ok((OwnedHandle::from_raw_handle(info.hProcess.0), info.dwProcessId))
    }
}

/// 띄운다. on_data는 읽는 스레드에서, on_exit은 기다리는 스레드에서 부른다.
pub fn spawn(
    bin: &str,
    args: &[String],
    cwd: &str,
    env: &[(String, String)],
    (cols, rows): (u16, u16),
    on_data: impl Fn(String) + Send + 'static,
    on_exit: impl FnOnce(u32) + Send + 'static,
) -> Result<Spawned, String> {
    let (input_read, input_write) = pipe()?;
    let (output_read, output_write) = pipe()?;
    let console = Console(unsafe { CreatePseudoConsole(coord(cols, rows), raw(&input_read), raw(&output_write), 0) }.map_err(|e| e.message())?);
    // 의사 콘솔이 복사해 갔으므로 우리 쪽 끝은 닫는다
    drop((input_read, output_write));
    let (process, pid) = start_process(&console, bin, args, cwd, env)?;
    let mut reader = File::from(output_read);
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut text = Utf8Stream::default();
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let chunk = text.push(&buf[..n]);
            if !chunk.is_empty() {
                on_data(chunk);
            }
        }
    });
    let waiting = process.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let mut code = 1u32;
        unsafe {
            WaitForSingleObject(raw(&waiting), INFINITE);
            let _ = GetExitCodeProcess(raw(&waiting), &mut code);
        }
        // 마지막 출력이 먼저 가도록 잠깐 뒤에 알린다
        std::thread::sleep(std::time::Duration::from_millis(150));
        on_exit(code);
    });
    Ok(Spawned { console, writer: File::from(input_write), process, pid })
}

impl Spawned {
    pub fn write(&mut self, data: &str) {
        let _ = self.writer.write_all(data.as_bytes());
    }
    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = unsafe { ResizePseudoConsole(self.console.0, coord(cols, rows)) };
    }
    /// 프로세스 트리째 끝낸다(코디네이터가 띄운 하달 대기가 남지 않게).
    pub fn stop(self) {
        if self.pid != 0 {
            use std::os::windows::process::CommandExt;
            use std::process::Stdio;
            let _ = std::process::Command::new("taskkill").args(["/PID", &self.pid.to_string(), "/T", "/F"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).status();
        }
        let _ = unsafe { TerminateProcess(raw(&self.process), 1) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // app/test/lib.test.mjs의 터미널 시험
    const ID: &str = "fbd9aa0e-63c2-4f0a-81ab-99620753943e";

    /// Rust 판은 statusline 설정 파일을 늘 넘긴다(원본은 없으면 뺐다).
    #[test]
    fn coordinator_args_match_the_readme_and_stay_interactive() {
        let args = coordinator_args(None, ID, "C:/d/coordinator-settings.json", None);
        assert_eq!(args, ["--setting-sources", "project,local", "--allowedTools", TOOLS, "--settings", "C:/d/coordinator-settings.json", "--session-id", ID]);
        assert!(!args.iter().any(|a| a == "-p" || a == "--continue"));
        let resumed = coordinator_args(Some(ID), ID, "s", None);
        assert_eq!(resumed[resumed.len() - 2..], ["--resume", ID]);
        let chosen = coordinator_args(Some(ID), ID, "s", Some("claude-opus-5-6"));
        assert_eq!(chosen[chosen.len() - 4..], ["--model", "claude-opus-5-6", "--resume", ID]);
    }

    #[test]
    fn only_a_uuid_is_a_resumable_session() {
        assert!(is_uuid(ID));
        for bad in ["--dangerously", "abc", "not-a-uuid", ""] {
            assert!(!is_uuid(bad), "{bad}");
        }
    }

    #[test]
    fn starts_fresh_when_there_is_nothing_to_resume() {
        assert!(retry_fresh(true, &format!("No conversation found with session ID: {ID}\r\n")));
        assert!(!retry_fresh(false, "No conversation found"), "새로 연 대화는 다시 띄우지 않는다");
        assert!(!retry_fresh(true, "Welcome"));
    }

    #[test]
    fn nonsense_sizes_are_ignored() {
        assert!(valid_size(120, 30));
        assert!(!valid_size(3, 2));
        assert!(!valid_size(501, 30) && !valid_size(120, 301));
    }

    #[test]
    fn coordinator_env_drops_session_markers_and_keeps_user_settings() {
        let env = [("CLAUDECODE", "1"), ("CLAUDE_CODE_CHILD_SESSION", "1"), ("claude_code_session_id", "x"), ("CLAUDE_CODE_GIT_BASH_PATH", "C:/git/bash.exe"), ("TYPESAFE_API_KEY", "k"), ("PATH", "p")];
        let out = coordinator_env(env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        let names: Vec<&str> = out.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, ["CLAUDE_CODE_GIT_BASH_PATH", "TYPESAFE_API_KEY", "PATH"]);
    }

    /// 기대값은 app/node_modules/node-pty의 argsToCommandLine이 낸 것.
    #[test]
    fn command_line_matches_node_pty() {
        let args = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(command_line("C:/n/node.exe", &[]), "C:/n/node.exe");
        assert_eq!(command_line("C:/Program Files/nodejs/node.exe", &args(&["a b", ""])), "\"C:/Program Files/nodejs/node.exe\" \"a b\" \"\"");
        assert_eq!(
            command_line("x", &args(&["say \"hi\"", "\"already quoted\"", "\"lop sided", "tail\\", "sp tail\\", "a\\\\\"b", "tab\there", "\"", " ", "Bash Write Edit", "한 글"])),
            "x \"say \\\"hi\\\"\" \\\"already quoted\\\" \"\\\"lop sided\" tail\\ \"sp tail\\\\\" a\\\\\\\\\\\"b \"tab\there\" \\\"   \"Bash Write Edit\" \"한 글\""
        );
    }

    #[test]
    fn environment_block_ends_with_double_nul() {
        assert_eq!(environment_block(&[]), vec![0, 0]);
        assert_eq!(environment_block(&[("A".into(), "1".into())]), vec![65, 61, 49, 0, 0]);
    }
}
