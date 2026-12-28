import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { analyzeHandoff } from '../../scripts/bench/run-timing.mjs';

const cli = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'scripts', 'bench', 'run-timing.mjs');
const made = [];
after(() => { for (const d of made) rmSync(d, { recursive: true, force: true }); });

// 하달 한 건의 기록 모양을 흉내 낸 실행 폴더. 시각은 모두 같은 날 13시대다.
function fakeRun() {
  const run = mkdtempSync(join(tmpdir(), 'bench-'));
  made.push(run);
  const h = join(run, 'handoffs', 'h1');
  mkdirSync(h, { recursive: true });
  mkdirSync(join(run, 'logs', 'h1'), { recursive: true });
  const t = (s) => `2026-11-22T13:${s}.000Z`;
  writeFileSync(join(h, 'dispatch.json'), JSON.stringify({ startedAt: t('00:00'), endedAt: t('20:00') }));
  writeFileSync(join(h, 'session.json'), JSON.stringify({ startedAt: t('00:10'), endedAt: t('19:50') }));
  writeFileSync(join(h, 'workers.jsonl'), [
    { event: 'start', issue: 1, model: 'gemini', time: t('01:00') },
    { event: 'end', issue: 1, attempts: 2, model: 'claude', status: '완료', time: t('11:00') },
    { event: 'start', issue: 2, model: 'gemini', time: t('11:05') },
    { event: 'end', issue: 2, attempts: 1, model: 'gemini', status: '완료', time: t('17:05') },
  ].map((o) => JSON.stringify(o)).join('\n') + '\n');
  writeFileSync(join(h, 'ci.jsonl'), [
    { at: t('21:00'), ci: 'pass' },
    { at: t('22:30'), ci: 'pass' },
  ].map((o) => JSON.stringify(o)).join('\n') + '\n');
  writeFileSync(join(h, 'train.json'), JSON.stringify({ at: t('30:00') }));
  writeFileSync(join(run, 'logs', 'h1', 'guard.log'), [
    { time: t('00:11'), tool_name: 'Read', allow: true },
    { time: t('00:12'), tool_name: 'Bash', allow: true },
    { time: t('00:13'), tool_name: 'Bash', allow: false },
  ].map((o) => JSON.stringify(o)).join('\n') + '\n');
  return run;
}

test('하달 시간을 구간으로 나눈다', () => {
  const r = analyzeHandoff(fakeRun(), 'h1');
  assert.equal(r.dispatchMs, 20 * 60_000);
  assert.equal(r.sessionMs, 19 * 60_000 + 40_000);
  assert.equal(r.sessionStartGapMs, 10_000);
  // 세션이 끝난 뒤 하달 기록이 닫히기까지(마무리) = 하달 끝 - 세션 끝
  assert.equal(r.afterSessionMs, 10_000);
  // 세 구간은 하달마다 더하면 하달 전체가 된다(중앙값끼리 빼면 안 되는 이유의 검산)
  assert.equal(r.sessionStartGapMs + r.sessionMs + r.afterSessionMs, r.dispatchMs);
  assert.deepEqual(r.workers.map((w) => w.ms), [10 * 60_000, 6 * 60_000]);
  assert.equal(r.workersBusyMs, 16 * 60_000);
  // 오퍼레이터만의 시간 = 세션 시간 - 워커 일한 시간
  assert.equal(r.operatorOnlyMs, 19 * 60_000 + 40_000 - 16 * 60_000);
  // 합치기·CI = 마지막 CI 기록 - 하달 끝, 트레인 = 트레인 기록 - 마지막 CI
  assert.equal(r.afterDispatchCiMs, 2 * 60_000 + 30_000);
  assert.equal(r.trainMs, 7 * 60_000 + 30_000);
});

test('안전장치 기록의 호출 수와 막은 수를 센다', () => {
  const r = analyzeHandoff(fakeRun(), 'h1');
  assert.equal(r.guard.calls, 3);
  assert.equal(r.guard.denied, 1);
  assert.deepEqual(r.guard.byTool, { Read: 1, Bash: 2 });
  assert.equal(r.guard.spanMs, 2_000);
});

test('없는 기록은 null로 두고 실패하지 않는다', () => {
  const run = fakeRun();
  rmSync(join(run, 'handoffs', 'h1', 'train.json'));
  rmSync(join(run, 'handoffs', 'h1', 'ci.jsonl'));
  const r = analyzeHandoff(run, 'h1');
  assert.equal(r.trainMs, null);
  assert.equal(r.afterDispatchCiMs, null);
  assert.equal(r.dispatchMs, 20 * 60_000);
});

test('하달 폴더가 없으면 명령줄이 종료 코드 2로 끝난다', () => {
  const run = fakeRun();
  const r = spawnSync(process.execPath, [cli, run, 'h9'], { encoding: 'utf8' });
  assert.equal(r.status, 2);
});

test('명령줄은 JSON을 낸다', () => {
  const r = spawnSync(process.execPath, [cli, fakeRun(), 'h1', '--json'], { encoding: 'utf8' });
  assert.equal(r.status, 0, r.stderr);
  assert.equal(JSON.parse(r.stdout).workers.length, 2);
});

test('함께 돈 워커의 시간은 겹친 만큼 한 번만 빼서, 오퍼레이터만의 시간이 음수가 되지 않는다', () => {
  const run = fakeRun();
  const t = (s) => `2026-11-22T13:${s}.000Z`;
  writeFileSync(join(run, 'handoffs', 'h1', 'workers.jsonl'), [
    { event: 'start', issue: 1, model: 'claude', time: t('01:00') },
    { event: 'start', issue: 2, model: 'claude', time: t('02:00') },
    { event: 'end', issue: 1, status: '완료', time: t('16:00') },
    { event: 'end', issue: 2, status: '완료', time: t('17:00') },
  ].map((o) => JSON.stringify(o)).join('\n'));
  const r = analyzeHandoff(run, 'h1');
  assert.equal(r.workersBusyMs, 30 * 60_000);
  // 세션 19분 40초 - 워커가 하나라도 돈 16분
  assert.equal(r.operatorOnlyMs, 3 * 60_000 + 40_000);
});

test('peak-memory.ps1: 출력이 파이프 버퍼보다 큰 프로그램도 끝까지 잰다', { skip: process.platform !== 'win32' }, () => {
  const script = join(dirname(cli), 'peak-memory.ps1');
  const r = spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script, '-Exe', process.execPath, '-ArgumentList', '-e "process.stdout.write(String(1).repeat(1e6))"', '-Runs', '1'], { encoding: 'utf8', timeout: 20_000 });
  assert.equal(r.status, 0, r.stderr);
  assert.equal(JSON.parse(r.stdout).runs, 1);
});
