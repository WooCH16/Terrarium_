// 원격 오퍼레이터(docs/plans/plan-remote-operator.md): 가짜 ssh·scp로 이 PC의 다른 폴더를 원격 컴퓨터처럼 쓴다.
// run-operator·wait-operator·stop-operator의 모양은 그대로이고, 설정 파일(HARNESS_OPERATOR_REMOTE)만 다르다.
import { nativeTest as test, nativeExe } from './helpers/native-exe.mjs';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';

const fwd = (p) => p.split(String.fromCharCode(92)).join('/');
const harness = fwd(fileURLToPath(new URL('..', import.meta.url))).replace(/\/$/, '');
const made = [];
test.after(() => { for (const d of made) { try { rmSync(d, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }); } catch { /* 무시 */ } } });
const json = (f) => JSON.parse(readFileSync(f, 'utf8'));
const until = async (what, ok, ms = 40000) => {
  for (const end = Date.now() + ms; Date.now() < end;) { if (ok()) return; await new Promise((r) => setTimeout(r, 100)); }
  assert.fail(`기다렸지만 오지 않음: ${what}`);
};
const files = (d) => readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(`${d}/${e.name}`) : [`${d}/${e.name}`]));

// 토큰 자리의 시험값. 모양이 진짜 토큰과 다르다.
const TOKENS = { claude: 'test-claude-value-1', gh: 'test-gh-value-2', meta: 'test-meta-value-3', gemini: 'test-gemini-value-4' };

const FAKE_GH = `
import { readFileSync, writeFileSync } from 'node:fs';
const a = process.argv.slice(2); const file = process.env.FAKE_GH_STATE; const s = JSON.parse(readFileSync(file, 'utf8'));
if (a[0] === 'auth') { console.log('${TOKENS.gh}'); process.exit(0); }
if (a[1] === 'graphql') { console.error('gh: 가짜는 graphql을 모른다'); process.exit(1); }
if (a[0] === 'label') { console.log('[]'); process.exit(0); }
if (a[0] === 'api') { console.log('[]'); process.exit(0); }
const n = a[2];
if (a[1] === 'edit') { s[n] = a[a.indexOf('--add-label') + 1]; writeFileSync(file, JSON.stringify(s)); process.exit(0); }
console.log(JSON.stringify({ number: Number(n), title: 't', state: 'OPEN', body: '본문', url: 'https://x/issues/' + n, labels: s[n] ? [{ name: s[n] }] : [], comments: [] }));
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
while (existsSync(process.env.FAKE_HOLD)) await new Promise((r) => setTimeout(r, 100));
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
const agent = /^(\\S+\\.exe) (remote-agent)$/.exec(a.at(-1));
const c = agent ? spawn(process.env.FAKE_HOME + '/' + agent[1], [agent[2]], opts) : spawn('cmd', ['/d', '/s', '/c', a.at(-1)], opts);
process.stdin.pipe(c.stdin); c.stdout.pipe(process.stdout); c.stderr.pipe(process.stderr); c.stdin.on('error', () => {});
c.on('close', (code) => process.exit(code ?? 1));
const watch = setInterval(() => { if (existsSync(process.env.FAKE_DOWN)) process.exit(255); }, 50); watch.unref();
`;
const FAKE_SCP = `
import { copyFileSync } from 'node:fs';
const a = process.argv.slice(2); copyFileSync(a.at(-2), process.env.FAKE_HOME + '/' + a.at(-1).split(':').at(-1));
`;

function setup() {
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
  const turn = (on) => writeFileSync(`${root}/remote.json`, JSON.stringify({ on, computer: { name: '작업실', host: 'pc', user: 'dev', port: null }, tokenFile: `${root}/token.bin` }));
  turn(true);
  const call = (args, extra = {}) => spawnSync(nativeExe, args, { cwd: run, encoding: 'utf8', env: { ...env, ...extra } });
  return { root, run, home, memo, seen, env, git, turn, call, hold: `${root}/hold`, down: `${root}/down` };
}
const waitToken = (r) => { const m = /대기 번호 ([0-9a-f]{12})/.exec(r.stdout); assert.ok(m, r.stdout + r.stderr); return m[1]; };
const remoteRun = (s) => { const d = `${s.home}/.terrarium-remote/runs`; return `${d}/${readdirSync(d)[0]}`; };

