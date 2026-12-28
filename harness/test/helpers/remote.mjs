// 원격 오퍼레이터 시험의 무대: 가짜 ssh·scp로 이 PC의 다른 폴더를 원격 컴퓨터처럼 쓴다.
import { after } from 'node:test';
import { nativeExe } from './native-exe.mjs';
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';

const fwd = (p) => p.split(String.fromCharCode(92)).join('/');
const harness = fwd(fileURLToPath(new URL('../..', import.meta.url))).replace(/\/$/, '');
const made = [];
after(() => {
  // 떠 있는 서버가 폴더를 쥐고 있다: 이 시험이 띄운 것만 끝낸다
  for (const d of made) { const pid = serverPid(`${d}/home`); if (pid) spawnSync('taskkill', ['/F', '/PID', String(pid)]); }
  for (const d of made) { try { rmSync(d, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }); } catch { /* 무시 */ } }
});
export const json = (f) => JSON.parse(readFileSync(f, 'utf8'));
// 이 폴더의 서버가 살아 있으면 그 pid
export const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };
export function serverPid(home) {
  const f = `${home}/.terrarium-remote/server.json`;
  if (!existsSync(f)) return null;
  const { pid } = json(f);
  return alive(pid) ? pid : null;
}
// 뒤에서 돌던 명령이 남긴 말(마지막 무대의 것). 기다리던 것이 오지 않은 까닭은 대개 여기 있다
const bgSaid = () => {
  const d = `${made.at(-1)}/run/handoffs/bg`;
  return existsSync(d) ? readdirSync(d).filter((n) => n.endsWith('.json')).map((n) => { try { const r = json(`${d}/${n}`); return `\n뒤에서 돌던 명령(${r.done ? `종료 코드 ${r.code}` : '도는 중'}): ${[...(r.lines ?? []), ...(r.errLines ?? [])].join('\n')}`; } catch { return ''; } }).join('') : '';
};
// ok()가 참이 될 때까지 기다린다. during은 그동안 돌고 있어야 하는 명령들(start의 답): 하나라도 먼저 끝나면 기다리지 않고 실패한다
export const until = async (what, ok, ms = 40000, during = []) => {
  let gone = null;
  for (const p of during) p.then((r) => { gone ??= r; });
  for (const end = Date.now() + ms; Date.now() < end;) {
    const early = gone; // 먼저 읽는다: 끝나기 직전에 온 것을 놓치지 않는다
    if (ok()) return;
    if (early) assert.fail(`기다리던 명령이 먼저 끝남: ${what}\n종료 코드 ${early.status}\n${early.stdout}${early.stderr}`);
    await new Promise((r) => setTimeout(r, 100));
  }
  assert.fail(`기다렸지만 오지 않음: ${what}${bgSaid()}`);
};
export const files = (d) => readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(`${d}/${e.name}`) : [`${d}/${e.name}`]));

// 토큰 자리의 시험값. 모양이 진짜 토큰과 다르다.
export const TOKENS = { claude: 'test-claude-value-1', gh: 'test-gh-value-2', meta: 'test-meta-value-3', gemini: 'test-gemini-value-4' };

