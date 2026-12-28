//! 이 컴퓨터 안에서만, 같은 Windows 사용자만 여는 이름 있는 파이프. 오퍼레이터 서버(server.rs)가 듣는 문이다.
//! 한쪽에서 읽으면서 동시에 쓰므로 겹친(overlapped) 입출력을 쓴다. 보통 핸들은 읽기를 기다리는 동안 쓰기도 막힌다.
use crate::job::process_alive;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Handle = *mut u8;
#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: Handle,
}
#[repr(C)]
struct SecurityAttributes {
    len: u32,
    descriptor: *mut u8,
    inherit: i32,
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateNamedPipeW(name: *const u16, open: u32, mode: u32, most: u32, out: u32, input: u32, timeout: u32, sa: *const SecurityAttributes) -> Handle;
    fn ConnectNamedPipe(pipe: Handle, o: *mut Overlapped) -> i32;
    fn ReadFile(file: Handle, buf: *mut u8, len: u32, read: *mut u32, o: *mut Overlapped) -> i32;
    fn WriteFile(file: Handle, buf: *const u8, len: u32, wrote: *mut u32, o: *mut Overlapped) -> i32;
    fn GetOverlappedResult(file: Handle, o: *mut Overlapped, moved: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(file: Handle, o: *mut Overlapped) -> i32;
    fn CreateEventW(sa: *const u8, manual: i32, initial: i32, name: *const u16) -> Handle;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    fn CloseHandle(handle: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
    fn QueryFullProcessImageNameW(process: Handle, flags: u32, name: *mut u16, len: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(pipe: Handle, pid: *mut u32) -> i32;
    fn LocalFree(memory: *mut u8) -> *mut u8;
}
#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(token: Handle, class: i32, info: *mut u8, len: u32, need: *mut u32) -> i32;
    fn ConvertSidToStringSidW(sid: *const u8, text: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: *const u16, revision: u32, out: *mut *mut u8, len: *mut u32) -> i32;
}

const PENDING: i32 = 997;
const BROKEN: i32 = 109;
const NO_DATA: i32 = 232;
const CONNECTED: i32 = 535;
const BUSY: i32 = 231;
/// 듣는 자리가 잠깐 없을 때(BUSY) 다시 해 보는 시간
const BUSY_WAIT: Duration = Duration::from_secs(5);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn ended(e: &Error) -> bool {
    matches!(e.raw_os_error(), Some(BROKEN | NO_DATA))
}

/// 겹친 입출력 하나를 끝날 때까지(limit가 있으면 그때까지) 기다린다.
fn overlapped(file: Handle, limit: Option<Duration>, start: impl FnOnce(*mut Overlapped) -> i32) -> Result<usize> {
    unsafe {
        let event = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
        if event.is_null() {
            return Err(Error::last_os_error());
        }
        let mut o = Overlapped { internal: 0, internal_high: 0, offset: 0, offset_high: 0, event };
        let mut late = false;
        let mut result = if start(&mut o) != 0 { Ok(()) } else { Err(Error::last_os_error()) };
        if result.as_ref().is_err_and(|e| e.raw_os_error() == Some(PENDING)) {
            if let Some(limit) = limit {
                let asked = Instant::now();
                // Windows의 기다림은 시계 눈금 하나만큼 일찍 깰 수 있다: 정한 시간이 정말 지날 때까지 다시 기다린다
                late = loop {
                    let left = limit.saturating_sub(asked.elapsed());
                    match WaitForSingleObject(event, left.as_millis().min(u128::from(u32::MAX - 2)) as u32 + 1) {
                        0 => break false,
                        0x102 /* WAIT_TIMEOUT */ if asked.elapsed() < limit => {}
                        _ => break true,
                    }
                };
                if late {
                    CancelIoEx(file, &mut o);
                }
            }
            result = Ok(());
        }
        let mut moved = 0;
        // 취소했어도 끝을 기다린다: 그 전에 돌아가면 커널이 이미 없는 버퍼에 쓴다. 취소보다 먼저 끝났으면 성공이다
        if result.is_ok() && GetOverlappedResult(file, &mut o, &mut moved, 1) == 0 {
            result = Err(if late { ErrorKind::TimedOut.into() } else { Error::last_os_error() });
        }
        CloseHandle(event);
        result.map(|()| moved as usize)
    }
}

/// 이어진 파이프의 한쪽. 복사본은 같은 파이프를 가리킨다(하나로 읽고 하나로 쓴다).
#[derive(Clone)]
pub struct Pipe {
    handle: Arc<OwnedHandle>,
    /// 읽기를 이만큼만 기다린다. 없으면 끝까지
    pub limit: Option<Duration>,
}
impl Pipe {
    fn raw(&self) -> Handle {
        self.handle.as_raw_handle().cast()
    }
    /// 파이프를 연다. 서버가 없으면 NotFound. 같은 실행 파일이 연 파이프가 아니면 쓰지 않는다(토큰을 넘기는 길이다).
    pub fn connect(name: &str) -> Result<Pipe> {
        let until = Instant::now() + BUSY_WAIT;
        let file = loop {
            // SECURITY_IDENTIFICATION: 서버가 이쪽 사용자의 권한을 빌려 쓰지 못한다
            match std::fs::OpenOptions::new().read(true).write(true).custom_flags(0x4000_0000 /* FILE_FLAG_OVERLAPPED */).security_qos_flags(0x0001_0000).open(name) {
                Err(e) if e.raw_os_error() == Some(BUSY) && Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
                Err(e) if e.raw_os_error() == Some(BUSY) => return Err(ErrorKind::TimedOut.into()),
                other => break other?,
            }
        };
        let pipe = Pipe { handle: Arc::new(file.into()), limit: None };
        let mut pid = 0;
        let ours = unsafe { GetNamedPipeServerProcessId(pipe.raw(), &mut pid) } != 0 && same_program(pid);
        ours.then_some(pipe).ok_or_else(|| Error::new(ErrorKind::PermissionDenied, "같은 이름의 파이프를 다른 프로그램이 열어 두었습니다"))
    }
}
impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let (file, len) = (self.raw(), buf.len().min(1 << 20) as u32);
        match overlapped(file, self.limit, |o| unsafe { ReadFile(file, buf.as_mut_ptr(), len, std::ptr::null_mut(), o) }) {
            Err(e) if ended(&e) => Ok(0),
            r => r,
        }
    }
}
impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        let (file, len) = (self.raw(), buf.len().min(1 << 20) as u32);
        overlapped(file, None, |o| unsafe { WriteFile(file, buf.as_ptr(), len, std::ptr::null_mut(), o) })
    }
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// 듣는 자리. 이름을 처음 잡은 쪽만 만들 수 있어 서버가 둘 뜨지 않는다.
pub struct Listener {
    name: Vec<u16>,
    descriptor: *mut u8,
    waiting: OwnedHandle,
}
impl Drop for Listener {
    fn drop(&mut self) {
        unsafe { LocalFree(self.descriptor) };
    }
}
impl Listener {
    pub fn claim(name: &str) -> Result<Listener> {
        let name = wide(name);
        // 이 사용자만. 적지 않으면 Windows 기본값이 모든 사용자에게 읽기를 준다
        let text = wide(&format!("D:P(A;;GA;;;{})", user_sid()?));
        let mut descriptor = std::ptr::null_mut();
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) } == 0 {
            return Err(Error::last_os_error());
        }
        match instance(&name, descriptor, true) {
            Ok(waiting) => Ok(Listener { name, descriptor, waiting }),
            Err(e) => {
                unsafe { LocalFree(descriptor) };
                Err(e)
            }
        }
    }
    /// 연결 하나를 wait까지 기다린다. 넘겨주기 전에 다음 자리를 먼저 만들어, 이름이 비는 순간이 없게 한다.
    pub fn accept(&mut self, wait: Duration) -> Result<Option<Pipe>> {
        let file: Handle = self.waiting.as_raw_handle().cast();
        match overlapped(file, Some(wait), |o| unsafe { ConnectNamedPipe(file, o) }) {
            Ok(_) => {}
            Err(e) if e.raw_os_error() == Some(CONNECTED) => {}
            Err(e) if e.kind() == ErrorKind::TimedOut => return Ok(None),
            // 붙자마자 끊은 연결: 자리만 새로 만든다
            Err(e) if ended(&e) => {
                self.waiting = instance(&self.name, self.descriptor, false)?;
                return Ok(None);
            }
            Err(e) => return Err(e),
        }
        let next = instance(&self.name, self.descriptor, false)?;
        Ok(Some(Pipe { handle: Arc::new(std::mem::replace(&mut self.waiting, next)), limit: None }))
    }
}

