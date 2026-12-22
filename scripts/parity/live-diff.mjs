// 네트워크·git·자식 프로세스를 쓰는 함수는 Node 원본과 구현(fn-replay)을 같은 상황에 직접 돌려 비교한다.
//   node scripts/parity/live-diff.mjs <fn-replay 실행 파일>
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, existsSync, rmSync, symlinkSync, realpathSync } from 'node:fs';
import { spawn, execFileSync } from 'node:child_process';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { harnessModule } from './module-path.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const load = (m) => import(pathToFileURL(harnessModule(root, m)).href);
const launch = await load('operator/launch.mjs');
const exec = await load('operator/model-exec.mjs');
const jev = await load('operator/jev.mjs');
const rustBin = process.argv[2];
if (!rustBin) { process.stderr.write('쓰임: node scripts/parity/live-diff.mjs <fn-replay>\n'); process.exit(2); }
const work = realpathSync.native(mkdtempSync(join(tmpdir(), 'ld-'))).replace(/\\/g, '/');
const stub = join(here, 'stub-session.mjs').replace(/\\/g, '/');

function rust(fn, args) {
  return new Promise((done, fail) => {
    const child = spawn(rustBin, [], { stdio: ['pipe', 'pipe', 'inherit'], env: process.env });
    let out = '';
    child.stdout.setEncoding('utf8');
    child.stdout.on('data', (c) => { out += c; });
    child.on('error', fail);
    child.on('close', () => { try { done(JSON.parse(out).result); } catch { done({ crashed: out.slice(0, 200) }); } });
    child.stdin.end(`${JSON.stringify({ module: 'live', fn, args })}\n`);
  });
}
const counts = {};
let bad = 0;
function same(group, label, node, impl) {
  counts[group] = (counts[group] ?? 0) + 1;
  const a = JSON.parse(JSON.stringify(node));
  if (!isDeepStrictEqual(a, impl) && bad++ < 8) process.stdout.write(`다름 ${group} ${label}\n  원본 ${JSON.stringify(a).slice(0, 600)}\n  구현 ${JSON.stringify(impl).slice(0, 600)}\n`);
}
const outcome = async (f) => { try { return { value: (await f()) ?? null }; } catch (e) { return { error: String(e.message).split('\n')[0] }; } };
const firstLine = (r) => (r && typeof r.error === 'string' ? { ...r, error: r.error.split('\n')[0] } : r);
const tree = (dir, base = dir) => (existsSync(dir) ? readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
  const p = `${dir}/${e.name}`;
  const rel = p.slice(base.length + 1);
  if (e.name === '.git') return [rel];
  return e.isSymbolicLink() ? [`${rel}@`] : e.isDirectory() ? [`${rel}/`, ...tree(p, base)] : [rel];
}).sort() : []);

