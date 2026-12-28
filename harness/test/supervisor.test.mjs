import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawn, spawnSync } from 'node:child_process';
import { jobBinFromEnv, wrapWithJob } from '../../scripts/parity/oracle/supervisor.mjs';
import { launchSession } from '../../scripts/parity/oracle/operator/launch.mjs';

const made = [];
after(() => { for (const d of made) rmSync(d, { recursive: true, force: true }); });
const tmp = () => { const d = mkdtempSync(join(tmpdir(), 'sup-')); made.push(d); return d; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };
const waitFor = async (fn, ms = 6000) => { const t = Date.now(); while (Date.now() - t < ms) { if (await fn()) return true; await sleep(50); } return false; };

// 실제 감독자 실행 파일(Rust 빌드)이 있을 때만 도는 시험. 없으면 건너뛴다(통과로 세지 않는다).
const JOB = process.env.HARNESS_JOB_BIN ?? join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'rust', 'target', 'release', 'job-run.exe');
const real = existsSync(JOB);
// TERRARIUM_REQUIRE_EXE=1(윈도우 CI)이면 없어도 건너뛰지 않고 실패한다
const skip = real || process.env.TERRARIUM_REQUIRE_EXE === '1' ? false : 'job-run 실행 파일이 없다(cd rust && cargo build --release 로 만든다)';

test('꺼져 있으면(환경 변수 없음·없는 파일·위험한 경로) 그대로 직접 띄운다', () => {
  assert.equal(jobBinFromEnv({}), null);
  assert.deepEqual(wrapWithJob('claude', ['-p'], { env: {} }), { bin: 'claude', args: ['-p'] });
  assert.deepEqual(wrapWithJob('claude', ['-p'], { env: { HARNESS_JOB_BIN: join(tmpdir(), 'nope-job-run.exe') } }), { bin: 'claude', args: ['-p'] });
  const d = tmp();
  const f = join(d, 'job-run.exe');
  writeFileSync(f, '');
  assert.equal(jobBinFromEnv({ HARNESS_JOB_BIN: `${f}"; rm -rf x; "` }), null);
});

test('켜면 --parent <pid> -- <실행 파일> <인자…> 모양으로 감싼다', () => {
  const d = tmp();
  const f = join(d, 'job-run.exe');
  writeFileSync(f, '');
  assert.deepEqual(wrapWithJob('claude', ['-p', '--x'], { env: { HARNESS_JOB_BIN: f }, parentPid: 4242 }), { bin: f, args: ['--parent', '4242', '--', 'claude', '-p', '--x'] });
});

function fakeSession(dir) {
  const f = join(dir, 'fake-session.mjs');
  writeFileSync(f, `
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
const [out, mode] = process.argv.slice(2);
const worker = spawn(process.execPath, ['-e', 'setInterval(()=>{},1000)'], { detached: true, stdio: 'ignore' });
worker.unref();
writeFileSync(out + '/worker.pid', String(worker.pid));
writeFileSync(out + '/operator.pid', String(process.pid));
if (mode === 'crash') setTimeout(() => process.exit(7), 400); else setInterval(() => {}, 1000);
`);
  return f;
}

test('감독자 안에서: 오퍼레이터가 비정상 종료하면 분리된 워커가 정리되고 종료 코드가 그대로 나온다', { skip }, async () => {
  const d = tmp();
  const s = fakeSession(d);
  const r = spawnSync(JOB, ['--', process.execPath, s, d, 'crash'], { encoding: 'utf8', timeout: 15000 });
  assert.equal(r.status, 7);
  const wp = Number(readFileSync(join(d, 'worker.pid'), 'utf8'));
  assert.ok(await waitFor(() => !alive(wp), 4000), `워커 ${wp}가 남아 있다`);
});

