// 워커 동시 실행 한도: 자동 한도, 설정, 자원 학습, 자리 받기(대기·순서·중단).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync, readdirSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  HARD_MAX, FIRST_MAX, DEFAULTS, autoLimit, readSetting, writeSetting, learned, recordSample, currentLimit, acquireSlot, createSampler, slotsDir, statsFile, settingFile,
} from '../../scripts/parity/oracle/operator/worker-slots.mjs';

const GB = 2 ** 30;
const tmp = (t) => { const d = mkdtempSync(join(tmpdir(), 'slots-')).replace(/\\/g, '/'); t.after(() => rmSync(d, { recursive: true, force: true })); return d; };
const big = { cores: 16, totalMem: 64 * GB, freeMem: 48 * GB };

test('자동 한도: 표본이 모이기 전에는 아무리 넉넉해도 FIRST_MAX 이하, 그리고 1 이상', () => {
  assert.equal(autoLimit({ ...big }), FIRST_MAX);
  assert.equal(autoLimit({ cores: 1, totalMem: 2 * GB, freeMem: 0.1 * GB }), 1, '모자라도 최소 1');
  assert.equal(autoLimit({ cores: 1, totalMem: 64 * GB, freeMem: 60 * GB }), 1, '코어 1개면 1');
});

test('자동 한도: 학습 표본이 쌓이면 비용이 작을수록 늘고(HARD_MAX까지), 클수록 준다', () => {
  const small = { count: 5, memBytes: 0.3 * GB, cpuPct: 8 };
  const heavy = { count: 5, memBytes: 4 * GB, cpuPct: 30 };
  assert.equal(autoLimit({ ...big, stats: small }), HARD_MAX);
  assert.equal(autoLimit({ ...big, stats: heavy }), 2);
  // 여유 메모리가 사용자 몫(전체의 15%)보다 적으면 비용이 작아도 1개만
  assert.equal(autoLimit({ ...big, freeMem: 5 * GB, stats: small }), 1);
  // 여유가 충분하면 메모리로 정해진다: (24GB - 9.6GB) / 3GB = 4
  assert.equal(autoLimit({ ...big, freeMem: 24 * GB, stats: { count: 5, memBytes: 3 * GB, cpuPct: 5 } }), 4);
});

test('자동 한도: 이미 도는 워커의 몫은 되돌려 계산한다(돌수록 한도가 줄어 보이지 않는다)', () => {
  const stats = { count: 5, memBytes: 2 * GB, cpuPct: 10 };
  const free = 8 * GB;
  const a = autoLimit({ cores: 8, totalMem: 16 * GB, freeMem: free, running: 0, stats });
  const b = autoLimit({ cores: 8, totalMem: 16 * GB, freeMem: free - 2 * GB, running: 1, stats });
  assert.equal(a, b, '워커 1개가 2GB를 써서 여유가 줄어도, 그 몫을 되돌리면 같은 한도');
});

test('설정: 없거나 이상하면 auto, 1~HARD_MAX 정수만 받고, 고정값이면 자동 계산을 쓰지 않는다', (t) => {
  const run = tmp(t);
  assert.equal(readSetting(run), 'auto');
  writeSetting(run, 4);
  assert.equal(readSetting(run), 4);
  assert.equal(currentLimit(run, 0, { cpus: () => [{}], totalmem: () => 1, freemem: () => 0 }), 4);
  writeSetting(run, 'auto');
  assert.equal(readSetting(run), 'auto');
  for (const bad of [0, HARD_MAX + 1, 1.5, '3', null]) assert.throws(() => writeSetting(run, bad), /자동 또는/);
  writeFileSync(settingFile(run), '{깨짐');
  assert.equal(readSetting(run), 'auto');
  writeFileSync(settingFile(run), JSON.stringify({ maxWorkers: 99 }));
  assert.equal(readSetting(run), 'auto');
});

test('학습: 표본이 없으면 기본값, 있으면 최근 값의 중앙값, 이상값은 범위로 자른다, 20개까지만 둔다', (t) => {
  const run = tmp(t);
  assert.deepEqual(learned(run), { count: 0, ...DEFAULTS });
  for (const m of [1, 1, 9]) recordSample(run, { memBytes: m * GB, cpuPct: 20 });
  const l = learned(run);
  assert.equal(l.count, 3);
  assert.equal(l.memBytes, 1 * GB, '중앙값이라 한 번 튄 값(9GB→6GB로 잘림)에 끌려가지 않는다');
  recordSample(run, { memBytes: -5, cpuPct: 1000 });
  const s = JSON.parse(require_(statsFile(run))).samples.at(-1);
  assert.equal(s.cpuPct, 60);
  assert.ok(s.memBytes >= 0.2 * GB);
  for (let i = 0; i < 30; i++) recordSample(run, { memBytes: GB, cpuPct: 10 });
  assert.equal(learned(run).count, 20);
  writeFileSync(statsFile(run), 'x');
  assert.deepEqual(learned(run), { count: 0, ...DEFAULTS }, '깨진 기록은 처음부터');
});
import { readFileSync } from 'node:fs';
const require_ = (f) => readFileSync(f, 'utf8');