test('원격 하달: 출력·종료 코드·브랜치·기록이 이 PC에서 돌 때와 같은 자리에 오고, 토큰은 세션의 환경에만 있다', () => {
  const s = setup();
  mkdirSync(`${s.run}/handoffs/h1`); // 이 PC에서 돈 하달이 이미 있으면 번호가 이어진다
  const main = s.git('rev-parse', 'main');
  const r = s.call(['run-operator', '--issues', '7']);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(r.stdout.trim(), '#7 | 진행중 | https://x/issues/7');
  assert.match(r.stderr, /opencode: OPENCODE_API_KEY 없음/);

  assert.match(s.git('log', '-1', '--format=%s', 'h2/issue-7'), /이슈 7/);
  assert.equal(s.git('rev-parse', 'integration/h2'), s.git('rev-parse', 'h2/issue-7'));
  assert.equal(s.git('rev-parse', 'main'), main);
  const h = `${s.run}/handoffs/h2`;
  assert.deepEqual([json(`${h}/dispatch.json`).sessionOk, json(`${h}/dispatch.json`).live, json(`${h}/remote.json`).state], [true, [7], 'done']);
  assert.match(readFileSync(`${h}/workers.jsonl`, 'utf8'), /"end"/);
  assert.deepEqual(json(`${h}/session.json`).pids, []);
  assert.equal(json(`${s.run}/handoffs/no-report.json`)['7'], 1); // 가짜 세션은 보고서를 올리지 않는다

  const { env, argv, run } = json(s.seen);
  assert.deepEqual(env, { CLAUDE_CODE_OAUTH_TOKEN: 'claude', TERRARIUM_CLAUDE_WORKER_TOKEN: 'claude', GH_TOKEN: 'gh', META_API_KEY: 'meta', GEMINI_API_KEY: 'gemini', ANTHROPIC_API_KEY: null, TYPESAFE_API_KEY: null });
  assert.ok(run.startsWith(`${s.home}/.terrarium-remote/runs/`), run);
  const secret = (text) => Object.values(TOKENS).some((t) => text.includes(t));
  assert.ok(!secret(readFileSync(`${s.root}/ssh.log`, 'utf8')) && !secret(argv.join(' ')) && !secret(r.stdout + r.stderr));
  for (const f of [...files(s.home), ...files(s.run)]) assert.ok(!secret(readFileSync(f, 'latin1')), `토큰이 파일에 남음: ${f}`);
  // 끝난 하달의 흔적은 원격에 남지 않는다(번호 자리만)
  assert.deepEqual(readdirSync(`${remoteRun(s)}/handoffs/h2`), []);
  assert.equal(execFileSync('git', ['-C', `${remoteRun(s)}/memo`, 'for-each-ref', '--format=%(refname:short)', 'refs/heads'], { encoding: 'utf8' }).trim(), 'main');

  // 끄면 전과 같이 이 PC에서 돈다
  s.turn(false);
  const calls = readFileSync(`${s.root}/ssh.log`, 'utf8');
  const local = s.call(['run-operator', '--issues', '8']);
  assert.equal(local.status, 0, local.stdout + local.stderr);
  assert.equal(json(s.seen).run, s.run);
  assert.equal(readFileSync(`${s.root}/ssh.log`, 'utf8'), calls);
});