test('감독자 안에서: 부모(하네스)가 죽으면 세션과 워커가 모두 끝난다', { skip }, async () => {
  const d = tmp();
  const s = fakeSession(d);
  // 부모 역할의 node가 감독자를 띄운다. 그 부모를 강제로 죽인다.
  const parent = spawn(process.execPath, ['-e', `
    const { spawn } = require('node:child_process');
    spawn(${JSON.stringify(JOB)}, ['--parent', String(process.pid), '--', process.execPath, ${JSON.stringify(s)}, ${JSON.stringify(d)}, 'hold'], { stdio: 'ignore' });
    setInterval(() => {}, 1000);
  `], { stdio: 'ignore' });
  assert.ok(await waitFor(() => existsSync(join(d, 'worker.pid')) && existsSync(join(d, 'operator.pid'))), '세션이 시작되지 않았다');
  const wp = Number(readFileSync(join(d, 'worker.pid'), 'utf8'));
  const op = Number(readFileSync(join(d, 'operator.pid'), 'utf8'));
  assert.ok(alive(wp) && alive(op));
  spawnSync('taskkill', ['/F', '/PID', String(parent.pid)], { stdio: 'ignore' });
  const gone = await waitFor(() => !alive(wp) && !alive(op), 5000);
  if (!gone) { for (const p of [wp, op]) { try { process.kill(p); } catch { /* 이미 끝남 */ } } }
  assert.ok(gone, '부모가 죽었는데 세션이나 워커가 남았다');
});

test('감독자를 쓰지 않으면(비교) 오퍼레이터가 죽어도 분리된 워커가 남는다', async () => {
  const d = tmp();
  const s = fakeSession(d);
  const r = spawnSync(process.execPath, [s, d, 'crash'], { encoding: 'utf8', timeout: 15000 });
  assert.equal(r.status, 7);
  const wp = Number(readFileSync(join(d, 'worker.pid'), 'utf8'));
  await sleep(500);
  const survived = alive(wp);
  try { process.kill(wp); } catch { /* 이미 끝남 */ }
  assert.ok(survived, '이 비교 시험이 알려진 한계 8번을 재현하지 못했다(그렇다면 감독자의 효과를 이 시험으로 증명할 수 없다)');
});

// launchSession 연결: 가짜 claude가 분리된 워커를 낳고 비정상 종료한다. 감독자를 켰을 때만 워커가 정리된다.
function fakeClaude(dir) {
  const f = join(dir, 'fake-claude.mjs');
  writeFileSync(f, `
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
const out = process.env.FAKE_OUT;
const worker = spawn(process.execPath, ['-e', 'setInterval(()=>{},1000)'], { detached: true, stdio: 'ignore' });
worker.unref();
writeFileSync(out + '/worker.pid', String(worker.pid));
process.stdin.resume();
setTimeout(() => process.exit(1), 400);
`);
  return f;
}
async function launchWith(env) {
  const d = tmp();
  const run = join(d, 'run').replace(/\\/g, '/');
  mkdirSync(`${run}/handoffs/h1`, { recursive: true });
  const prev = { ...process.env };
  Object.assign(process.env, { HARNESS_CLAUDE_BIN: fakeClaude(d), FAKE_OUT: d, ...env });
  if (env.HARNESS_JOB_BIN === undefined) delete process.env.HARNESS_JOB_BIN;
  try {
    const r = await launchSession({ mode: 'work', handoff: 'h1', run, harnessDir: join(d, 'harness').replace(/\\/g, '/'), issues: [7], prompt: 'p', timeoutMs: 20000 });
    await sleep(600);
    return { r, wp: Number(readFileSync(join(d, 'worker.pid'), 'utf8')) };
  } finally {
    for (const k of Object.keys(process.env)) if (!(k in prev)) delete process.env[k];
    Object.assign(process.env, prev);
  }
}

test('launchSession + 감독자 켬(HARNESS_JOB_BIN): 세션이 비정상 종료해도 분리된 워커가 정리된다', { skip }, async () => {
  const { r, wp } = await launchWith({ HARNESS_JOB_BIN: JOB });
  assert.equal(r.code, 1);
  const gone = !alive(wp);
  if (!gone) { try { process.kill(wp); } catch { /* 이미 끝남 */ } }
  assert.ok(gone, `워커 ${wp}가 남았다`);
});

test('launchSession + 감독자 끔(기본): 같은 상황에서 분리된 워커가 남는다(알려진 한계 8번, 켜기 전의 동작이 그대로임을 확인)', async () => {
  const { r, wp } = await launchWith({});
  assert.equal(r.code, 1);
  const survived = alive(wp);
  try { process.kill(wp); } catch { /* 이미 끝남 */ }
  assert.ok(survived);
});