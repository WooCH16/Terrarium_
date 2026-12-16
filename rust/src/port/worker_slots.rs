//! operator/worker-slots.mjs: 워커 동시 실행 한도(자리 받기와 자원 학습). 파일 모양은 원본과 같아 두 구현이 섞여 돌아도 된다.
use super::sys;
use crate::job::process_alive;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

pub const HARD_MAX: i64 = 6;
pub const FIRST_MAX: i64 = 2;
pub const MIN_SAMPLES: usize = 5;
const MIN_TICKS: u32 = 3;
pub const KEEP_SAMPLES: usize = 20;
pub const DEFAULT_MEM_BYTES: f64 = 1.5 * 1_073_741_824.0;
pub const DEFAULT_CPU_PCT: f64 = 25.0;
const CPU_BUDGET_PCT: f64 = 60.0;
const STALE_MS: i64 = 12 * 3600 * 1000;
const GIB: f64 = 1_073_741_824.0;

pub fn setting_file(run: &str) -> String {
    format!("{run}/worker-limit.json")
}
pub fn stats_file(run: &str) -> String {
    format!("{run}/worker-resources.json")
}
pub fn slots_dir(run: &str) -> String {
    format!("{run}/worker-slots")
}

fn read_json(file: &str) -> Option<Value> {
    serde_json::from_str(&String::from_utf8_lossy(&fs::read(file).ok()?)).ok()
}
fn write_atomic(file: &str, value: &Value) -> std::io::Result<()> {
    let tmp = format!("{file}.tmp");
    fs::write(&tmp, format!("{}\n", serde_json::to_string_pretty(value)?))?;
    fs::rename(&tmp, file)
}

/// 고정값(1~HARD_MAX) 또는 None(자동).
pub fn read_setting(run: &str) -> Option<i64> {
    let v = read_json(&setting_file(run))?.get("maxWorkers")?.as_f64()?;
    (v.fract() == 0.0 && v >= 1.0 && v <= HARD_MAX as f64).then_some(v as i64)
}
pub fn write_setting(run: &str, value: Option<i64>) -> Result<(), String> {
    if value.is_some_and(|v| !(1..=HARD_MAX).contains(&v)) {
        return Err(format!("동시 워커 수는 자동 또는 1~{HARD_MAX}여야 합니다."));
    }
    let v = value.map(Value::from).unwrap_or_else(|| json!("auto"));
    write_atomic(&setting_file(run), &json!({ "maxWorkers": v })).map_err(|e| e.to_string())
}

fn read_samples(run: &str) -> Vec<Value> {
    let finite = |x: &Value, k: &str| x.get(k).and_then(Value::as_f64).is_some_and(f64::is_finite);
    read_json(&stats_file(run))
        .and_then(|v| v.get("samples").and_then(Value::as_array).cloned())
        .map(|a| a.into_iter().filter(|x| finite(x, "memBytes") && finite(x, "cpuPct")).collect())
        .unwrap_or_default()
}
fn median(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(|a, b| a.total_cmp(b));
    let m = xs.len() / 2;
    if xs.len() % 2 == 1 {
        xs[m]
    } else {
        (xs[m - 1] + xs[m]) / 2.0
    }
}

#[derive(Clone, Copy)]
pub struct Stats {
    pub count: usize,
    pub mem_bytes: f64,
    pub cpu_pct: f64,
}
pub fn learned(run: &str) -> Stats {
    let all = read_samples(run);
    let s = &all[all.len().saturating_sub(KEEP_SAMPLES)..];
    if s.is_empty() {
        return Stats { count: 0, mem_bytes: DEFAULT_MEM_BYTES, cpu_pct: DEFAULT_CPU_PCT };
    }
    let col = |k: &str| median(s.iter().filter_map(|x| x.get(k).and_then(Value::as_f64)).collect());
    Stats { count: s.len(), mem_bytes: col("memBytes"), cpu_pct: col("cpuPct") }
}
/// JSON에 JS처럼 쓴다(정수면 정수).
fn number(f: f64) -> Value {
    if f.fract() == 0.0 && f.abs() < 9.0e15 {
        json!(f as i64)
    } else {
        json!(f)
    }
}
pub struct Sample {
    pub mem_bytes: f64,
    pub cpu_pct: f64,
    pub n: u64,
}
pub fn record_sample(run: &str, sample: &Sample, at_ms: i64) -> Result<(), String> {
    let mem = sample.mem_bytes.clamp(0.2 * GIB, 6.0 * GIB);
    let cpu = sample.cpu_pct.clamp(3.0, 60.0);
    let mut samples = read_samples(run);
    samples.push(json!({ "at": sys::iso_from_ms(at_ms), "memBytes": number(mem), "cpuPct": number(cpu), "n": sample.n }));
    let keep = samples.split_off(samples.len().saturating_sub(KEEP_SAMPLES));
    write_atomic(&stats_file(run), &json!({ "version": 1, "samples": keep })).map_err(|e| e.to_string())
}