const FAKE_GH = `
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
const a = process.argv.slice(2);
if (a[0] === 'auth') { console.log('${TOKENS.gh}'); process.exit(0); }
if (a[1] === 'graphql') { console.error('gh: 가짜는 graphql을 모른다'); process.exit(1); }
if (a[0] === 'label') { console.log('[]'); process.exit(0); }
if (a[0] === 'api') { console.log('[]'); process.exit(0); }
// 이슈마다 파일이 따로다: 함께 쓰면 동시에 도는 하달이 반쯤 쓰인 파일을 읽는다(문제 기록 106)
const n = a[2]; const file = process.env.FAKE_GH_STATE + '.' + n;
if (a[1] === 'edit') { writeFileSync(file, a[a.indexOf('--add-label') + 1]); process.exit(0); }
const label = existsSync(file) ? readFileSync(file, 'utf8') : '';
console.log(JSON.stringify({ number: Number(n), title: 't', state: 'OPEN', body: process.env.FAKE_BODY ?? '본문', url: 'https://x/issues/' + n, labels: label ? [{ name: label }] : [], comments: [] }));
`;
const FAKE_PI = `if (process.argv.includes('print-bearer-token')) console.log('${TOKENS.meta}'); else process.exit(1);`;
// 오퍼레이터 세션 시늉: 이슈 브랜치에 커밋 하나를 만들고 끝난다. FAKE_HOLD 파일이 있는 동안은 기다린다.
const FAKE_CLAUDE = `
import { execFileSync, spawnSync } from 'node:child_process';
import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
const prompt = readFileSync(0, 'utf8');
// 값은 적지 않는다: 시험값의 이름, 아니면 '모르는 값'
const known = ${JSON.stringify(Object.fromEntries(Object.entries(TOKENS).map(([k, v]) => [v, k])))}; const label = (v) => (v === undefined ? null : known[v] ?? '모르는 값');
const names = ['CLAUDE_CODE_OAUTH_TOKEN', 'TERRARIUM_CLAUDE_WORKER_TOKEN', 'GH_TOKEN', 'META_API_KEY', 'GEMINI_API_KEY', 'ANTHROPIC_API_KEY', 'TYPESAFE_API_KEY'];
const seenEnv = () => Object.fromEntries(names.map((k) => [k, label(process.env[k])]));
// 워커로 불렸을 때(워커에게는 HARNESS_RUN_DIR이 가지 않는다)
if (!process.env.HARNESS_RUN_DIR) { writeFileSync(process.env.FAKE_SEEN + '.worker', JSON.stringify(seenEnv())); process.exit(0); }
const run = process.env.HARNESS_RUN_DIR; const c = JSON.parse(readFileSync(run + '/harness.json', 'utf8'));
const h = /- 하달: (h\\d+)/.exec(prompt)[1]; const n = /- 이슈: #(\\d+)/.exec(prompt)[1];
writeFileSync(process.env.FAKE_SEEN, JSON.stringify({ env: seenEnv(), argv: process.argv.slice(2), run }));
appendFileSync(run + '/handoffs/' + h + '/workers.jsonl', JSON.stringify({ event: 'start', issue: Number(n), model: 'claude' }) + '\\n');
if (process.env.FAKE_WORKER) {
  // 진짜 Claude Code는 자기가 띄우는 명령의 환경에서 CLAUDE_CODE_OAUTH_TOKEN을 지운다(2.1.355에서 확인).
  // 다른 모델의 키도 빼서, 실패할 때 진짜 Pi로 넘어가지 않게 한다.
  const env = { ...process.env }; for (const k of ['CLAUDE_CODE_OAUTH_TOKEN', 'META_API_KEY', 'GEMINI_API_KEY']) delete env[k];
  const w = spawnSync(c.harnessDir + '/bin/terrarium-harness.exe', ['run-worker', '--handoff', h, '--issue', n, '--model', 'claude'], { cwd: run, env, encoding: 'utf8' });
  writeFileSync(process.env.FAKE_SEEN + '.out', w.stdout + w.stderr);
}
const git = (...a) => execFileSync('git', ['-C', c.targetProject, '-c', 'user.name=t', '-c', 'user.email=t@localhost', ...a], { encoding: 'utf8' }).trim();
const sha = git('commit-tree', 'refs/heads/main^{tree}', '-p', 'refs/heads/main', '-m', '이슈 ' + n);
git('update-ref', 'refs/heads/' + h + '/issue-' + n, sha); git('update-ref', 'refs/heads/integration/' + h, sha);
while (existsSync(process.env.FAKE_HOLD) || existsSync(process.env.FAKE_HOLD + '-' + n)) await new Promise((r) => setTimeout(r, 100));
appendFileSync(run + '/handoffs/' + h + '/workers.jsonl', JSON.stringify({ event: 'end', issue: Number(n), status: '완료' }) + '\\n');
`;
// 가짜 ssh: 원격 홈에서 명령을 cmd로 돌린다. 인자와 자기 pid를 남겨 시험이 연결을 끊을 수 있게 한다.
const FAKE_SSH = `
import { spawn } from 'node:child_process';
import { appendFileSync, existsSync } from 'node:fs';
const a = process.argv.slice(2); appendFileSync(process.env.FAKE_SSH_LOG, JSON.stringify(a) + '\\n');
if (existsSync(process.env.FAKE_DOWN)) { console.error('ssh: connect to host pc port 22: Connection timed out'); process.exit(255); }
const env = { ...process.env, ANTHROPIC_API_KEY: 'test-stale', CLAUDE_CODE_OAUTH_TOKEN: 'test-stale' };
for (const k of ['META_API_KEY', 'GEMINI_API_KEY', 'TYPESAFE_API_KEY', 'HARNESS_RUN_DIR', 'HARNESS_BG_WAIT_MS', 'HARNESS_OPERATOR_REMOTE']) delete env[k];
// 파이프로 이어야 이 프로세스가 끝날 때 원격 프로그램의 입력도 닫힌다(진짜 ssh처럼)
const opts = { cwd: process.env.FAKE_HOME, env, windowsHide: true, windowsVerbatimArguments: true };
// 진짜 SSH 서버처럼 원격 프로그램을 '빠져나갈 수 있는 작업 개체'의 바로 안에 둔다(Node가 직접 띄운 자식이 그렇다).
// cmd를 거치면 그 밖으로 나가, 빠져나가기를 막는 환경(GitHub 러너)의 작업 개체만 남는다.
const agent = /^(\\S+\\.exe) (remote-agent(?: server\\S*)?)$/.exec(a.at(-1));
const c = agent ? spawn(process.env.FAKE_HOME + '/' + agent[1], agent[2].split(' '), opts) : spawn('cmd', ['/d', '/s', '/c', a.at(-1)], opts);
process.stdin.pipe(c.stdin); c.stdout.pipe(process.stdout); c.stderr.pipe(process.stderr); c.stdin.on('error', () => {});
c.on('close', (code) => process.exit(code ?? 1));
const watch = setInterval(() => { if (existsSync(process.env.FAKE_DOWN)) process.exit(255); }, 50); watch.unref();
`;
const FAKE_SCP = `
import { copyFileSync } from 'node:fs';
const a = process.argv.slice(2); copyFileSync(a.at(-2), process.env.FAKE_HOME + '/' + a.at(-1).split(':').at(-1));
`;

