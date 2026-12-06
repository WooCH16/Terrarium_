// 워커 동시 실행 한도: 자리(slot) 받기와 자원 학습.
// - 한도는 기본 "자동"이다. 처음에는 보수적으로(최대 2개) 잡고, 워커가 돌 때 이 컴퓨터의 메모리·CPU 변화를 재서
//   워커 1개당 비용을 학습해 한도를 조금씩 맞춘다. 사용자는 worker-limit.json으로 1~HARD_MAX 고정값을 고를 수 있다.
// - 한도에 닿으면 새 워커는 실패하지 않고 자리가 날 때까지 기다린다(먼저 온 순서).
// - 비용은 컴퓨터 전체의 변화로 어림한다(사용자의 다른 프로그램도 섞인다). 그래서 최근 값의 중앙값을 쓰고, 한 번의 값은 범위로 자른다.
// 파일은 모두 실행 폴더에 둔다(공개 저장소가 아니다). operator.local.json은 보호 대상 해시에 들어 있어 쓰지 않는다.
import os from 'node:os';
import { mkdirSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';

export const HARD_MAX = 6;
export const FIRST_MAX = 2; // 학습 표본이 모이기 전의 보수적 상한
export const MIN_SAMPLES = 5; // 학습한 워커 수가 이만큼 모여야 2개 제한이 풀린다
const MIN_TICKS = 3; // 워커 한 번의 측정이 믿을 만하려면 필요한 최소 측정 횟수
export const KEEP_SAMPLES = 20;
export const DEFAULTS = Object.freeze({ memBytes: 1.5 * 2 ** 30, cpuPct: 25 }); // 워커 1개의 처음 어림값
const CPU_BUDGET_PCT = 60; // 워커들이 쓸 수 있는 CPU(컴퓨터 전체 대비)
const STALE_MS = 12 * 3600 * 1000;
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
const median = (xs) => { const s = [...xs].sort((a, b) => a - b); const m = s.length >> 1; return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; };

export const settingFile = (run) => `${run}/worker-limit.json`;
export const statsFile = (run) => `${run}/worker-resources.json`;
export const slotsDir = (run) => `${run}/worker-slots`;

// 'auto' 또는 1~HARD_MAX 정수. 파일이 없거나 값이 이상하면 'auto'.
export function readSetting(run) {
  try {
    const v = JSON.parse(readFileSync(settingFile(run), 'utf8'))?.maxWorkers;
    if (Number.isInteger(v) && v >= 1 && v <= HARD_MAX) return v;
  } catch { /* 없거나 깨졌으면 자동 */ }
  return 'auto';
}
export function writeSetting(run, value) {
  if (value !== 'auto' && !(Number.isInteger(value) && value >= 1 && value <= HARD_MAX)) throw new Error(`동시 워커 수는 자동 또는 1~${HARD_MAX}여야 합니다.`);
  const file = settingFile(run);
  writeFileSync(`${file}.tmp`, `${JSON.stringify({ maxWorkers: value }, null, 2)}\n`);
  renameSync(`${file}.tmp`, file);
}

function readSamples(run) {
  try {
    const s = JSON.parse(readFileSync(statsFile(run), 'utf8'))?.samples;
    return Array.isArray(s) ? s.filter((x) => Number.isFinite(x?.memBytes) && Number.isFinite(x?.cpuPct)) : [];
  } catch { return []; }
}
// 워커 1개의 학습된 비용. 표본이 없으면 count 0과 기본값.
export function learned(run) {
  const s = readSamples(run).slice(-KEEP_SAMPLES);
  if (!s.length) return { count: 0, ...DEFAULTS };
  return { count: s.length, memBytes: median(s.map((x) => x.memBytes)), cpuPct: median(s.map((x) => x.cpuPct)) };
}
export function recordSample(run, sample, at = new Date()) {
  const memBytes = clamp(sample.memBytes, 0.2 * 2 ** 30, 6 * 2 ** 30);
  const cpuPct = clamp(sample.cpuPct, 3, 60);
  const samples = [...readSamples(run), { at: at.toISOString(), memBytes, cpuPct, n: sample.n ?? 1 }].slice(-KEEP_SAMPLES);
  const file = statsFile(run);
  writeFileSync(`${file}.tmp`, `${JSON.stringify({ version: 1, samples }, null, 2)}\n`);
  renameSync(`${file}.tmp`, file);
}

// 자동 한도. running: 이미 돌고 있는 워커 수(그 몫의 메모리는 이미 빠져 있으니 되돌려 계산한다).
export function autoLimit({ cores, totalMem, freeMem, running = 0, stats = { count: 0, ...DEFAULTS } }) {
  const reserve = Math.max(2 * 2 ** 30, totalMem * 0.15); // 사용자와 운영체제 몫
  const usable = Math.max(0, freeMem + running * stats.memBytes - reserve);
  const memCap = Math.floor(usable / stats.memBytes);
  const cpuCap = Math.floor(CPU_BUDGET_PCT / Math.max(stats.cpuPct, 1));
  let cap = Math.min(memCap, cpuCap, HARD_MAX, cores >= 2 ? HARD_MAX : 1);
  if (stats.count < MIN_SAMPLES) cap = Math.min(cap, FIRST_MAX);
  return Math.max(1, cap);
}
// 설정을 반영한 지금의 한도(고정값이면 그 값).
export function currentLimit(run, running = 0, sys = os) {
  const set = readSetting(run);
  if (set !== 'auto') return set;
  return autoLimit({ cores: sys.cpus().length, totalMem: sys.totalmem(), freeMem: sys.freemem(), running, stats: learned(run) });
}

const pidAlive = (pid) => { try { process.kill(pid, 0); return true; } catch (e) { return e.code === 'EPERM'; } };
// 지금 표를 낸 워커 수(자리를 받았거나 기다리는 것). 샘플러가 동시에 몇 개 돌았는지 어림하는 데 쓴다.
export const claimCount = (run) => { try { return readdirSync(slotsDir(run)).filter((f) => f.endsWith('.json')).length; } catch { return 1; } };
const sleepMs = (ms) => new Promise((r) => setTimeout(r, ms));

// 자리를 받는다: 내 표(claim) 파일을 만들고, 살아 있는 표를 이름(시각)순으로 세어 내 순번이 한도 안일 때까지 기다린다.
// 반환: { release(), waitedMs, running } 또는 중단되어 자리를 안 받았으면 null.
export async function acquireSlot({ run, limit, pid = process.pid, alive = pidAlive, now = Date.now, sleep = sleepMs, pollMs = 3000, isStopped = () => false, onWait = () => {} }) {
  const dir = slotsDir(run);
  mkdirSync(dir, { recursive: true });
  const name = `${String(now()).padStart(15, '0')}-${String(pid).padStart(8, '0')}-${Math.random().toString(36).slice(2, 8)}.json`;
  const mine = `${dir}/${name}`;
  writeFileSync(mine, JSON.stringify({ pid, at: new Date(now()).toISOString() }));
  const release = () => { try { rmSync(mine, { force: true }); } catch { /* 이미 없음 */ } };
  const started = now();
  let announced = false;
  try {
    for (;;) {
      const live = readdirSync(dir).filter((f) => f.endsWith('.json')).sort().filter((f) => {
        if (f === name) return true;
        let ok = false;
        try { ok = alive(JSON.parse(readFileSync(`${dir}/${f}`, 'utf8')).pid) && now() - statSync(`${dir}/${f}`).mtimeMs < STALE_MS; } catch { ok = false; }
        if (!ok) rmSync(`${dir}/${f}`, { force: true });
        return ok;
      });
      const rank = live.indexOf(name);
      if (rank < limit(rank)) return { release, waitedMs: now() - started, running: rank };
      if (isStopped()) { release(); return null; }
      if (!announced) { announced = true; onWait({ ahead: rank, limit: limit(rank) }); }
      await sleep(pollMs);
    }
  } catch (e) { release(); throw e; }
}

// 워커가 도는 동안 컴퓨터의 메모리·CPU 변화를 잰다. stop()은 워커 1개당 어림 비용을 낸다(너무 짧으면 null).
export function createSampler({ sys = os, now = Date.now, runningNow = () => 1, runningAtStart = 0, minMs = 20000 } = {}) {
  const cpu = () => { let idle = 0; let total = 0; for (const c of sys.cpus()) { for (const v of Object.values(c.times)) total += v; idle += c.times.idle; } return { idle, total }; };
  const baseFree = sys.freemem();
  const t0 = now();
  let last = cpu();
  let minFree = baseFree;
  let busySum = 0;
  let ticks = 0;
  let peak = Math.max(1, runningNow());
  return {
    tick() {
      const c = cpu();
      const dTotal = c.total - last.total;
      if (dTotal > 0) { busySum += 100 * (1 - (c.idle - last.idle) / dTotal); ticks++; }
      last = c;
      minFree = Math.min(minFree, sys.freemem());
      peak = Math.max(peak, runningNow());
    },
    stop() {
      this.tick();
      if (now() - t0 < minMs || ticks < MIN_TICKS) return null;
      const mine = Math.max(1, peak - runningAtStart); // 내가 돌던 동안 새로 합쳐진 워커 수(나 포함)
      const avgBusy = busySum / ticks;
      return { memBytes: Math.max(0, baseFree - minFree) / mine, cpuPct: avgBusy / Math.max(1, peak), n: peak };
    },
  };
}