/// 자동 한도. running: 이미 돌고 있는 워커 수.
pub fn auto_limit(cores: usize, total_mem: f64, free_mem: f64, running: f64, stats: Stats) -> i64 {
    let reserve = (2.0 * GIB).max(total_mem * 0.15);
    let usable = (free_mem + running * stats.mem_bytes - reserve).max(0.0);
    let mem_cap = (usable / stats.mem_bytes).floor();
    let cpu_cap = (CPU_BUDGET_PCT / stats.cpu_pct.max(1.0)).floor();
    let mut cap = mem_cap.min(cpu_cap).min(HARD_MAX as f64).min(if cores >= 2 { HARD_MAX as f64 } else { 1.0 });
    if stats.count < MIN_SAMPLES {
        cap = cap.min(FIRST_MAX as f64);
    }
    cap.max(1.0) as i64
}
pub fn current_limit(run: &str, running: usize) -> i64 {
    if let Some(v) = read_setting(run) {
        return v;
    }
    let (total, free) = sys::memory();
    auto_limit(sys::cores(), total as f64, free as f64, running as f64, learned(run))
}

pub fn claim_count(run: &str) -> usize {
    match fs::read_dir(slots_dir(run)) {
        Ok(entries) => entries.filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().ends_with(".json")).count(),
        Err(_) => 1,
    }
}

pub struct Slot {
    file: PathBuf,
    pub waited_ms: i64,
    pub running: usize,
}
impl Slot {
    pub fn release(&self) {
        let _ = fs::remove_file(&self.file);
    }
}

pub struct Acquire<'a> {
    pub run: &'a str,
    pub limit: &'a dyn Fn(usize) -> i64,
    pub pid: u32,
    pub poll: Duration,
    pub is_stopped: &'a dyn Fn() -> bool,
    pub on_wait: &'a mut dyn FnMut(usize, i64),
}

fn random_suffix(seed: u64) -> String {
    let mut x = seed ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
    let mut s = String::new();
    for _ in 0..6 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.push(std::char::from_digit((x % 36) as u32, 36).expect("36"));
    }
    s
}

/// 자리를 받는다. 중단되면 None. 한도에 닿으면 실패하지 않고 먼저 온 순서로 기다린다.
pub fn acquire_slot(a: Acquire) -> std::io::Result<Option<Slot>> {
    let dir = slots_dir(a.run);
    fs::create_dir_all(&dir)?;
    let started = sys::now_ms();
    let name = format!("{started:015}-{:08}-{}.json", a.pid, random_suffix(u64::from(a.pid)));
    let mine = PathBuf::from(format!("{dir}/{name}"));
    fs::write(&mine, serde_json::to_string(&json!({ "pid": a.pid, "at": sys::iso_from_ms(started) }))?)?;
    let mut announced = false;
    loop {
        let mut names: Vec<String> = match fs::read_dir(&dir) {
            Ok(e) => e.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|f| f.ends_with(".json")).collect(),
            Err(e) => {
                let _ = fs::remove_file(&mine);
                return Err(e);
            }
        };
        names.sort();
        names.retain(|f| {
            if *f == name {
                return true;
            }
            let path = format!("{dir}/{f}");
            let fresh = fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|t| sys::now_ms() - (t.as_millis() as i64) < STALE_MS);
            let ok = fresh && read_json(&path).and_then(|v| v.get("pid").and_then(Value::as_u64)).is_some_and(|p| process_alive(p as u32));
            if !ok {
                let _ = fs::remove_file(&path);
            }
            ok
        });
        let Some(rank) = names.iter().position(|f| *f == name) else {
            // 내 표가 지워졌으면 다시 쓴다
            fs::write(&mine, serde_json::to_string(&json!({ "pid": a.pid, "at": sys::iso_from_ms(started) }))?)?;
            continue;
        };
        let limit = (a.limit)(rank);
        if (rank as i64) < limit {
            return Ok(Some(Slot { file: mine, waited_ms: sys::now_ms() - started, running: rank }));
        }
        if (a.is_stopped)() {
            let _ = fs::remove_file(&mine);
            return Ok(None);
        }
        if !announced {
            announced = true;
            (a.on_wait)(rank, limit);
        }
        std::thread::sleep(a.poll);
    }
}

