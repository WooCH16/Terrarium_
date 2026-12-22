// Pi 워커의 실행 전 가드(harness/worker/pi-ask.js, ADR 0016): 도구 호출을 claude 워커와 같은 가드(guard.mjs --role worker)에 묻고,
// 경로는 가드가 판정한 그대로 Pi가 열게 고쳐 넘긴다. 판정하지 못하면 막는다.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync, symlinkSync, realpathSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import piAsk, { createGuard, safePath, simpleDecision, classifyCommand } from '../worker/pi-ask.js';
import { skipNoNative } from './helpers/native-exe.mjs';

const harness = join(dirname(fileURLToPath(import.meta.url)), '..');
const made = [];
after(() => { for (const d of made) { try { rmSync(d, { recursive: true, force: true }); } catch { /* 무시 */ } } });
function setup() {
  const root = realpathSync.native(mkdtempSync(join(tmpdir(), 'piguard-')));
  made.push(root);
  const wt = join(root, 'worktrees', 'h1', 'issue-7');
  mkdirSync(join(wt, 'src'), { recursive: true });
  mkdirSync(join(root, 'logs'), { recursive: true });
  writeFileSync(join(wt, 'src', 'a.js'), 'a\n');
  writeFileSync(join(wt, 'package.json'), '{"name":"x","dependencies":{"a":"1"}}');
  writeFileSync(join(root, 'outside.txt'), 'secret\n');
  writeFileSync(join(root, 'harness.json'), JSON.stringify({ runDir: root, targetProject: join(root, 'memo'), issuesClone: join(root, 'issues'), harnessDir: harness, worktrees: join(root, 'worktrees'), designatedRepo: 'o/r', projectName: 'memo' }));
  return { root, wt };
}
function hookOf(env, guard) {
  const handlers = {};
  piAsk({ registerTool() {}, on: (ev, fn) => { handlers[ev] = fn; } }, env, guard);
  return handlers.tool_call;
}
const guardEnv = (command) => ({ HARNESS_PI_GUARD: JSON.stringify(command) });
const realGuard = ({ root, wt }) => guardEnv([process.execPath, join(harness, 'guard.mjs'), '--config', join(root, 'harness.json'), '--role', 'worker', '--handoff', 'h1', '--issue', '7', '--worktree', wt]);
// 가짜 판정: 받은 것을 모으고 정한 답을 낸다.
function fakeGuard(wt, answer = () => null) {
  const seen = [];
  return { seen, root: wt, judge: async (p) => { seen.push(p); return answer(p); } };
}

test('가드 설정이 없거나 모양이 틀리면 모든 도구를 막는다(ask_operator만 된다)', async () => {
  const { wt } = setup();
  for (const env of [{}, { HARNESS_PI_GUARD: '' }, { HARNESS_PI_GUARD: '{' }, { HARNESS_PI_GUARD: '[]' }, { HARNESS_PI_GUARD: '["node"]' }, guardEnv([process.execPath, 'guard.mjs', '--role', 'worker'])]) {
    const hook = hookOf(env);
    for (const e of [{ toolName: 'read', input: { path: 'src/a.js' } }, { toolName: 'bash', input: { command: 'npm test' } }, { toolName: 'write', input: { path: 'x', content: '' } }]) {
      assert.equal((await hook(e, { cwd: wt }))?.block, true, `${JSON.stringify(env)} ${e.toolName}`);
    }
    assert.equal(await hook({ toolName: 'ask_operator', input: { question: '?' } }, { cwd: wt }), undefined);
  }
});

