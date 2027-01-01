//! Windows Job 개체: 안의 프로세스 트리를 한꺼번에 끝낸다. 프로세스가 살아 있는지 보는 함수는 하네스와 앱이 함께 쓴다.
use std::process::Child;

#[repr(C)]
#[derive(Default)]
struct BasicLimit {
    per_process_user_time: i64,
    per_job_user_time: i64,
    limit_flags: u32,
    min_ws: usize,
    max_ws: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}
#[repr(C)]
#[derive(Default)]
struct IoCounters([u64; 6]);
#[repr(C)]
#[derive(Default)]
struct ExtendedLimit {
    basic: BasicLimit,
    io: IoCounters,
    process_mem: usize,
    job_mem: usize,
    peak_process: usize,
    peak_job: usize,
}
extern "system" {
    fn CreateJobObjectW(attrs: *mut u8, name: *const u16) -> *mut u8;
    fn SetInformationJobObject(job: *mut u8, class: i32, info: *mut u8, len: u32) -> i32;
    fn AssignProcessToJobObject(job: *mut u8, process: *mut u8) -> i32;
    fn TerminateJobObject(job: *mut u8, code: u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut u8;
    fn WaitForSingleObject(handle: *mut u8, ms: u32) -> u32;
    fn CloseHandle(handle: *mut u8) -> i32;
    fn GetLastError() -> u32;
}

#[derive(Clone, Copy)]
pub struct Job(usize);

/// 분리하지 않은 자식을 이 프로세스에 묶는다: 이 프로세스가 끝나면 그 자식도 끝난다(손자는 빠져나간다).
/// Node(libuv)가 자식에게 하는 것과 같다. 묶지 못해도 실행은 계속한다.
pub fn tie_to_parent(child: &Child) {
    static JOB: std::sync::OnceLock<Option<Job>> = std::sync::OnceLock::new();
    // KILL_ON_JOB_CLOSE | SILENT_BREAKAWAY_OK | BREAKAWAY_OK | DIE_ON_UNHANDLED_EXCEPTION
    if let Some(job) = JOB.get_or_init(|| Job::with_flags(0x2000 | 0x1000 | 0x0800 | 0x0400).ok()) {
        let _ = job.assign(child);
    }
}

impl Job {
    /// 핸들이 닫히면(만든 프로세스가 죽으면) 안의 프로세스를 모두 끝낸다(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE).
    pub fn new() -> Result<Job, String> {
        Job::with_flags(0x2000)
    }
    pub(crate) fn with_flags(flags: u32) -> Result<Job, String> {
        unsafe {
            let h = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if h.is_null() {
                return Err("CreateJobObject 실패".into());
            }
            let mut info = ExtendedLimit::default();
            info.basic.limit_flags = flags;
            if SetInformationJobObject(h, 9, &mut info as *mut _ as *mut u8, std::mem::size_of::<ExtendedLimit>() as u32) == 0 {
                return Err("SetInformationJobObject 실패".into());
            }
            Ok(Job(h as usize))
        }
    }
    pub fn assign(&self, child: &Child) -> Result<(), String> {
        use std::os::windows::io::AsRawHandle;
        unsafe {
            if AssignProcessToJobObject(self.0 as *mut u8, child.as_raw_handle() as *mut u8) == 0 {
                Err("AssignProcessToJobObject 실패".into())
            } else {
                Ok(())
            }
        }
    }
    pub fn terminate(&self) {
        unsafe { TerminateJobObject(self.0 as *mut u8, 1) };
    }
}

/// 그 pid의 프로세스가 아직 살아 있는가.
pub fn process_alive(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(0x0010_0000 /* SYNCHRONIZE */, 0, pid);
        if h.is_null() {
            // 접근 거부는 프로세스가 있다는 뜻이다(Node의 process.kill(pid, 0)이 EPERM일 때와 같게).
            return GetLastError() == 5;
        }
        let r = WaitForSingleObject(h, 0);
        CloseHandle(h);
        r == 0x0000_0102 /* WAIT_TIMEOUT: 아직 안 끝남 */
    }
}
