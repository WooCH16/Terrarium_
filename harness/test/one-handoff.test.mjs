// 결정 8-80: 코디네이터가 하달을 백그라운드로 기다리므로, 작업 하달을 한 번에 하나로 지키는 일은 실행 파일이 한다(종료 코드 9).
import { after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { nativeExe, nativeTest as test } from './helpers/native-exe.mjs';

const fwd = (p) => p.split(String.fromCharCode(92)).join('/');
const harnessDir = fwd(fileURLToPath(new URL('..', import.meta.url))).replace(/\/$/, '');
const made = [];
after(() => { for (const d of made) { try { rmSync(d, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 }); } catch { /* 무시 */ } } });

const RUNNING = '0123456789ab';
const DEAD_PID = 99999999;

function setup({ pid, done = false, startedAt = new Date().toISOString() } = {}) {
  const run = fwd(mkdtempSync(`${fwd(tmpdir())}/one-`));
  made.push(run);
  mkdirSync(`${run}/handoffs/bg`, { recursive: true });
  mkdirSync(`${run}/memo`);
  writeFileSync(`${run}/harness.json`, JSON.stringify({ harnessDir, runDir: run, targetProject: `${run}/memo`, issuesClone: `${run}/issues`, designatedRepo: 'o/r' }));
  // gh를 부르는 순간 6초 머문다: 하달이 "도는 중"인 상태를 만든다
  writeFileSync(`${run}/slow-gh.mjs`, "await new Promise((r) => setTimeout(r, 6000)); process.exitCode = 1;");
  if (pid !== undefined) {
    writeFileSync(`${run}/handoffs/last-wait.json`, JSON.stringify({ token: RUNNING, script: 'run-operator.mjs', args: ['--issues', '7'], startedAt }));
    writeFileSync(`${run}/handoffs/bg/${RUNNING}.json`, JSON.stringify(done ? { done: true, pid, lines: [], errLines: [], code: 0 } : { done: false, pid, startedAt }));
  }
  const exec = (command, ...args) => new Promise((ok) => {
    const p = spawn(nativeExe, [command, ...args], { cwd: run, env: { ...process.env, HARNESS_RUN_DIR: run, HARNESS_FOREGROUND: '', HARNESS_BG_WAIT_MS: '1500', HARNESS_GH_BIN: `${run}/slow-gh.mjs` } });
    let out = '';
    p.stdout.on('data', (d) => { out += d; });
    p.stderr.on('data', (d) => { out += d; });
    p.on('close', (code) => ok({ code, out: out.trim() }));
  });
  return { run, exec, waits: () => readdirSync(`${run}/handoffs/bg`).filter((f) => f.endsWith('.json')).length, last: () => JSON.parse(readFileSync(`${run}/handoffs/last-wait.json`, 'utf8')).token };
}

test('작업 하달이 돌고 있으면 새 하달을 시작하지 않고 9와 그 하달의 대기 번호를 낸다', async () => {
  const s = setup({ pid: process.pid });
  const r = await s.exec('run-operator', '--issues', '8');
  assert.equal(r.code, 9, r.out);
  assert.equal(r.out, `시작하지 않음: 다른 하달(--issues 7)이 아직 돕니다. 하달은 한 번에 하나입니다. 그 하달이 끝난 뒤 다시 부르세요 | 도는 하달 기다리기: node ${harnessDir}/operator/wait-operator.mjs --wait ${RUNNING}`);
  assert.equal(s.waits(), 1, '새 대기 기록을 만들지 않는다');
  assert.equal(s.last(), RUNNING, '도는 하달의 대기 번호를 덮어쓰지 않는다');
});

test('막 시작해 아직 pid가 없는 하달도 도는 것으로 본다', async () => {
  const s = setup({ pid: null });
  assert.equal((await s.exec('run-operator', '--issues', '8')).code, 9);
});

test('끝났거나, 프로세스가 죽었거나, 시작하다 만 지 오래된 하달은 막지 않는다', async () => {
  const old = new Date(Date.now() - 10 * 60 * 1000).toISOString();
  const runs = [{ pid: process.pid, done: true }, { pid: DEAD_PID }, { pid: null, startedAt: old }, {}].map((o) => setup(o));
  const results = await Promise.all(runs.map((s) => s.exec('run-operator', '--issues', '8')));
  for (const [i, r] of results.entries()) {
    assert.equal(r.code, 8, `${i}: ${r.out}`);
    assert.notEqual(runs[i].last(), RUNNING);
  }
});

test('두 하달을 같은 순간에 띄워도 하나만 시작한다', async () => {
  const s = setup();
  const r = await Promise.all([s.exec('run-operator', '--issues', '7'), s.exec('run-operator', '--issues', '8')]);
  assert.deepEqual(r.map((x) => x.code).sort(), [8, 9], r.map((x) => x.out).join('\n'));
  assert.equal(s.waits(), 1);
});

test('조사는 도는 하달을 기다리지 않는다', async () => {
  const s = setup({ pid: process.pid });
  const r = await s.exec('run-research', '--issue', '9');
  assert.equal(r.code, 8, r.out);
  assert.equal(s.last(), RUNNING);
});