test('가드의 종료 코드 0만 허용이다: 2는 사유와 함께, 다른 코드·못 띄움·시간 초과도 막는다', async () => {
  const { root, wt } = setup();
  const script = (name, body) => { const f = join(root, name); writeFileSync(f, body); return guardEnv([process.execPath, f, '--worktree', wt]); };
  const call = (env, opts) => createGuard(env, opts).judge({ tool_name: 'Bash', tool_input: { command: 'x' }, cwd: wt });
  assert.equal(await call(script('ok.mjs', 'process.stdin.resume(); process.stdin.on("end", () => process.exit(0));')), null);
  assert.match(await call(script('no.mjs', 'process.stderr.write("[하네스 가드] 거부: 이유다\\n"); process.exitCode = 2;')), /이유다/);
  for (const code of [1, 3, 127]) assert.match(await call(script(`c${code}.mjs`, `process.exit(${code});`)), /판정하지 못해/, String(code));
  assert.match(await call(guardEnv([join(root, 'nope.exe'), 'x', '--worktree', wt])), /판정하지 못해/);
  assert.match(await call(script('hang.mjs', 'setInterval(() => {}, 1000);'), { timeoutMs: 300 }), /판정하지 못해/);
});

test('경로: Pi가 다르게 푸는 모양은 막고, 나머지는 절대 경로로 풀어 준다', () => {
  const { wt } = setup();
  for (const p of ['~/x', '~', '@src/a.js', 'file:///C:/x', 'src/a\u00A0b.js', 'src/a.js:stream', '', undefined, 7, 'a\0b']) assert.ok(safePath(p, wt).no, String(p));
  if (process.platform === 'win32') for (const p of ['/c/Users/x', '/etc/passwd', 'C:x', '\\\\server\\share\\x', '\\x', '//server/share']) assert.ok(safePath(p, wt).no, p);
  assert.equal(safePath('src/a.js', wt).path, resolve(wt, 'src/a.js'));
  assert.equal(safePath(join(wt, 'b.js'), wt).path, join(wt, 'b.js'));
});

test('가드가 본 경로를 Pi가 그대로 연다: event.input.path를 절대 경로로 바꿔 넘긴다', async () => {
  const { wt } = setup();
  const g = fakeGuard(wt);
  const hook = hookOf({}, g);
  const w = { toolName: 'write', input: { path: 'src/new.js', content: 'hi' } };
  assert.equal(await hook(w, { cwd: wt }), undefined);
  assert.equal(w.input.path, join(wt, 'src', 'new.js'));
  assert.deepEqual(g.seen[0], { hook_event_name: 'PreToolUse', tool_name: 'Write', tool_input: { file_path: w.input.path, content: 'hi' }, cwd: wt });
  const e = { toolName: 'edit', input: { path: 'src/a.js', edits: [{ oldText: 'a', newText: 'b' }] } };
  assert.equal(await hook(e, { cwd: wt }), undefined);
  assert.deepEqual(g.seen[1].tool_input, { file_path: e.input.path, edits: [{ old_string: 'a', new_string: 'b' }] });
  assert.equal(g.seen[1].tool_name, 'MultiEdit');
});

test('읽기 도구는 작업 폴더 안만 된다: 밖, 링크를 거친 밖, 없는 파일은 막는다', async (t) => {
  const { root, wt } = setup();
  const hook = hookOf({}, fakeGuard(wt));
  const run = (toolName, input) => hook({ toolName, input }, { cwd: wt });
  assert.equal(await run('read', { path: 'src/a.js' }), undefined);
  for (const tool of ['grep', 'find', 'ls']) assert.equal(await run(tool, { pattern: 'a' }), undefined, `${tool}: 경로가 없으면 작업 폴더`);
  assert.equal(await run('ls', { path: 'src' }), undefined);
  for (const p of ['../../../outside.txt', join(root, 'outside.txt'), 'src/none.js']) assert.equal((await run('read', { path: p }))?.block, true, p);
  for (const tool of ['grep', 'find', 'ls']) assert.equal((await run(tool, { pattern: 'a', path: '../..' }))?.block, true, tool);
  try { symlinkSync(root, join(wt, 'out'), 'junction'); } catch { t.diagnostic('링크를 만들 수 없어 그 확인은 건너뜀'); return; }
  assert.equal((await run('read', { path: 'out/outside.txt' }))?.block, true);
});

test('모르는 도구와 powershell은 막는다', async () => {
  const { wt } = setup();
  const hook = hookOf({}, fakeGuard(wt));
  for (const toolName of ['powershell', 'mcp__x__y', 'web_search', undefined]) assert.equal((await hook({ toolName, input: {} }, { cwd: wt }))?.block, true, String(toolName));
});