fn instance(name: &[u16], descriptor: *mut u8, first: bool) -> Result<OwnedHandle> {
    let sa = SecurityAttributes { len: std::mem::size_of::<SecurityAttributes>() as u32, descriptor, inherit: 0 };
    // DUPLEX | OVERLAPPED | (처음이면) FIRST_PIPE_INSTANCE, 바이트 모드 | REJECT_REMOTE_CLIENTS
    let open = 0x3 | 0x4000_0000 | if first { 0x0008_0000 } else { 0 };
    let h = unsafe { CreateNamedPipeW(name.as_ptr(), open, 0x8, 255, 65536, 65536, 0, &sa) };
    if h.is_null() || h as isize == -1 {
        return Err(Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(h.cast()) })
}

/// 이 프로세스의 사용자 번호(SID)
fn user_sid() -> Result<String> {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 0x8 /* TOKEN_QUERY */, &mut token) == 0 {
            return Err(Error::last_os_error());
        }
        // TOKEN_USER: 첫 칸이 SID의 주소. 포인터로 읽으므로 자리를 맞춘 버퍼를 쓴다
        let mut buf = [0usize; 32];
        let mut need = 0;
        let ok = GetTokenInformation(token, 1 /* TokenUser */, buf.as_mut_ptr().cast(), std::mem::size_of_val(&buf) as u32, &mut need);
        let failed = Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(failed);
        }
        let mut text = std::ptr::null_mut();
        if ConvertSidToStringSidW(buf[0] as *const u8, &mut text) == 0 {
            return Err(Error::last_os_error());
        }
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(sid)
    }
}