/// 워커가 도는 동안 컴퓨터의 메모리·CPU 변화를 잰다.
pub struct Sampler {
    running_at_start: i64,
    min_ms: i64,
    base_free: u64,
    t0: i64,
    last: (u64, u64),
    min_free: u64,
    busy_sum: f64,
    ticks: u32,
    peak: i64,
}
impl Sampler {
    pub fn new(running_now: i64, running_at_start: i64, min_ms: i64) -> Sampler {
        let (_, free) = sys::memory();
        Sampler { running_at_start, min_ms, base_free: free, t0: sys::now_ms(), last: sys::cpu_times(), min_free: free, busy_sum: 0.0, ticks: 0, peak: running_now.max(1) }
    }
    pub fn tick(&mut self, running_now: i64) {
        let c = sys::cpu_times();
        let total = c.1.saturating_sub(self.last.1);
        if total > 0 {
            self.busy_sum += 100.0 * (1.0 - c.0.saturating_sub(self.last.0) as f64 / total as f64);
            self.ticks += 1;
        }
        self.last = c;
        self.min_free = self.min_free.min(sys::memory().1);
        self.peak = self.peak.max(running_now);
    }
    pub fn stop(&mut self, running_now: i64) -> Option<Sample> {
        self.tick(running_now);
        if sys::now_ms() - self.t0 < self.min_ms || self.ticks < MIN_TICKS {
            return None;
        }
        let mine = (self.peak - self.running_at_start).max(1);
        let avg = self.busy_sum / f64::from(self.ticks);
        Some(Sample { mem_bytes: self.base_free.saturating_sub(self.min_free) as f64 / mine as f64, cpu_pct: avg / self.peak.max(1) as f64, n: self.peak as u64 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> String {
        let d = std::env::temp_dir().join(format!("ws-{tag}-{}-{}", std::process::id(), sys::now_ms()));
        fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().replace('\\', "/")
    }

    // 원본 시험(harness/test/worker-slots.test.mjs)과 같은 값
    #[test]
    fn auto_limit_is_conservative_until_learned() {
        let stats = |count| Stats { count, mem_bytes: GIB, cpu_pct: 10.0 };
        assert_eq!(auto_limit(8, 32.0 * GIB, 20.0 * GIB, 0.0, stats(0)), FIRST_MAX);
        assert_eq!(auto_limit(8, 32.0 * GIB, 20.0 * GIB, 0.0, stats(5)), 6);
        assert_eq!(auto_limit(1, 32.0 * GIB, 20.0 * GIB, 0.0, stats(5)), 1);
        assert_eq!(auto_limit(8, 8.0 * GIB, 1.0 * GIB, 0.0, stats(5)), 1);
    }

    #[test]
    fn setting_and_samples_round_trip_in_the_original_file_shape() {
        let run = tmp("s");
        assert_eq!(read_setting(&run), None);
        write_setting(&run, Some(3)).unwrap();
        assert_eq!(fs::read_to_string(setting_file(&run)).unwrap(), "{\n  \"maxWorkers\": 3\n}\n");
        assert_eq!(read_setting(&run), Some(3));
        write_setting(&run, None).unwrap();
        assert_eq!(read_setting(&run), None);
        assert!(write_setting(&run, Some(7)).is_err());
        record_sample(&run, &Sample { mem_bytes: 100.0 * GIB, cpu_pct: 1.0, n: 1 }, 0).unwrap();
        let s = learned(&run);
        assert_eq!((s.count, s.mem_bytes, s.cpu_pct), (1, 6.0 * GIB, 3.0));
        for _ in 0..30 {
            record_sample(&run, &Sample { mem_bytes: GIB, cpu_pct: 10.0, n: 1 }, 0).unwrap();
        }
        assert_eq!(learned(&run).count, KEEP_SAMPLES);
        fs::remove_dir_all(&run).unwrap();
    }

    #[test]
    fn slots_wait_at_the_limit_and_release() {
        let run = tmp("a");
        let me = std::process::id();
        let take = |limit: i64, stop: bool| {
            let mut waits = Vec::new();
            let l = move |_| limit;
            let s = move || stop;
            let got = acquire_slot(Acquire { run: &run, limit: &l, pid: me, poll: Duration::from_millis(5), is_stopped: &s, on_wait: &mut |ahead, lim| waits.push((ahead, lim)) }).unwrap();
            (got, waits)
        };
        let (first, _) = take(1, false);
        let first = first.expect("첫 자리");
        assert_eq!(first.running, 0);
        std::thread::sleep(Duration::from_millis(3));
        let (second, waits) = take(1, true);
        assert!(second.is_none());
        assert!(waits.is_empty());
        first.release();
        let (third, _) = take(1, false);
        third.expect("풀린 자리").release();
        assert_eq!(claim_count(&run), 0);
        fs::remove_dir_all(&run).unwrap();
    }
}