// ---- Jev: 가짜 서버 ----
async function jevCases() {
  const ok = JSON.stringify({ model: 'm1', answers: { q: { type: 'noul', noul: 0.9 } } });
  const scenarios = [
    [{ status: 200, body: ok }],
    [{ status: 200, body: 'not json' }],
    [{ status: 200, body: '{"model":"m","answers":{}}' }],
    [{ status: 400, body: '{"detail":"나쁜 요청"}' }],
    [{ status: 401, body: '{"detail":{"code":1}}' }],
    [{ status: 422, body: 'plain text error' }],
    [{ status: 403, body: '' }],
    [{ status: 429, body: '{}', headers: { 'retry-after': '2' } }, { status: 200, body: ok }],
    [{ status: 429, body: 'null', headers: { 'retry-after': '999' } }, { status: 503, body: '{}' }, { status: 500, body: '{}', headers: { 'retry-after': 'soon' } }],
    [{ status: 500, body: '{}' }, { status: 200, body: ok }],
    [{ status: 200, body: ok, delayMs: 1500 }],
  ];
  const seen = {};
  const server = createServer((req, res) => {
    let body = '';
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      const [, side, i] = req.url.split('/');
      const list = (seen[`${side}/${i}`] ??= []);
      list.push({ method: req.method, auth: req.headers.authorization, type: req.headers['content-type'], body });
      const step = scenarios[Number(i)][Math.min(list.length, scenarios[Number(i)].length) - 1];
      setTimeout(() => { res.writeHead(step.status, step.headers ?? {}); res.end(step.body); }, step.delayMs ?? 0);
    });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const { port } = server.address();
  const questions = { q: { type: 'noul', ask: '맞는가' } };
  const run = async (side, url, i) => {
    // 응답을 늦추는 장면(delayMs)만 700ms 제한에 걸리게 하고, 나머지는 느린 CI 러너에서 첫 요청이 늦어도 다시 시도하지 않게 넉넉히 둔다.
    const cfg = { endpoint: url, model: 'jev-1', timeoutMs: scenarios[i]?.[0]?.delayMs ? 700 : 5000 };
    const state = { 글: '내용', n: 1 };
    if (side === 'rust') return rust('askJev', [cfg, 'k-test', state, questions]);
    const sleeps = [];
    try {
      const res = await jev.askJevWithRetry({ jev: cfg, key: 'k-test', state, questions }, { sleep: async (ms) => { sleeps.push(ms); } });
      return { value: res, attempts: res.attempts, sleeps };
    } catch (e) { return { error: e.message, retryable: e.retryable === true, sleeps }; }
  };
  for (let i = 0; i < scenarios.length; i += 1) {
    const a = await run('node', `http://127.0.0.1:${port}/node/${i}`, i);
    const b = await run('rust', `http://127.0.0.1:${port}/rust/${i}`, i);
    same('jev', `장면 ${i}`, { ...a, requests: seen[`node/${i}`] }, { ...b, requests: seen[`rust/${i}`] });
  }
  server.closeAllConnections();
  server.close();
  const closed = 'http://127.0.0.1:9/x';
  same('jev', '닫힌 포트', await run('node', closed, 0), await run('rust', closed, 0));
}

// ---- 실행 파일 찾기 ----
async function launcherCases() {
  const d = `${work}/bin`;
  const make = (p, text = '') => { mkdirSync(dirname(p), { recursive: true }); writeFileSync(p, text); };
  make(`${d}/exe/claude.exe`);
  make(`${d}/js/claude.cmd`, '@ECHO off\r\n"%_prog%"  "%dp0%\\node_modules\\c\\cli.js" %*\r\n');
  make(`${d}/js/node_modules/c/cli.js`);
  make(`${d}/native/claude.cmd`, '"%dp0%\\node_modules\\c\\bin\\claude.exe" %*\r\n');
  make(`${d}/native/node_modules/c/bin/claude.exe`);
  make(`${d}/gone/claude.cmd`, '"%dp0%\\missing.js" %*\r\n');
  make(`${d}/odd/claude.cmd`, 'echo hi\r\n');
  const norm = (r) => (r ? { bin: r.bin, args: r.args }  : null);
  const clean = (r) => (r ? JSON.parse(JSON.stringify(r).replace(/\\\\/g, '/').split(process.execPath.replace(/\\/g, '/')).join('NODE')) : null);
  const paths = ['exe', 'js', 'native', 'gone', 'odd', 'gone;js', 'odd;native', 'none', 'exe;js', ''];
  for (const p of paths) {
    const env = { PATH: p.split(';').map((x) => (x ? `${d}/${x}` : '')).join(';') };
    same('launcher', p, clean(norm(exec.launcher('claude', env))), clean(await rust('launcher', ['claude', env])));
  }
  for (const over of [`${d}/js/node_modules/c/cli.js`, `${d}/exe/claude.exe`, `${d}/nope.mjs`, '']) {
    const env = { PATH: `${d}/exe`, HARNESS_CLAUDE_BIN: over };
    same('launcher', `override ${over}`, clean(exec.launcher('claude', env)), clean(await rust('launcher', ['claude', env])));
  }
  for (const name of [`${d}/exe/claude.exe`, `${d}/nope`]) same('launcher', name, clean(exec.launcher(name, {})), clean(await rust('launcher', [name, {}])));
}