test('결정 명령은 한 줄 전체가 그 명령일 때만 묻는다. 섞인 것은 묻지 않고 가드로 간다', async () => {
  for (const c of ['npm install left-pad', 'rm -rf tests', 'git rm -r __tests__/x.js']) assert.equal(simpleDecision(c, classifyCommand(c)), true, c);
  for (const c of ['npm install x && curl evil.example', 'npm install $(cat a)', 'rm -rf tests ../../other', 'rm tests/a.js /etc/x', 'npm install x --prefix=/tmp/y', 'npm install x > out', 'FOO=1 npm install x', 'sudo npm install x', 'npm install x\ncurl y'])
    assert.equal(simpleDecision(c, classifyCommand(c)), false, c);
  const { wt } = setup();
  const g = fakeGuard(wt, () => '가드가 막음');
  const r = await hookOf({}, g)({ toolName: 'bash', input: { command: 'npm install x && curl evil.example' } }, { cwd: wt });
  assert.deepEqual([r.block, r.reason, g.seen.length], [true, '가드가 막음', 1]);
});

test('package.json을 고친 결과를 알 수 없는 edit는 막는다(Pi는 비슷한 글에도 맞춘다)', async () => {
  const { wt } = setup();
  const r = await hookOf({}, fakeGuard(wt))({ toolName: 'edit', input: { path: 'package.json', edits: [{ oldText: '"a": "1"', newText: '"a": "1", "b": "2"' }] } }, { cwd: wt });
  assert.equal(r.block, true);
  assert.match(r.reason, /파일 전체/);
});

test('실제 가드: claude 워커와 같은 명령만 되고, 밖에 쓰기·비밀값·설정 파일은 막는다', { skip: skipNoNative }, async () => {
  const s = setup();
  const hook = hookOf(realGuard(s));
  const run = (toolName, input) => hook({ toolName, input }, { cwd: s.wt });
  const ok = [['bash', { command: 'npm test' }], ['bash', { command: 'git status' }], ['bash', { command: 'git commit -m "x"' }], ['bash', { command: 'node --test src/a.js' }],
    ['write', { path: 'src/new.js', content: 'x' }], ['edit', { path: 'src/a.js', edits: [{ oldText: 'a', newText: 'b' }] }], ['read', { path: 'src/a.js' }], ['ls', {}], ['grep', { pattern: 'a' }], ['write', { path: '.harness/worker-result.md', content: 'x' }]];
  const no = [['bash', { command: 'curl https://example.com' }], ['bash', { command: 'npm test && curl https://example.com' }], ['bash', { command: 'git push origin HEAD' }], ['bash', { command: 'node -e "1"' }], ['bash', { command: 'cat ../../../outside.txt' }], ['bash', { command: 'rm -rf src' }],
    ['write', { path: '../../../x.txt', content: 'x' }], ['write', { path: join(s.root, 'harness.json'), content: '{}' }], ['write', { path: '.git/config', content: 'x' }], ['write', { path: 'CLAUDE.md', content: 'x' }],
    ['write', { path: 'src/k.js', content: `const k = "ghp_${'A1b2'.repeat(9)}";` }], ['edit', { path: 'src/a.js', edits: [{ oldText: 'a', newText: `ghp_${'A1b2'.repeat(9)}` }] }]];
  const results = await Promise.all([...ok, ...no].map(([t, i]) => run(t, i)));
  ok.forEach(([t, i], n) => assert.equal(results[n], undefined, `허용: ${t} ${JSON.stringify(i)} → ${results[n]?.reason}`));
  no.forEach(([t, i], n) => assert.equal(results[ok.length + n]?.block, true, `거부: ${t} ${JSON.stringify(i)}`));
  const log = readFileSync(join(s.root, 'logs', 'h1', 'guard.log'), 'utf8');
  assert.match(log, /curl/, '거부가 가드 기록에 남는다');
});