/// 그 pid가 돌리는 실행 파일의 경로
fn program_of(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(0x1000 /* QUERY_LIMITED_INFORMATION */, 0, pid);
        if p.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(p);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}
/// 그 pid가 이 프로세스와 같은 실행 파일인가. pid는 다른 프로그램이 다시 쓸 수 있어 끝내기 전에도 본다.
pub fn same_program(pid: u32) -> bool {
    let me = program_of(std::process::id());
    me.is_some() && program_of(pid).map(|p| p.to_lowercase()) == me.map(|p| p.to_lowercase())
}
/// 같은 실행 파일로 도는 그 pid만 끝낸다. 다른 쪽이 먼저 끝냈으면 그것도 끝낸 것이다(여럿이 함께 부른다).
pub fn end_same_program(pid: u32) -> bool {
    if pid == std::process::id() {
        return false;
    }
    match program_of(pid) {
        // 끝나는 중인 프로세스는 이름을 읽을 수 없는데 아직 살아 있다고 나온다: 끝내지 않고 끝나기만 기다린다
        None => return ends_soon(pid),
        // 읽는 사이에 끝났을 수도, 다른 프로그램일 수도 있다. 다른 프로그램은 끝내지 않는다
        Some(_) if !same_program(pid) => return program_of(pid).is_none() && ends_soon(pid),
        Some(_) => {}
    }
    unsafe {
        let p = OpenProcess(0x1 | 0x0010_0000 /* TERMINATE | SYNCHRONIZE */, 0, pid);
        if p.is_null() {
            return ends_soon(pid);
        }
        // 끝나는 중인 프로세스에는 TerminateProcess가 거부된다: 그 답이 아니라 정말 끝났는지를 본다
        TerminateProcess(p, 1);
        let ended = WaitForSingleObject(p, 5000) == 0;
        CloseHandle(p);
        ended
    }
}