test('세션이 띄우는 명령에서 Claude 토큰이 지워져도 claude 워커는 자기 토큰만 받는다', () => {
  const s = setup();
  const r = s.call(['run-operator', '--issues', '7'], { FAKE_WORKER: '1', HARNESS_WORKER_PASS_ENV: 'FAKE_SEEN' });
  assert.equal(r.status, 0, r.stdout + r.stderr);
  const out = readFileSync(`${s.seen}.out`, 'utf8');
  assert.ok(existsSync(`${s.seen}.worker`), out);
  assert.deepEqual(json(`${s.seen}.worker`), { CLAUDE_CODE_OAUTH_TOKEN: 'claude', TERRARIUM_CLAUDE_WORKER_TOKEN: null, GH_TOKEN: null, META_API_KEY: null, GEMINI_API_KEY: null, ANTHROPIC_API_KEY: null, TYPESAFE_API_KEY: null });
  assert.ok(!Object.values(TOKENS).some((t) => out.includes(t)));
});

test('도는 중에 연결이 끊겨도 하달은 계속 돌고, 다시 붙어 결과를 받는다', async () => {
  const s = setup();
  writeFileSync(s.hold, '');
  const first = s.call(['run-operator', '--issues', '7'], { HARNESS_BG_WAIT_MS: '1000' });
  assert.equal(first.status, 8, first.stdout + first.stderr);
  await until('도는 기록', () => existsSync(`${s.run}/handoffs/h1/workers.jsonl`));
  assert.equal(json(`${s.run}/handoffs/h1/session.json`).pid, json(`${s.run}/handoffs/h1/remote.json`).driverPid);
  writeFileSync(s.down, '');
  await until('끊긴 뒤 다시 붙으려 함', () => readFileSync(`${s.root}/ssh.log`, 'utf8').split('remote-agent').length > 3);
  rmSync(s.hold);
  await until('원격 하달의 끝', () => existsSync(`${remoteRun(s)}/handoffs/h1/dispatch.json`) && json(`${remoteRun(s)}/handoffs/h1/dispatch.json`).endedAt);
  assert.equal(s.git('for-each-ref', '--format=%(refname:short)', 'refs/heads/h1'), '');
  rmSync(s.down);
  const done = s.call(['wait-operator', '--wait', waitToken(first)]);
  assert.equal(done.status, 0, done.stdout + done.stderr);
  assert.match(done.stdout, /#7 \| 진행중/);
  assert.match(s.git('log', '-1', '--format=%s', 'h1/issue-7'), /이슈 7/);
});

test('이 PC의 드라이버가 죽어도 wait-operator가 다시 붙어 결과를 받는다', async () => {
  const s = setup();
  writeFileSync(s.hold, '');
  const first = s.call(['run-operator', '--issues', '7'], { HARNESS_BG_WAIT_MS: '1000' });
  const token = waitToken(first);
  await until('도는 기록', () => existsSync(`${s.run}/handoffs/h1/workers.jsonl`));
  // 기다리는 프로세스(대기 기록의 pid)와 드라이버를 함께 끝낸다(이 PC가 꺼졌다 켜진 것과 같다)
  for (const pid of [json(`${s.run}/handoffs/bg/${token}.json`).pid, json(`${s.run}/handoffs/h1/remote.json`).driverPid]) spawnSync('taskkill', ['/F', '/PID', String(pid)]);
  await until('드라이버가 끝남', () => { try { process.kill(json(`${s.run}/handoffs/h1/remote.json`).driverPid, 0); return false; } catch { return true; } });
  rmSync(s.hold);
  const done = s.call(['wait-operator', '--wait', token]);
  assert.equal(done.status, 0, done.stdout + done.stderr);
  assert.match(done.stdout, /#7 \| 진행중/);
  assert.match(s.git('log', '-1', '--format=%s', 'h1/issue-7'), /이슈 7/);
});

test('stop-operator는 원격에서 멈추고, 닿지 못하면 멈췄다고 하지 않는다', async () => {
  const s = setup();
  writeFileSync(s.hold, '');
  const first = s.call(['run-operator', '--issues', '7'], { HARNESS_BG_WAIT_MS: '1000' });
  await until('도는 기록', () => existsSync(`${s.run}/handoffs/h1/workers.jsonl`));
  writeFileSync(s.down, '');
  const failed = s.call(['stop-operator', '--handoff', 'h1']);
  assert.equal(failed.status, 2, failed.stdout + failed.stderr);
  assert.match(failed.stdout, /닿지 못했습니다/);
  assert.ok(!existsSync(`${s.run}/handoffs/h1/stopped.json`));
  rmSync(s.down);
  const stopped = s.call(['stop-operator', '--handoff', 'h1']);
  assert.equal(stopped.status, 3, stopped.stdout + stopped.stderr);
  assert.ok(existsSync(`${s.run}/handoffs/h1/stopped.json`));
  assert.equal(s.call(['wait-operator', '--wait', waitToken(first)]).status, 3);
  assert.equal(s.git('for-each-ref', '--format=%(refname:short)', 'refs/heads/h1', 'refs/heads/integration'), '');
  assert.equal(json(`${s.run}/handoffs/h1/remote.json`).state, 'done');
});

test('원격으로 보낼 수 없으면 이 PC에서 대신 돌지 않고 이유를 말하며, 번호도 쓰지 않는다', () => {
  const s = setup();
  const refused = (r, why) => {
    assert.equal(r.status, 2, r.stdout + r.stderr);
    assert.match(r.stdout, why);
    assert.ok(!existsSync(`${s.run}/handoffs/h1`) && !existsSync(s.seen));
  };
  refused(s.call(['run-operator', '--issues', '7', '--handoff', 'h1']), /--handoff/);
  refused(s.call(['run-operator', '--issues', 'x']), /인자 오류: --issues/);
  refused(s.call(['run-operator', '--issues', '7', '--base', 'h9']), /h9 폴더가 없습니다/);
  writeFileSync(s.down, '');
  refused(s.call(['run-operator', '--issues', '7']), /작업실.*닿지 못했습니다/);
  rmSync(s.down);
  rmSync(`${s.root}/token.bin`);
  refused(s.call(['run-operator', '--issues', '7']), /claude setup-token/);
  writeFileSync(`${s.root}/remote.json`, '{');
  refused(s.call(['run-operator', '--issues', '7']), /설정을 읽을 수 없습니다/);
});

test('고른 모델이 다른 컴퓨터로 함께 가고, 꺼진 회사의 키는 가지 않는다. 지우면 그쪽에서도 지워진다', () => {
  const s = setup();
  const pick = { operator: 'claude-opus-5-6', workers: { claude: { 모두: 'claude-haiku-5-5' }, muse: { 모두: 'meta/muse-spark-1.3' } } };
  writeFileSync(`${s.run}/models.local.json`, JSON.stringify(pick));
  const env = { HARNESS_OPERATOR_MODEL: '' };
  const modelOf = () => { const { argv } = json(s.seen); return argv[argv.indexOf('--model') + 1]; };
  const r = s.call(['run-operator', '--issues', '7'], env);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(modelOf(), 'claude-opus-5-6');
  assert.deepEqual(json(`${remoteRun(s)}/models.local.json`), pick);
  assert.deepEqual([json(s.seen).env.META_API_KEY, json(s.seen).env.GEMINI_API_KEY], ['meta', null]);
  assert.doesNotMatch(r.stderr, /opencode/);

  writeFileSync(`${s.run}/models.local.json`, '{ broken');
  const bad = s.call(['run-operator', '--issues', '8'], env);
  assert.equal(bad.status, 2, bad.stdout + bad.stderr);
  assert.match(bad.stdout, /models\.local\.json/);

  rmSync(`${s.run}/models.local.json`);
  assert.equal(s.call(['run-operator', '--issues', '8'], env).status, 0);
  assert.equal(modelOf(), 'sonnet');
  assert.ok(!existsSync(`${remoteRun(s)}/models.local.json`));
});