// ---- 자식 프로세스 실행 ----
const b64 = (s) => Buffer.from(s).toString('base64');
function splitBytes(text, n) {
  const bytes = Buffer.from(text);
  const out = [];
  for (let i = 0; i < bytes.length; i += n) out.push(bytes.subarray(i, i + n).toString('base64'));
  return out;
}
async function captureCases() {
  const line = `${JSON.stringify({ type: 'system', subtype: 'init', model: 'claude-x' })}\n${JSON.stringify({ type: 'result', result: '한글 답 😀', modelUsage: { 'claude-x': {} } })}\n`;
  const cases = [
    { spec: { chunks: splitBytes(line, 7), code: 0 } },
    { spec: { chunks: [b64(line)], stderr: '경고\n', code: 3 } },
    { spec: { chunks: [], code: 1 } },
    { spec: { chunks: [b64(line)], sleepMs: 6000 }, timeoutMs: 700 },
    { spec: {}, bin: `${work}/no-such.exe` },
    { spec: {}, bin: `${work}/x.cmd` },
  ];
  writeFileSync(`${work}/x.cmd`, '@echo off\r\n');
  for (const [i, c] of cases.entries()) {
    const env = { ...process.env, STUB_SPEC: JSON.stringify(c.spec) };
    const bin = c.bin ?? process.execPath;
    const observer = exec.createObserver('claude');
    const r = await exec.runCapture({ bin, args: [stub], env, stdin: '질문', timeoutMs: c.timeoutMs ?? 0, observer });
    const node = { code: r.code ?? null, stderr: r.stderr, timedOut: r.timedOut ?? false, spawnError: r.spawnError !== undefined, seen: observer.finish() };
    const impl = await rust('runCapture', [{ bin, args: [stub], env: { STUB_SPEC: env.STUB_SPEC }, cli: 'claude', stdin: '질문', timeoutMs: c.timeoutMs ?? 0 }]);
    same('capture', `${i}`, node, impl);
  }
}

