// 3단계 시험: "서버 하나가 오퍼레이터·워커 세션을 맡는" 구조(rust/src/bin/trial_server.rs)를 가짜 오퍼레이터·워커로 시험한다.
//   node scripts/server-trial/run-trial.mjs <trial-server 실행 파일> [--json]
// 모델도 gh도 부르지 않는다. 항목마다 현재 구조(Node가 세션을 직접 띄움)와 서버 방식을 같은 조건으로 비교해 통과·실패와 근거를 낸다.
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import net from 'node:net';

const exe = process.argv[2];
if (!exe) { process.stderr.write('쓰임: node scripts/server-trial/run-trial.mjs <trial-server 실행 파일> [--json]\n'); process.exit(2); }
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };
const waitFor = async (fn, ms = 6000) => { const t = Date.now(); while (Date.now() - t < ms) { if (await fn()) return true; await sleep(50); } return false; };
const fwd = (p) => p.replace(/\\/g, '/');

const root = mkdtempSync(join(tmpdir(), 'trial-'));
const run = fwd(root);
const wt = `${run}/worktrees/h1/issue-7`;
for (const d of [wt, `${run}/issues/.drafts`, `${run}/memo`, `${run}/worktrees/h1/integration`, `${run}/out`]) mkdirSync(d, { recursive: true });
const config = { designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: `${run}/memo`, harnessDir: fwd(join(process.cwd(), 'harness')), runDir: run };
writeFileSync(`${run}/harness.json`, JSON.stringify(config));

// 가짜 세션 프로그램: mode에 따라 일한다.
const fake = `${run}/fake-session.mjs`;
writeFileSync(fake, `
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
const [out, mode, ms] = process.argv.slice(2);
const w = (n, t) => writeFileSync(out + '/' + n, t);
if (mode === 'env' || mode === 'env-hold') { w('env.json', JSON.stringify(process.env)); }
if (mode === 'spawn-worker-crash') {
  const worker = spawn(process.execPath, ['-e', 'setInterval(()=>{},1000)'], { detached: true, stdio: 'ignore' });
  worker.unref(); w('worker.pid', String(worker.pid));
  setTimeout(() => process.exit(1), 400);
} else if (mode === 'spawn-worker-hold') {
  const worker = spawn(process.execPath, ['-e', 'setInterval(()=>{},1000)'], { detached: true, stdio: 'ignore' });
  worker.unref(); w('worker.pid', String(worker.pid)); w('operator.pid', String(process.pid));
  setInterval(() => {}, 1000);
} else if (mode === 'sleep') {
  setTimeout(() => { w('done', 'ok'); process.exit(0); }, Number(ms));
} else if (mode === 'env-hold') { setInterval(() => {}, 1000); }
else { setTimeout(() => process.exit(0), 100); }
`);

const results = [];
const rec = (item, pass, evidence) => { results.push({ item, pass, evidence }); process.stderr.write(`${pass ? '통과' : '실패'}  ${item}: ${evidence}\n`); };

