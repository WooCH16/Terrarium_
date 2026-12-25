// 결정 8-80, 8-81(ADR 0019): 코디네이터가 하달을 백그라운드로 기다리므로, 겹치면 안 되는 하달을 막는 일은 실행 파일이 한다(종료 코드 9).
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
const SECOND = 'ba9876543210';
const DEAD_PID = 99999999;
const wait = (token) => `node ${harnessDir}/operator/wait-operator.mjs --wait ${token}`;

// 이슈 7의 하달이 있는 실행 폴더. two면 이슈 8의 하달도 돌고 있다.
function setup({ pid, done = false, startedAt = new Date().toISOString(), two = false } = {}) {
  const run = fwd(mkdtempSync(`${fwd(tmpdir())}/par-`));
  made.push(run);
  mkdirSync(`${run}/handoffs/bg`, { recursive: true });
  mkdirSync(`${run}/memo`);
  writeFileSync(`${run}/harness.json`, JSON.stringify({ harnessDir, runDir: run, targetProject: `${run}/memo`, issuesClone: `${run}/issues`, designatedRepo: 'o/r' }));
  // gh를 부르는 순간 6초 머문다: 하달이 "도는 중"인 상태를 만든다
  writeFileSync(`${run}/slow-gh.mjs`, "await new Promise((r) => setTimeout(r, 6000)); process.exitCode = 1;");
  if (pid !== undefined) {
    const entry = (token, issue) => ({ token, args: ['--issues', issue], startedAt });
    // 하나만이면 예전 버전이 쓴 모양이다(running 없음)
    const last = two ? { ...entry(SECOND, '8'), running: [entry(RUNNING, '7'), entry(SECOND, '8')] } : entry(RUNNING, '7');
    writeFileSync(`${run}/handoffs/last-wait.json`, JSON.stringify({ script: 'run-operator.mjs', ...last }));
    writeFileSync(`${run}/handoffs/bg/${RUNNING}.json`, JSON.stringify(done ? { done: true, pid, lines: [], errLines: [], code: 0 } : { done: false, pid, startedAt }));
    if (two) writeFileSync(`${run}/handoffs/bg/${SECOND}.json`, JSON.stringify({ done: false, pid, startedAt }));
  }
  const extra = { HARNESS_OPERATOR_REMOTE: '' };
  const exec = (command, ...args) => new Promise((ok) => {
    const p = spawn(nativeExe, [command, ...args], { cwd: run, env: { ...process.env, HARNESS_RUN_DIR: run, HARNESS_FOREGROUND: '', HARNESS_BG_WAIT_MS: '1500', HARNESS_GH_BIN: `${run}/slow-gh.mjs`, ...extra } });
    let out = '';
    p.stdout.on('data', (d) => { out += d; });
    p.stderr.on('data', (d) => { out += d; });
    p.on('close', (code) => ok({ code, out: out.trim() }));
  });
  const last = () => JSON.parse(readFileSync(`${run}/handoffs/last-wait.json`, 'utf8'));
  return { run, exec, extra, waits: () => readdirSync(`${run}/handoffs/bg`).filter((f) => f.endsWith('.json')).length, last: () => last().token, running: () => last().running.map((r) => r.args[1]) };
}

test('도는 하달이 하나면 다른 이슈의 하달을 함께 시작하고, 도는 것을 모두 적는다', async () => {
  const s = setup({ pid: process.pid });
  const r = await s.exec('run-operator', '--issues', '8');
  assert.equal(r.code, 8, r.out);
  assert.notEqual(s.last(), RUNNING, '옛 칸에는 가장 최근 하달을 적는다');
  assert.deepEqual(s.running(), ['7', '8']);
});

test('같은 이슈가 도는 하달에 있으면 시작하지 않고 9와 그 하달의 대기 번호를 낸다', async () => {
  const s = setup({ pid: process.pid });
  const r = await s.exec('run-operator', '--issues', '8,7');
  assert.equal(r.code, 9, r.out);
  assert.equal(r.out, `시작하지 않음: 이슈 #7은 도는 하달(--issues 7)에 이미 있습니다. 그 하달이 끝난 뒤 다시 부르세요 | 도는 하달 기다리기: ${wait(RUNNING)}`);
  assert.equal(s.waits(), 1, '새 대기 기록을 만들지 않는다');
  assert.equal(s.last(), RUNNING, '도는 하달의 대기 번호를 덮어쓰지 않는다');
});