// ---- 오퍼레이터 세션 ----
async function sessionCases() {
  const harnessDir = join(root, 'harness').replace(/\\/g, '/');
  const cases = [
    { mode: 'work', spec: { chunks: [b64('x')], code: 0 }, issue: 7 },
    { mode: 'research', spec: { code: 4, stderr: 'e' }, issues: [1, 2] },
    // 원본은 조각 안에서 잘린 글자를 깨뜨리므로(문제 기록 42) 글자 경계에서 나눈다
    { mode: 'advise', spec: { chunks: [b64('조언 '), b64('본문 😀\n')], code: 0 } },
    { mode: 'reflect', spec: { sleepMs: 8000 }, timeoutMs: 800 },
    { mode: 'work', spec: { code: 0 }, bin: `${work}/none.exe` },
    { mode: 'work', spec: { code: 0 }, stopped: true },
  ];
  for (const [i, c] of cases.entries()) {
    const side = async (name) => {
      const run = `${work}/s${i}-${name}`;
      mkdirSync(`${run}/handoffs/h1`, { recursive: true });
      if (c.stopped) writeFileSync(`${run}/handoffs/h1/stopped.json`, '{}');
      const tmp = `${work}/t${i}-${name}`;
      mkdirSync(tmp, { recursive: true });
      const set = { HARNESS_CLAUDE_BIN: c.bin ?? stub, STUB_SPEC: JSON.stringify(c.spec), STUB_LOG: `${run}/stub.log`, TEMP: tmp, TMP: tmp, HARNESS_OPERATOR_MODEL: 'opus' };
      const opts = { mode: c.mode, handoff: 'h1', run, harnessDir, prompt: '할 일', timeoutMs: c.timeoutMs ?? 0, ...(c.issue ? { issue: c.issue } : {}), ...(c.issues ? { issues: c.issues } : {}) };
      let result;
      if (name === 'node') {
        const saved = { ...process.env };
        Object.assign(process.env, set);
        try { const r = await launch.launchSession(opts); result = { value: { code: r.code, timedOut: r.timedOut, stdout: r.stdout ?? null, spawnError: r.spawnError !== undefined } }; }
        finally { for (const k of Object.keys(set)) { if (saved[k] === undefined) delete process.env[k]; else process.env[k] = saved[k]; } }
      } else result = await rust('launchSession', [opts, set]);
      // 다른 값(pid, 시각, 하달 폴더 해시)을 지우고 비교한다
      const scrub = (s) => s.split(run).join('RUN').split(run.replace(/\//g, '\\\\')).join('RUN').split(tmp).join('TMP').split(tmp.replace(/\//g, '\\\\')).join('TMP').replace(/sessions([\\/]+)[0-9a-f]{8}-h1/g, 'sessions$1ID-h1');
      const read = (f) => (existsSync(f) ? scrub(readFileSync(f, 'utf8')).replace(/"(pid|driverPid)": \d+/g, '"$1": N').replace(/\d{4}-\d\d-\d\dT[\d:.]+Z/g, 'TIME') : null);
      const sessions = `${tmp}/terrarium-sessions`;
      return {
        result,
        session: read(`${run}/handoffs/h1/session.json`),
        settings: read(`${run}/handoffs/h1/settings-${c.mode}.json`),
        log: read(`${run}/stub.log`),
        cwdLeft: existsSync(sessions) ? readdirSync(sessions).length : 0,
      };
    };
    const a = await side('node');
    const b = await side('rust');
    // 멈춤 표시가 있으면 가짜 CLI가 기록을 남기기 전에 끝날 수 있다
    if (c.stopped) { a.log = null; b.log = null; }
    same('session', `${i} ${c.mode}`, a, b);
  }
}

// ---- 하달 정리 ----
const git = (cwd, ...args) => execFileSync('git', ['-C', cwd, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', '-c', 'core.autocrlf=false', ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
function scene(dir, variant) {
  const memo = `${dir}/memo`;
  const run = `${dir}/run`;
  mkdirSync(memo, { recursive: true });
  mkdirSync(`${dir}/outside`, { recursive: true });
  writeFileSync(`${dir}/outside/keep.txt`, 'keep');
  if (variant !== 'not-git') {
    git(memo, 'init', '-q', '-b', 'main');
    writeFileSync(`${memo}/a.txt`, 'a');
    git(memo, 'add', 'a.txt');
    git(memo, 'commit', '-q', '-m', 'c');
    for (const b of ['h1/issue-1', 'h1/issue-2', 'integration/h1', 'h10/issue-1', 'h2/issue-3']) git(memo, 'branch', b);
  }
  if (variant === 'no-run') return { run, memo };
  mkdirSync(`${run}/handoffs/h1`, { recursive: true });
  mkdirSync(`${run}/handoffs/h2`, { recursive: true });
  writeFileSync(`${run}/handoffs/h1/session.json`, JSON.stringify({ pid: 999999999 }));
  writeFileSync(`${run}/handoffs/h2/session.json`, JSON.stringify({ pid: variant === 'ended' ? 999999999 : process.pid }));
  if (variant === 'stopped') writeFileSync(`${run}/handoffs/h2/stopped.json`, '{}');
  if (variant === 'ended') writeFileSync(`${run}/handoffs/h1/dispatch.json`, JSON.stringify({ endedAt: 'x' }));
  if (variant === 'link-worktrees') { mkdirSync(`${dir}/outside/wt/h1`, { recursive: true }); symlinkSync(`${dir}/outside/wt`, `${run}/worktrees`, 'junction'); return { run, memo }; }
  mkdirSync(`${run}/worktrees`, { recursive: true });
  if (variant === 'link-root') { symlinkSync(`${dir}/outside`, `${run}/worktrees/h1`, 'junction'); return { run, memo }; }
  if (variant !== 'not-git') {
    git(memo, 'worktree', 'add', '-q', `${run}/worktrees/h1/issue-1`, 'h1/issue-1');
    git(memo, 'worktree', 'add', '-q', `${run}/worktrees/h1/integration`, 'integration/h1');
    git(memo, 'worktree', 'add', '-q', `${run}/worktrees/h2/issue-3`, 'h2/issue-3');
    execFileSync('git', ['clone', '-q', memo, `${run}/worktrees/h1/clone`], { stdio: 'ignore' });
  } else mkdirSync(`${run}/worktrees/h1/issue-1`, { recursive: true });
  writeFileSync(`${run}/worktrees/h1/note.txt`, 'n');
  if (variant === 'link-entry') symlinkSync(`${dir}/outside`, `${run}/worktrees/h1/out`, 'junction');
  if (variant === 'link-deep') symlinkSync(`${dir}/outside`, `${run}/worktrees/h1/issue-1/deep`, 'junction');
  return { run, memo };
}
function snapshot(dir, variant) {
  const memo = `${dir}/memo`;
  const branches = variant === 'not-git' ? [] : git(memo, 'for-each-ref', '--format=%(refname:short)', 'refs/heads/').split('\n').filter(Boolean);
  const worktrees = variant === 'not-git' ? 0 : git(memo, 'worktree', 'list').split('\n').filter(Boolean).length;
  const files = tree(`${dir}/run`).filter((p) => !/(^|\/)\.git($|\/)/.test(p));
  const pruned = files.filter((p) => p.endsWith('pruned.json')).map((p) => [p, JSON.parse(readFileSync(`${dir}/run/${p}`, 'utf8')).issues]);
  return { branches, worktrees, files, pruned, outside: tree(`${dir}/outside`) };
}
async function cleanupCases() {
  const variants = ['plain', 'no-run', 'not-git', 'stopped', 'ended', 'link-worktrees', 'link-root', 'link-entry', 'link-deep'];
  const ops = [
    ['cleanupHandoff', 'h1'], ['cleanupHandoff', 'h3'], ['cleanupHandoff', 'h01'], ['removeHandoffWorktrees', 'h1'], ['handoffHasWork', 'h1'], ['handoffHasWork', 'h3'],
    ['handoffRunning', 'h1'], ['handoffRunning', 'h2'], ['prune', 'h1', [1, 2, 3]], ['prune', 'h1', [1]], ['readPruned', 'h1'],
  ];
  let n = 0;
  for (const variant of variants) {
    for (const [op, handoff, proven = []] of ops) {
      const side = async (name) => {
        const dir = `${work}/c${n}-${name}`;
        const { run, memo } = scene(dir, variant);
        const args = { op, handoff, run, memo, proven };
        const result = name === 'node'
          ? await outcome(() => {
            if (op === 'handoffHasWork') return launch.handoffHasWork({ handoff, memo });
            if (op === 'handoffRunning') return launch.handoffRunning(run, handoff);
            if (op === 'readPruned') return launch.readPruned(run, handoff);
            if (op === 'prune') return launch.pruneReflectedHandoffs({ run, memo, proven: new Set(proven) });
            return launch[op]({ handoff, run, memo });
          })
          : firstLine(await rust('cleanupOp', [args]));
        const scrub = (v) => JSON.parse(JSON.stringify(v).split(dir).join('DIR').split(dir.replace(/\//g, '\\\\')).join('DIR'));
        return { result: scrub(result), after: snapshot(dir, variant) };
      };
      same('cleanup', `${variant} ${op} ${handoff}`, await side('node'), await side('rust'));
      n += 1;
    }
  }
}

try {
  await jevCases();
  await launcherCases();
  await captureCases();
  await sessionCases();
  await cleanupCases();
} finally {
  rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
const total = Object.values(counts).reduce((a, b) => a + b, 0);
process.stdout.write(`직접 대조 ${total}건(${Object.entries(counts).map(([k, v]) => `${k} ${v}`).join(', ')}) 중 다름 ${bad}\n`);
process.exitCode = bad ? 1 : 0;