export function setup({ serverless = false } = {}) {
  const root = fwd(mkdtempSync(`${fwd(tmpdir())}/remote-`));
  made.push(root);
  const [run, home, seen] = [`${root}/run`, `${root}/home`, `${root}/seen.json`];
  const memo = `${run}/memo`;
  for (const d of [`${run}/handoffs`, memo, home]) mkdirSync(d, { recursive: true });
  const git = (...a) => execFileSync('git', ['-C', memo, '-c', 'user.name=t', '-c', 'user.email=t@localhost', ...a], { encoding: 'utf8' }).trim();
  git('init', '-q', '-b', 'main');
  writeFileSync(`${memo}/a.txt`, 'a\n');
  git('add', '.');
  git('commit', '-q', '-m', '처음');
  // 원격으로 보낼 하네스: 필요한 것만 둔 사본(시험과 e2e는 애초에 보내지 않는다)
  const copy = `${root}/harness`;
  cpSync(harness, copy, { recursive: true, filter: (f) => !/[\\/]harness[\\/](test|e2e|third-party)([\\/]|$)/.test(f) });
  writeFileSync(`${run}/harness.json`, JSON.stringify({ designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: memo, projectName: 'memo', worktrees: `${run}/worktrees`, harnessDir: copy, runDir: run }));
  const script = (name, text) => { writeFileSync(`${root}/${name}`, text); return `${root}/${name}`; };
  writeFileSync(`${root}/gh.json`, '{}');
  const env = {
    ...process.env, HARNESS_RUN_DIR: run, HARNESS_FOREGROUND: '', HARNESS_OPERATOR_REMOTE: `${root}/remote.json`, HARNESS_BG_WAIT_MS: '60000',
    HARNESS_SSH_BIN: script('ssh.mjs', FAKE_SSH), HARNESS_SCP_BIN: script('scp.mjs', FAKE_SCP), HARNESS_GH_BIN: script('gh.mjs', FAKE_GH), HARNESS_PI_BIN: script('pi.mjs', FAKE_PI), HARNESS_CLAUDE_BIN: script('claude.mjs', FAKE_CLAUDE),
    FAKE_SSH_LOG: `${root}/ssh.log`, FAKE_HOME: home, FAKE_GH_STATE: `${root}/gh.json`, FAKE_SEEN: seen, FAKE_HOLD: `${root}/hold`, FAKE_DOWN: `${root}/down`,
    GEMINI_API_KEY: TOKENS.gemini, TYPESAFE_API_KEY: 'test-typesafe-5', META_API_KEY: 'test-own-meta-6', // 이 PC에만 있어야 하는 값
  };
  delete env.OPENCODE_API_KEY;
  // 앱이 하는 일: 토큰을 잠가 두고 설정 파일을 쓴다
  const saved = spawnSync(nativeExe, ['remote-token', `${root}/token.bin`], { input: TOKENS.claude, encoding: 'utf8' });
  assert.equal(saved.status, 0, saved.stderr);
  const turn = (on) => writeFileSync(`${root}/remote.json`, JSON.stringify({ on, computer: { name: '작업실', host: 'pc', user: 'dev', port: null }, tokenFile: `${root}/token.bin`, serverless }));
  turn(true);
  const call = (args, extra = {}) => spawnSync(nativeExe, args, { cwd: run, encoding: 'utf8', env: { ...env, ...extra } });
  // 겹쳐 부를 때. 다 끝나면 { status, stdout, stderr }
  const start = (args, extra = {}) => new Promise((ok) => {
    const p = spawn(nativeExe, args, { cwd: run, env: { ...env, ...extra } });
    const r = { stdout: '', stderr: '' };
    for (const k of ['stdout', 'stderr']) p[k].setEncoding('utf8').on('data', (d) => { r[k] += d; });
    p.on('close', (status) => ok({ ...r, status }));
  });
  // 앱의 확인(띄우지 않는다), 하달이 하는 것처럼 붙기(없으면 띄운다), 끄기
  const look = () => JSON.parse(call(['server-check', `${root}/remote.json`]).stdout);
  const on = (extra) => JSON.parse(call(['server-on', `${root}/remote.json`], extra).stdout);
  const off = () => JSON.parse(call(['server-off', `${root}/remote.json`]).stdout);
  return { root, run, home, memo, seen, env, git, turn, call, start, look, on, off, hold: `${root}/hold`, down: `${root}/down` };
}
export const waitToken = (r) => { const m = /대기 번호 ([0-9a-f]{12})/.exec(r.stdout); assert.ok(m, r.stdout + r.stderr); return m[1]; };
export const remoteRun = (s) => { const d = `${s.home}/.terrarium-remote/runs`; return `${d}/${readdirSync(d)[0]}`; };