async function startServer(extraEnv = {}) {
  const p = spawn(exe, ['serve', '--config', `${run}/harness.json`], { env: { ...process.env, ...extraEnv }, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
  const first = await new Promise((resolve, reject) => { let b = ''; p.stdout.on('data', (d) => { b += d; if (b.includes('\n')) resolve(JSON.parse(b.split('\n')[0])); }); p.on('exit', () => reject(new Error('서버가 바로 끝났다'))); setTimeout(() => reject(new Error('서버 시작 시간 초과')), 5000); });
  return { proc: p, port: first.port, control: first.control, addr: `127.0.0.1:${first.port}` };
}
const ask = (srv, req) => new Promise((resolve, reject) => {
  const s = net.connect(srv.port, '127.0.0.1', () => s.write(JSON.stringify(req) + '\n'));
  let b = ''; s.on('data', (d) => { b += d; if (b.includes('\n')) { s.end(); resolve(JSON.parse(b.split('\n')[0])); } }); s.on('error', reject); setTimeout(() => reject(new Error('응답 시간 초과')), 5000);
});
const startSession = (srv, id, role, mode, extra = {}) => ask(srv, { cmd: 'start', token: srv.control, id, ...role, argv: [process.execPath, fake, `${run}/out/${id}`, mode, ...(extra.ms ? [String(extra.ms)] : [])], cwd: run, env: extra.env });
const WORK = { role: 'operator-work', handoff: 'h1' };
const WORKER = { role: 'worker', handoff: 'h1', issue: 7, worktree: wt };
const outDir = (id) => { mkdirSync(`${run}/out/${id}`, { recursive: true }); return `${run}/out/${id}`; };
const client = (envObj, input) => spawnSync(exe, ['check'], { input: JSON.stringify(input), env: { ...process.env, ...envObj }, encoding: 'utf8' });

let server;
try {
  // ---- 1. 오퍼레이터가 끝나거나 죽었을 때 워커가 정리되는가 ----
  {
    const d = outDir('base1');
    const op = spawn(process.execPath, [fake, d, 'spawn-worker-crash'], { stdio: 'ignore', windowsHide: true });
    await new Promise((r) => op.on('exit', r));
    await sleep(800);
    const wp = Number(readFileSync(`${d}/worker.pid`, 'utf8'));
    const still = alive(wp);
    if (still) process.kill(wp);
    rec('1a 현재 구조: 오퍼레이터가 비정상 종료하면 분리된 워커가 남는다(알려진 한계 8번의 재현)', still, `오퍼레이터 종료 0.8초 뒤 워커 pid ${wp} 생존=${still}`);
  }
  server = await startServer({ FAKE_SECRET: 'topsecret-value' });
  {
    const d = outDir('s1');
    await startSession(server, 's1', WORK, 'spawn-worker-crash');
    const ok = await waitFor(() => existsSync(`${d}/worker.pid`));
    const wp = ok ? Number(readFileSync(`${d}/worker.pid`, 'utf8')) : 0;
    const gone = ok && await waitFor(() => !alive(wp), 4000);
    if (ok && !gone) process.kill(wp);
    rec('1b 서버 방식: 오퍼레이터가 비정상 종료하면 그 세션의 워커가 정리된다', gone, `워커 pid ${wp} 정리됨=${gone}(주 프로세스 종료를 100ms 간격으로 보고 Job 전체를 끝냄)`);
  }
  {
    const d = outDir('s1b');
    await startSession(server, 's1b', WORK, 'spawn-worker-hold');
    await waitFor(() => existsSync(`${d}/worker.pid`));
    const wp = Number(readFileSync(`${d}/worker.pid`, 'utf8')); const op = Number(readFileSync(`${d}/operator.pid`, 'utf8'));
    const r = await ask(server, { cmd: 'kill', token: server.control, id: 's1b' });
    const gone = await waitFor(() => !alive(wp) && !alive(op), 4000);
    if (!gone) { try { process.kill(wp); process.kill(op); } catch { /* 이미 끝남 */ } }
    rec('1c 서버 방식: 서버가 세션을 중지하면 오퍼레이터와 워커 트리가 모두 끝난다', gone && r.ok, `kill 응답 ${JSON.stringify(r)}, 오퍼레이터 ${op}·워커 ${wp} 정리됨=${gone}`);
  }

  // ---- 2. 하달 2개 동시 처리 ----
  {
    const t0 = Date.now();
    const [a, b] = [outDir('c1'), outDir('c2')];
    const ra = await startSession(server, 'c1', WORK, 'sleep', { ms: 1500 });
    const rb = await startSession(server, 'c2', { ...WORK, handoff: 'h2' }, 'sleep', { ms: 1500 });
    const done = await waitFor(() => existsSync(`${a}/done`) && existsSync(`${b}/done`), 6000);
    const wall = Date.now() - t0;
    rec('2 서버 방식: 하달 2개(h1·h2)를 동시에 처리한다', ra.ok && rb.ok && done && wall < 2800, `1.5초짜리 두 세션이 모두 끝남=${done}, 전체 ${wall}ms(직렬이면 3000ms 이상)`);
  }

  // ---- 3. 워커가 서버의 비밀값을 못 보는가 ----
  {
    const d = outDir('e1');
    await startSession(server, 'e1', WORKER, 'env');
    await waitFor(() => existsSync(`${d}/env.json`));
    const env = JSON.parse(readFileSync(`${d}/env.json`, 'utf8'));
    const naiveD = outDir('e2');
    const naive = spawnSync(process.execPath, [fake, naiveD, 'env'], { env: { ...process.env, FAKE_SECRET: 'topsecret-value' } });
    const naiveEnv = JSON.parse(readFileSync(`${naiveD}/env.json`, 'utf8'));
    const hidden = !('FAKE_SECRET' in env) && !Object.values(env).some((v) => String(v).includes('topsecret-value'));
    rec('3 서버 방식: 서버 환경의 비밀값이 세션에 보이지 않는다(허용 목록만 전달)', hidden && Object.keys(env).some((k) => k.toUpperCase() === 'PATH') && 'HARNESS_SESSION_TOKEN' in env, `세션 env 키 ${Object.keys(env).length}개, FAKE_SECRET 숨김=${hidden}, 대조(허용 목록 없이 그대로 물려주면) 보임=${'FAKE_SECRET' in naiveEnv}, 서버 control 토큰 숨김=${!Object.values(env).includes(server.control)}`);
    void naive;
  }

  // ---- 5. 역할별 안전장치가 세션별로 적용되는가 (4보다 먼저: 서버가 살아 있어야 한다) ----
  {
    const dw = outDir('rw'); const dop = outDir('rop');
    await startSession(server, 'rw', WORKER, 'env-hold');
    await startSession(server, 'rop', WORK, 'env-hold');
    await waitFor(() => existsSync(`${dw}/env.json`) && existsSync(`${dop}/env.json`));
    const pick = (d) => { const e = JSON.parse(readFileSync(`${d}/env.json`, 'utf8')); return { HARNESS_SERVER: e.HARNESS_SERVER, HARNESS_SESSION_ID: e.HARNESS_SESSION_ID, HARNESS_SESSION_TOKEN: e.HARNESS_SESSION_TOKEN }; };
    const ew = pick(dw); const eop = pick(dop);
    const write = { tool_name: 'Write', tool_input: { file_path: `${wt}/a.txt`, content: 'x' }, cwd: wt };
    const w = client(ew, write); const o = client(eop, write);
    rec('5a 같은 입력(워커 워크트리 안 Write)에 세션 역할대로 다르게 판정한다: worker는 허용, operator-work는 거부', w.status === 0 && o.status === 2, `worker 종료 ${w.status}, operator-work 종료 ${o.status} (${o.stderr.trim().slice(0, 60)})`);
    const cross = client({ ...ew, HARNESS_SESSION_ID: 'rop' }, write);
    rec('5b 다른 세션의 id에 자기 토큰을 쓰면 거부한다', cross.status === 2, `종료 ${cross.status} (${cross.stderr.trim().slice(0, 60)})`);
    const ctrl = await ask({ port: server.port }, { cmd: 'start', token: ew.HARNESS_SESSION_TOKEN, id: 'evil', role: 'worker', handoff: 'h1', issue: 1, worktree: wt, argv: [process.execPath, '-e', '0'] });
    const kill = await ask({ port: server.port }, { cmd: 'kill', token: ew.HARNESS_SESSION_TOKEN, id: 'rop' });
    rec('5c 세션 토큰으로는 세션을 시작·중지할 수 없다(control 토큰만 가능)', ctrl.ok === false && kill.ok === false, `start 응답 ${JSON.stringify(ctrl)}, kill 응답 ${JSON.stringify(kill)}`);
    const bad = await ask({ port: server.port }, { cmd: 'start', token: server.control, id: 'bad', role: 'worker', handoff: 'h1', issue: 1, argv: [process.execPath, '-e', '0'] });
    rec('5d 역할 인자가 잘못되면(worker에 worktree 없음) 세션을 시작하지 않는다', bad.ok === false, `응답 ${JSON.stringify(bad)}`);

    // 서버 경유 판정의 지연: 훅 클라이언트(프로세스 시작 포함)를 30번 부른다. 비교 대상은 같은 PC의 guard.exe(약 24ms)와 guard.mjs(약 74ms).
    {
      const times = [];
      for (let i = 0; i < 31; i++) { const t0 = process.hrtime.bigint(); client(ew, write); times.push(Number(process.hrtime.bigint() - t0) / 1e6); }
      times.shift();
      times.sort((a, b) => a - b);
      rec('6 서버 경유 판정 한 번의 시간(클라이언트 프로세스 시작 포함, 중앙)', true, `중앙 ${times[15].toFixed(1)}ms, p95 ${times[28].toFixed(1)}ms, 최소 ${times[0].toFixed(1)}ms (비교: guard.exe 약 24ms, guard.mjs 약 74ms)`);
    }
    // ---- 4. 서버 고장 때 닫히는가 ----
    const wpid = (() => { try { return Number(readFileSync(`${dw}/operator.pid`, 'utf8')); } catch { return 0; } })();
    void wpid;
    const st = await ask(server, { cmd: 'status', token: server.control });
    const liveBefore = st.sessions.filter((s) => s.alive).map((s) => s.id);
    // 세션 프로세스 pid를 얻으려고 env-hold 세션 프로그램이 쓴 env에는 pid가 없으므로, 서버 종료 뒤 status 대신 생존을 파일 갱신으로 본다.
    const hb = `${run}/out/rw/beat`; // 하트비트 대신: 서버 종료 직후 세션이 새 파일을 쓸 수 있는지로 본다 → 아래에서 직접 pid를 세션 프로그램에 기록하게 한다.
    void hb;
    const dd = outDir('k1');
    await startSession(server, 'k1', WORK, 'spawn-worker-hold');
    await waitFor(() => existsSync(`${dd}/worker.pid`));
    const kw = Number(readFileSync(`${dd}/worker.pid`, 'utf8')); const kop = Number(readFileSync(`${dd}/operator.pid`, 'utf8'));
    spawnSync('taskkill', ['/F', '/PID', String(server.proc.pid)], { stdio: 'ignore' });
    const gone = await waitFor(() => !alive(kop) && !alive(kw), 5000);
    if (!gone) { try { process.kill(kop); process.kill(kw); } catch { /* 이미 끝남 */ } }
    rec('4a 서버 프로세스가 강제 종료되면 세션 트리(오퍼레이터·워커)가 모두 끝난다', gone, `서버 종료 전 살아 있던 세션 ${liveBefore.length}개, 오퍼레이터 ${kop}·워커 ${kw} 정리됨=${gone}(Job 핸들이 닫히며 KILL_ON_JOB_CLOSE)`);
    const c = client(ew, write);
    rec('4b 서버가 없으면 훅 클라이언트는 거부한다(닫힘)', c.status === 2, `종료 ${c.status} (${c.stderr.trim().slice(0, 70)})`);
    const c2 = client({}, write);
    rec('4c 세션 정보가 없는 클라이언트도 거부한다', c2.status === 2, `종료 ${c2.status} (${c2.stderr.trim().slice(0, 70)})`);
    const hb2 = spawnSync(exe, ['check'], { input: '{not json', env: { ...process.env, ...ew }, encoding: 'utf8' });
    rec('4d 입력이 깨져도 거부한다', hb2.status === 2, `종료 ${hb2.status}`);
  }
} catch (e) {
  rec('시험 진행', false, String(e?.stack ?? e).slice(0, 300));
} finally {
  try { if (server?.proc && !server.proc.killed) spawnSync('taskkill', ['/F', '/T', '/PID', String(server.proc.pid)], { stdio: 'ignore' }); } catch { /* 이미 끝남 */ }
  await sleep(300);
  rmSync(root, { recursive: true, force: true });
}
const pass = results.filter((r) => r.pass).length;
if (process.argv.includes('--json')) process.stdout.write(JSON.stringify(results, null, 1) + '\n');
process.stdout.write(`\n항목 ${results.length}개 중 통과 ${pass}, 실패 ${results.length - pass}\n`);
if (pass !== results.length) process.exitCode = 1;