test('이 PC에서는 둘까지, 다른 컴퓨터에서 돌리면 더 받는다', async () => {
  const s = setup({ pid: process.pid, two: true });
  const r = await s.exec('run-operator', '--issues', '9');
  assert.equal(r.code, 9, r.out);
  assert.equal(r.out, `시작하지 않음: 하달 2개가 이미 돕니다(--issues 7 / --issues 8). 동시에 2개까지입니다. 그 하달이 끝난 뒤 다시 부르세요 | 도는 하달 기다리기: ${wait(RUNNING)} 또는 ${wait(SECOND)}`);
  s.extra.HARNESS_OPERATOR_REMOTE = `${s.run}/remote.json`;
  writeFileSync(s.extra.HARNESS_OPERATOR_REMOTE, JSON.stringify({ on: true, computer: { name: 'a', host: 'pc' }, tokenFile: `${s.run}/none.bin` }));
  // 토큰이 없어 곧 실패하지만 막히지는 않는다
  assert.equal((await s.exec('run-operator', '--issues', '9')).code, 2);
  assert.deepEqual(s.running(), ['7', '8', '9']);
});

test('시작 지점 하달이 아직 돌면 시작하지 않는다', async () => {
  const s = setup({ pid: process.pid });
  mkdirSync(`${s.run}/handoffs/h1`);
  const session = (pid) => writeFileSync(`${s.run}/handoffs/h1/session.json`, JSON.stringify({ pid }));
  session(process.pid);
  const r = await s.exec('run-operator', '--issues', '8', '--base', 'h1');
  assert.equal(r.code, 9, r.out);
  assert.match(r.out, /^시작하지 않음: 시작 지점 h1이 아직 돕니다\. /);
  session(DEAD_PID);
  assert.equal((await s.exec('run-operator', '--issues', '8', '--base', 'h1')).code, 8);
});

test('막 시작해 아직 pid가 없는 하달도 도는 것으로 본다', async () => {
  const s = setup({ pid: null });
  assert.equal((await s.exec('run-operator', '--issues', '7')).code, 9);
});

test('끝났거나, 프로세스가 죽었거나, 시작하다 만 지 오래된 하달은 막지 않고 목록에서 빠진다', async () => {
  const old = new Date(Date.now() - 10 * 60 * 1000).toISOString();
  const runs = [{ pid: process.pid, done: true }, { pid: DEAD_PID }, { pid: null, startedAt: old }, {}].map((o) => setup(o));
  const results = await Promise.all(runs.map((s) => s.exec('run-operator', '--issues', '7')));
  for (const [i, r] of results.entries()) {
    assert.equal(r.code, 8, `${i}: ${r.out}`);
    assert.notEqual(runs[i].last(), RUNNING);
    assert.deepEqual(runs[i].running(), ['7']);
  }
});

test('같은 순간에 여럿을 띄워도 한도를 넘지 않고, 같은 이슈는 하나만 시작한다', async () => {
  const [many, same] = [setup(), setup()];
  const [r, q] = await Promise.all([['7', '8', '9'].map((n) => many.exec('run-operator', '--issues', n)), ['7', '7'].map((n) => same.exec('run-operator', '--issues', n))].map((l) => Promise.all(l)));
  assert.deepEqual(r.map((x) => x.code).sort(), [8, 8, 9], r.map((x) => x.out).join('\n'));
  assert.deepEqual([many.waits(), many.running().length], [2, 2]);
  assert.deepEqual(q.map((x) => x.code).sort(), [8, 9], q.map((x) => x.out).join('\n'));
});

test('조사는 도는 하달을 기다리지 않는다', async () => {
  const s = setup({ pid: process.pid });
  const r = await s.exec('run-research', '--issue', '9');
  assert.equal(r.code, 8, r.out);
  assert.equal(s.last(), RUNNING);
});
