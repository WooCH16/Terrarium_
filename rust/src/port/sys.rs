//! Node의 os.totalmem·freemem·cpus()에 해당하는 값(Windows kernel32).
#[repr(C)]
struct MemoryStatus {
    length: u32,
    load: u32,
    total_phys: u64,
    avail_phys: u64,
    rest: [u64; 5],
}
#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}
impl FileTime {
    fn value(&self) -> u64 {
        (u64::from(self.high) << 32) | u64::from(self.low)
    }
}
extern "system" {
    fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
}

/// (전체, 남은) 물리 메모리 바이트
pub fn memory() -> (u64, u64) {
    let mut s = MemoryStatus { length: std::mem::size_of::<MemoryStatus>() as u32, load: 0, total_phys: 0, avail_phys: 0, rest: [0; 5] };
    unsafe { GlobalMemoryStatusEx(&mut s) };
    (s.total_phys, s.avail_phys)
}
/// 시작 뒤 (유휴, 전체) CPU 시간. 커널 시간에는 유휴가 들어 있다.
pub fn cpu_times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = (FileTime::default(), FileTime::default(), FileTime::default());
    unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    (idle.value(), kernel.value() + user.value())
}
pub fn cores() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut u8;
    fn Process32FirstW(snapshot: *mut u8, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: *mut u8, entry: *mut ProcessEntry) -> i32;
    fn CloseHandle(handle: *mut u8) -> i32;
}

/// 이 프로세스를 띄운 프로세스의 pid(모르면 0).
pub fn parent_pid() -> u32 {
    let me = std::process::id();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(2, 0);
        if snapshot as isize == -1 {
            return 0;
        }
        let mut entry: ProcessEntry = std::mem::zeroed();
        entry.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        let mut found = 0;
        while more != 0 {
            if entry.id == me {
                found = entry.parent;
                break;
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        found
    }
}

/// `new Date(ms).toISOString()`
pub fn iso_from_ms(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let day = secs.rem_euclid(86_400);
    // 1970-01-01부터의 날수를 그레고리력 연월일로
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", day / 3600, day % 3600 / 60, day % 60, ms.rem_euclid(1000))
}
fn open_lock(file: &str) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(file)
}
/// 파일을 쥐고 있는 동안 잠긴다. 놓거나 프로세스가 죽으면 풀린다. 같은 프로세스에서 두 번 쥐면 멈춘다.
pub fn lock_file(file: &str) -> std::io::Result<std::fs::File> {
    let f = open_lock(file)?;
    f.lock()?;
    Ok(f)
}
/// 다른 쪽이 쥐고 있으면 None.
pub fn try_lock_file(file: &str) -> std::io::Result<Option<std::fs::File>> {
    let f = open_lock(file)?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iso_matches_javascript() {
        assert_eq!(iso_from_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_from_ms(1_797_418_800_123), "2026-12-16T11:00:00.123Z");
        assert_eq!(iso_from_ms(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(iso_from_ms(-1), "1969-12-31T23:59:59.999Z");
    }
}