const fast = { sleep: () => Promise.resolve(), pollMs: 0, alive: () => true };

test('자리 받기: 한도 안이면 바로, 한도에 닿으면 먼저 온 순서로 기다렸다 자리가 나면 들어간다', async (t) => {
  const run = tmp(t);
  const a = await acquireSlot({ run, limit: () => 2, pid: 1, ...fast });
  const b = await acquireSlot({ run, limit: () => 2, pid: 2, ...fast });
  assert.equal(a.running, 0);
  assert.equal(b.running, 1);
  let got = null;
  const waits = [];
  const c = acquireSlot({ run, limit: () => 2, pid: 3, ...fast, sleep: () => new Promise((r) => setTimeout(r, 5)), onWait: (w) => waits.push(w) }).then((s) => { got = s; });
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(got, null, '한도 2에 둘이 돌고 있어 셋째는 기다린다');
  assert.deepEqual(waits, [{ ahead: 2, limit: 2 }], '기다린다고 한 번만 알린다');
  a.release();
  await c;
  assert.ok(got, '자리가 나면 들어간다');
  assert.equal(got.running, 1);
  b.release();
  got.release();
  assert.deepEqual(readdirSync(slotsDir(run)), [], '다 놓으면 표가 남지 않는다');
});

test('자리 받기: 한도가 바뀌면(설정 변경) 기다리던 워커가 들어간다', async (t) => {
  const run = tmp(t);
  let limit = 1;
  const a = await acquireSlot({ run, limit: () => limit, pid: 1, ...fast });
  let got = null;
  const p = acquireSlot({ run, limit: () => limit, pid: 2, ...fast, sleep: () => new Promise((r) => setTimeout(r, 5)) }).then((s) => { got = s; });
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(got, null);
  limit = 2;
  await p;
  assert.ok(got);
  a.release();
  got.release();
});

test('자리 받기: 죽은 워커의 표는 치우고 세지 않는다', async (t) => {
  const run = tmp(t);
  mkdirSync_(slotsDir(run));
  writeFileSync(`${slotsDir(run)}/000000000000001-00000099-dead00.json`, JSON.stringify({ pid: 99 }));
  const s = await acquireSlot({ run, limit: () => 1, pid: 7, ...fast, alive: (pid) => pid !== 99 });
  assert.equal(s.running, 0, '죽은 99번의 표는 순번에 들지 않는다');
  assert.equal(existsSync(`${slotsDir(run)}/000000000000001-00000099-dead00.json`), false);
  s.release();
});
import { mkdirSync as mkdirSync_ } from 'node:fs';

test('자리 받기: 기다리다 중단 표시가 서면 표를 놓고 null', async (t) => {
  const run = tmp(t);
  const a = await acquireSlot({ run, limit: () => 1, pid: 1, ...fast });
  let stop = false;
  const p = acquireSlot({ run, limit: () => 1, pid: 2, ...fast, sleep: () => new Promise((r) => setTimeout(r, 5)), isStopped: () => stop });
  await new Promise((r) => setTimeout(r, 20));
  stop = true;
  assert.equal(await p, null);
  assert.equal(readdirSync(slotsDir(run)).length, 1, '내 표만 남아 있다');
  a.release();
});

test('샘플러: 짧거나 표본이 적으면 null, 충분하면 메모리 감소분과 CPU 사용률로 워커 1개당 비용을 낸다', () => {
  let free = 10 * GB;
  let t = 0;
  let busy = 0;
  let idle = 0;
  const sys = { freemem: () => free, cpus: () => [{ times: { user: busy, idle } }] };
  const s = createSampler({ sys, now: () => t, minMs: 20000, runningNow: () => 2, runningAtStart: 1 });
  t = 5000; busy += 50; idle += 50; free = 8 * GB; s.tick();
  assert.equal(s.stop(), null, '20초 전에는 쓰지 않는다');
  free = 10 * GB;
  const base = free;
  const s2 = createSampler({ sys, now: () => t, minMs: 20000, runningNow: () => 2, runningAtStart: 1 });
  for (let i = 0; i < 5; i++) { t += 5000; busy += 60; idle += 40; free = base - 3 * GB; s2.tick(); }
  const r = s2.stop();
  assert.ok(r, '25초, 표본 5개 이상');
  assert.equal(r.n, 2);
  assert.equal(Math.round(r.memBytes / GB * 10) / 10, 3, '혼자 늘어난 워커 수(2-1=1)로 나눈다: 3GB');
  assert.ok(Math.abs(r.cpuPct - 30) < 1, '사용률 60%를 동시 2개로 나눔');
});