/// 이미 끝나는 중이면 끝날 때까지 기다린다(문제 90의 두 번째 원인)
fn ends_soon(pid: u32) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while process_alive(pid) {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(tag: &str) -> String {
        format!(r"\\.\pipe\terrarium-test-{tag}-{}", std::process::id())
    }

    #[test]
    fn both_sides_read_and_write_at_the_same_time() {
        let n = name("duplex");
        let mut l = Listener::claim(&n).unwrap();
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let sent = big.clone();
        let client = std::thread::spawn(move || {
            let mut p = Pipe::connect(&n).unwrap();
            // 읽기를 기다리는 동안 쓴다
            let mut r = p.clone();
            let reader = std::thread::spawn(move || {
                let mut got = vec![0; 5];
                r.read_exact(&mut got).unwrap();
                got
            });
            std::thread::sleep(Duration::from_millis(100));
            p.write_all(&sent).unwrap();
            assert_eq!(reader.join().unwrap(), b"hello");
        });
        let mut p = l.accept(Duration::from_secs(5)).unwrap().unwrap();
        let mut got = vec![0; big.len()];
        p.read_exact(&mut got).unwrap();
        assert!(got == big);
        p.write_all(b"hello").unwrap();
        client.join().unwrap();
        assert_eq!(p.read(&mut [0; 8]).unwrap(), 0, "상대가 닫으면 끝");
    }

    #[test]
    fn one_owner_per_name_and_waits_have_an_end() {
        let n = name("owner");
        assert_eq!(Pipe::connect(&n).err().map(|e| e.kind()), Some(ErrorKind::NotFound));
        let mut l = Listener::claim(&n).unwrap();
        assert!(Listener::claim(&n).is_err(), "같은 이름을 두 번 잡지 못한다");
        assert!(l.accept(Duration::from_millis(50)).unwrap().is_none());
        // 답하지 않는 서버: 정한 시간에 돌아온다
        let mut p = Pipe::connect(&n).unwrap();
        p.limit = Some(Duration::from_millis(100));
        assert_eq!(p.read(&mut [0; 8]).err().map(|e| e.kind()), Some(ErrorKind::TimedOut));
        // 붙어 있는 동안에도 다음 연결을 받는다
        let first = l.accept(Duration::from_secs(1)).unwrap().unwrap();
        let _second = Pipe::connect(&n).unwrap();
        assert!(l.accept(Duration::from_secs(1)).unwrap().is_some());
        assert!(Listener::claim(&n).is_err());
        drop(first);
    }

    /// 일찍 돌아오면 서버를 묻는 쪽(server.rs)이 멈춘 서버를 없는 것으로 읽는다(문제 90)
    #[test]
    fn a_timed_out_read_never_returns_before_its_limit() {
        let n = name("limit");
        let _l = Listener::claim(&n).unwrap();
        let mut p = Pipe::connect(&n).unwrap();
        let limit = Duration::from_millis(20);
        p.limit = Some(limit);
        let early = (0..200)
            .filter(|i| {
                // 기다림은 시계 눈금(약 15.6ms)에 맞춰 깨므로, 눈금 사이의 여러 자리에서 시작한다
                let from = Instant::now();
                while from.elapsed() < Duration::from_micros(i % 16 * 1000) {
                    std::hint::spin_loop();
                }
                let asked = Instant::now();
                assert_eq!(p.read(&mut [0; 8]).err().map(|e| e.kind()), Some(ErrorKind::TimedOut));
                asked.elapsed() < limit
            })
            .count();
        assert_eq!(early, 0, "200번 가운데 정한 시간보다 일찍 돌아온 수");
    }

    /// 멈춘 서버처럼, 떠 있지만 아무것도 하지 않는 같은 실행 파일
    fn frozen() -> std::process::Child {
        use std::os::windows::process::CommandExt;
        std::process::Command::new(std::env::current_exe().unwrap()).arg("--list").stdout(std::process::Stdio::null()).creation_flags(0x4 /* CREATE_SUSPENDED */).spawn().unwrap()
    }

    /// 하달 여럿이 멈춘 서버 하나를 함께 끝내면, 늦은 쪽도 끝낸 것으로 안다(문제 90)
    #[test]
    fn ending_a_program_that_another_already_ended_is_a_success() {
        let mut child = frozen();
        let pid = child.id();
        assert!(end_same_program(pid));
        assert!(end_same_program(pid), "이미 끝난 것");
        child.wait().unwrap();
        for _ in 0..20 {
            let mut child = frozen();
            let pid = child.id();
            // 조금씩 늦게 불러, 끝나는 중(이름은 못 읽는데 살아 있음)일 때 부르는 쪽이 꼭 생기게 한다
            let start = Arc::new(std::sync::Barrier::new(8));
            let all: Vec<_> = (0..8).map(|i| (start.clone(), i)).map(|(s, i)| std::thread::spawn(move || { s.wait(); std::thread::sleep(Duration::from_micros(i * 60)); end_same_program(pid) })).collect();
            let ended: Vec<bool> = all.into_iter().map(|t| t.join().unwrap()).collect();
            let _ = child.kill();
            child.wait().unwrap();
            assert_eq!(ended, [true; 8]);
        }
    }

    #[test]
    fn only_this_user_may_open_it() {
        #[link(name = "advapi32")]
        extern "system" {
            fn GetSecurityInfo(h: Handle, kind: i32, what: u32, owner: *mut *mut u8, group: *mut *mut u8, dacl: *mut *mut u8, sacl: *mut *mut u8, sd: *mut *mut u8) -> u32;
            fn ConvertSecurityDescriptorToStringSecurityDescriptorW(sd: *const u8, revision: u32, what: u32, text: *mut *mut u16, len: *mut u32) -> i32;
        }
        let n = name("acl");
        let mut l = Listener::claim(&n).unwrap();
        let _c = Pipe::connect(&n).unwrap();
        let first = l.accept(Duration::from_secs(1)).unwrap().unwrap();
        let shown_of = |sd: *mut u8| unsafe {
            let mut text = std::ptr::null_mut();
            assert_ne!(ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, 1, 4, &mut text, std::ptr::null_mut()), 0);
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        };
        // Windows는 어떤 사용자를 줄임말로 보인다(기본 관리자는 LA, GitHub 러너가 그렇다): 기대값도 같은 길로 글자로 바꾼다
        let mut mine = std::ptr::null_mut();
        let want = wide(&format!("D:P(A;;FA;;;{})", user_sid().unwrap()));
        assert_ne!(unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(want.as_ptr(), 1, &mut mine, std::ptr::null_mut()) }, 0);
        // 처음 자리와 그다음 자리 모두
        for h in [first.raw(), l.waiting.as_raw_handle().cast()] {
            let (mut sd, null) = (std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(unsafe { GetSecurityInfo(h, 6 /* SE_KERNEL_OBJECT */, 4, null, null, null, null, &mut sd) }, 0);
            assert_eq!(shown_of(sd), shown_of(mine));
        }
    }

    #[test]
    fn a_reused_pid_of_another_program_is_never_ended() {
        let mut child = crate::port::exec::new_command("ping").unwrap().args(["-n", "20", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert!(!same_program(child.id()) && !end_same_program(child.id()) && same_program(std::process::id()));
        assert!(child.try_wait().unwrap().is_none());
        let _ = child.kill();
        let _ = child.wait();
    }
}
