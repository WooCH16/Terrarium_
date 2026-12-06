import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { workerLimitState, setWorkerLimit, workerLimitText } from '../lib/workerlimit.mjs';

const harnessDir = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'harness').replace(/\\/g, '/');
const GB = 2 ** 30;
const sys = { cpus: () => new Array(16).fill({}), totalmem: () => 64 * GB, freemem: () => 48 * GB };
const tmp = (t) => { const d = mkdtempSync(join(tmpdir(), 'wl-')).replace(/\\/g, '/'); t.after(() => rmSync(d, { recursive: true, force: true })); return d; };

test('동시 워커 수: 기본은 자동이고 처음에는 보수적으로 2개 이하, 학습 중이라고 알린다', async (t) => {
  const run = tmp(t);
  const st = await workerLimitState({ run, harnessDir, sys });
  assert.equal(st.setting, 'auto');
  assert.equal(st.auto, 2, '컴퓨터가 넉넉해도 표본이 모이기 전에는 2');
  assert.equal(st.effective, 2);
  assert.equal(st.learned.count, 0);
  assert.match(workerLimitText(st), /^자동: 지금은 2개까지\. 아직 학습 중\(0\/5회\)/);
});

test('동시 워커 수: 직접 정하면 그 값이 적용되고, 자동으로 되돌릴 수 있다. 이상한 값은 거부', async (t) => {
  const run = tmp(t);
  await setWorkerLimit({ run, harnessDir, value: '4' });
  const st = await workerLimitState({ run, harnessDir, sys });
  assert.equal(st.setting, 4);
  assert.equal(st.effective, 4);
  assert.match(workerLimitText(st), /^직접 정함: 4개\. \(자동이었다면 2개\./);
  assert.equal(JSON.parse(readFileSync(`${run}/worker-limit.json`, 'utf8')).maxWorkers, 4);
  await setWorkerLimit({ run, harnessDir, value: 'auto' });
  assert.equal((await workerLimitState({ run, harnessDir, sys })).setting, 'auto');
  await assert.rejects(setWorkerLimit({ run, harnessDir, value: '9' }), /자동 또는 1~6/);
  await assert.rejects(setWorkerLimit({ run, harnessDir, value: 'abc' }), /자동 또는 1~6/);
});

test('동시 워커 수: 학습 표본이 쌓이면 자동 한도가 비용에 맞춰 달라지고 문구에 학습 값이 보인다', async (t) => {
  const run = tmp(t);
  const samples = Array.from({ length: 5 }, () => ({ at: '2026-12-06T00:00:00Z', memBytes: 0.5 * GB, cpuPct: 8, n: 1 }));
  writeFileSync(`${run}/worker-resources.json`, JSON.stringify({ version: 1, samples }));
  const st = await workerLimitState({ run, harnessDir, sys });
  assert.equal(st.learned.count, 5);
  assert.equal(st.auto, 6, '워커 1개가 가벼우면 최대(6)까지');
  assert.match(workerLimitText(st), /워커 1개당 약 0\.5GB·CPU 8%로 학습\(5회\)/);
});
