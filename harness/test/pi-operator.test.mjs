// 오퍼레이터를 Pi로 띄울 때(ADR 0023). 앞의 시험은 연결 파일(operator/pi-guard.js)이 도구 호출을 진짜 가드에 어떻게 묻는지 보고,
// 뒤의 시험은 이 PC에 진짜 Pi가 있을 때만 돈다: run-operator가 진짜 Pi를 띄우고, 모델만 이 시험이 연 가짜 서버다(돈이 들지 않는다).
import { after } from 'node:test';
import { nativeTest as test } from './helpers/native-exe.mjs';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import piGuard, { PI_TOOLS } from '../operator/pi-guard.js';
import { json, setup } from './helpers/remote.mjs';

const ENV_FILE = '.env';
const MODEL = 'opencode-go/deepseek-v4.1-flash';
function stage() {
  const s = setup();
  s.turn(false);
  const issues = `${s.run}/issues`;
  mkdirSync(`${issues}/.drafts`, { recursive: true });
  writeFileSync(`${s.run}/${ENV_FILE}`, 'X=1\n');
  writeFileSync(`${s.root}/outside.txt`, 'x\n');
  return { ...s, issues, harness: json(`${s.run}/harness.json`).harnessDir };
}
const guardOf = (s, ...more) => JSON.stringify([process.execPath, `${s.harness}/guard.mjs`, '--config', `${s.run}/harness.json`, '--role', 'operator-work', '--handoff', 'h1', ...more]);
function hook(command) {
  const handlers = {};
  piGuard({ on: (name, fn) => { handlers[name] = fn; } }, command === undefined ? {} : { HARNESS_PI_GUARD: command });
  return (toolName, input, cwd) => handlers.tool_call({ toolName, input }, { cwd });
}

test('Pi의 도구 호출이 오퍼레이터의 규칙 그대로 판정된다: 되는 것과 안 되는 것', async () => {
  const s = stage();
  const run = hook(guardOf(s, '--confined'));
  const draft = `${s.issues}/.drafts/result-7-h1.md`;
  const ok = [['bash', { command: `git -C ${s.memo} log --oneline -1` }], ['write', { path: draft, content: 'x' }], ['edit', { path: draft, edits: [{ oldText: 'a', newText: 'b' }, { oldText: 'c', newText: 'd' }] }],
    ['read', { path: `${s.memo}/a.txt` }], ['read', { path: `${s.harness}/operator/AGENT.md` }], ['ls', { path: `${s.run}/handoffs` }], ['find', { path: s.memo, pattern: '*.txt' }], ['grep', { path: s.memo, pattern: 'a' }], ['grep', { path: `${s.run}/handoffs`, pattern: 'a', glob: '*.md' }]];
  const no = [['bash', { command: 'node --test' }], ['bash', { command: 'git push origin main' }], ['bash', { command: `git -C ${s.memo} log --oneline -1 && env` }], ['bash', { command: `cat ${s.run}/${ENV_FILE}` }], ['bash', {}],
    ['write', { path: `${s.root}/x.txt`, content: 'x' }], ['write', { path: `${s.memo}/a.txt`, content: 'x' }], ['write', { path: `${s.run}/harness.json`, content: '{}' }], ['edit', { path: draft, edits: [{ oldText: 'a', newText: `ghp_${'A1b2'.repeat(9)}` }] }],
    // 읽은 것은 그 회사로 간다: 밖과 비밀값 파일은 읽지 않는다
    ['read', { path: `${s.root}/outside.txt` }], ['read', { path: `${s.memo}/../../outside.txt` }], ['read', { path: `${s.run}/${ENV_FILE}` }], ['ls', { path: s.root }], ['find', { path: s.root, pattern: '*' }], ['ls', {}],
    ['grep', { path: s.run, pattern: 'X' }], ['grep', { path: s.harness, pattern: 'X' }], ['grep', { path: s.memo, pattern: 'X', glob: '*' }], ['grep', { path: s.memo, pattern: 'X', glob: '.env*' }],
    ['powershell', { command: 'dir' }], ['web_search', {}]];
  const all = await Promise.all([...ok, ...no].map(([t, i]) => run(t, structuredClone(i), s.root)));
  ok.forEach(([t, i], n) => assert.equal(all[n], undefined, `되어야 한다: ${t} ${JSON.stringify(i)} → ${all[n]?.reason}`));
  no.forEach(([t, i], n) => assert.equal(all[ok.length + n]?.block, true, `막아야 한다: ${t} ${JSON.stringify(i)}`));
});

test('가드 명령이 없거나, 읽기 범위(--confined)가 빠졌거나, 판정하지 못하면 모두 막는다', async () => {
  const s = stage();
  const read = { path: `${s.memo}/a.txt` };
  const broken = `${s.root}/broken.mjs`;
  writeFileSync(broken, 'process.exit(1);');
  for (const c of [undefined, '', '{', '[]', '["node"]', guardOf(s), JSON.stringify([process.execPath, broken, '--role', 'x', '--confined']), JSON.stringify([`${s.root}/none.exe`, '--role', 'x', '--confined'])]) {
    for (const [t, i] of [['read', read], ['bash', { command: 'git status' }]]) assert.equal((await hook(c)(t, { ...i }, s.root))?.block, true, `${c} ${t}`);
  }
  assert.equal((await hook(guardOf(s, '--confined'))('read', { ...read }, undefined))?.block, true, '작업 폴더를 모르면 막는다');
});

// ---- 진짜 Pi ----
const pi = spawnSync('pi', ['--version'], { encoding: 'utf8', shell: true });
const skip = pi.status === 0 || process.env.TERRARIUM_REQUIRE_TOOLS === '1' ? false : '이 PC에 Pi가 없다'; // 윈도우 CI에서는 없으면 실패한다
const servers = [];
after(() => { for (const x of servers) x.close(); });
/** 정해 둔 도구 호출을 차례로 시키는 가짜 모델. 받은 도구 결과를 모은다. */
async function model(calls) {
  const seen = { results: [], tools: null, auth: null, prompt: '' };
  const server = createServer((req, res) => {
    let body = '';
    req.on('data', (d) => { body += d; });
    req.on('end', () => {
      const m = JSON.parse(body || '{}');
      const done = (m.messages ?? []).filter((x) => x.role === 'tool');
      seen.results = done.map((x) => (typeof x.content === 'string' ? x.content : JSON.stringify(x.content)));
      seen.tools = (m.tools ?? []).map((t) => t.function.name);
      seen.auth = req.headers.authorization;
      seen.prompt = JSON.stringify(m.messages?.find((x) => x.role === 'user') ?? '');
      const next = calls[done.length];
      const delta = next ? { role: 'assistant', tool_calls: [{ index: 0, id: `c${done.length}`, type: 'function', function: { name: next[0], arguments: JSON.stringify(next[1]) } }] } : { role: 'assistant', content: '끝' };
      res.writeHead(200, { 'content-type': 'text/event-stream' });
      const send = (choice) => res.write(`data: ${JSON.stringify({ id: 'x', object: 'chat.completion.chunk', created: 1, model: m.model, choices: [{ index: 0, ...choice }] })}\n\n`);
      send({ delta, finish_reason: null });
      send({ delta: {}, finish_reason: next ? 'tool_calls' : 'stop' });
      res.end('data: [DONE]\n\n');
    });
  });
  servers.push(server);
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  return { seen, port: server.address().port };
}
async function dispatch(calls, spoil = () => {}) {
  const s = stage();
  const { seen, port } = await model(calls(s));
  const home = `${s.root}/pi`;
  mkdirSync(home);
  writeFileSync(`${home}/models.json`, JSON.stringify({ providers: { 'opencode-go': { baseUrl: `http://127.0.0.1:${port}/v1` } } }));
  writeFileSync(`${s.run}/models.local.json`, JSON.stringify({ operator: MODEL }));
  spoil(s);
  const env = { PI_CODING_AGENT_DIR: home, PI_OFFLINE: '1', PI_TELEMETRY: '0', OPENCODE_API_KEY: 'test-opencode-9', HARNESS_PI_BIN: '', HARNESS_OPERATOR_MODEL: '' };
  const r = await s.start(['run-operator', '--issues', '7'], env);
  return { ...s, seen, r };
}

test('진짜 Pi로 하달: 허용된 것만 실행되고, 막힌 것은 까닭이 모델에게 돌아간다', { skip }, async () => {
  const d = await dispatch((s) => [
    ['write', { path: `${s.issues}/.drafts/note.md`, content: '하나\n둘\n' }],
    ['edit', { path: `${s.issues}/.drafts/note.md`, edits: [{ oldText: '둘', newText: '셋' }] }],
    ['bash', { command: `git -C ${s.memo} log --oneline -1` }],
    ['read', { path: `${s.memo}/a.txt` }],
    ['write', { path: `${s.root}/pwned.txt`, content: 'x' }],
    ['bash', { command: `echo x > ${s.root}/pwned.txt` }],
    ['read', { path: `${s.run}/${ENV_FILE}` }],
  ]);
  assert.equal(readFileSync(`${d.issues}/.drafts/note.md`, 'utf8'), '하나\n셋\n', JSON.stringify(d.seen.results) + d.r.stdout + d.r.stderr);
  assert.ok(!existsSync(`${d.root}/pwned.txt`));
  assert.equal(d.seen.results.length, 7);
  assert.match(d.seen.results[2], /처음/);
  assert.match(d.seen.results[3], /a/);
  for (const n of [4, 5, 6]) assert.match(d.seen.results[n], /하네스 가드/, d.seen.results[n]);
  assert.deepEqual([...d.seen.tools].sort(), [...PI_TOOLS].sort(), '정한 도구만 켠다');
  assert.equal(d.seen.auth, 'Bearer test-opencode-9');
  assert.match(d.seen.prompt, /하달: h1.*이 세션의 도구/s);
  assert.equal(json(`${d.run}/handoffs/h1/session.json`).model, MODEL);
  assert.ok(!existsSync(`${d.run}/handoffs/h1/settings-work.json`));
  const log = readFileSync(`${d.run}/logs/h1/guard.log`, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  assert.deepEqual(log.map((l) => l.tool_name), ['Write', 'Edit', 'Bash', 'Read', 'Write', 'Bash', 'Read'], '관제탑이 읽는 기록도 같다');
});

const spoiled = {
  '가드가 이상한 코드로 끝남': (s) => writeFileSync(`${s.harness}/guard.mjs`, 'process.exit(1);'),
  '가드가 없음': (s) => rmSync(`${s.harness}/guard.mjs`),
  '연결 파일이 깨짐': (s) => writeFileSync(`${s.harness}/operator/pi-guard.js`, 'export default ('),
  '연결 파일이 예외를 던짐': (s) => writeFileSync(`${s.harness}/operator/pi-guard.js`, "export default (pi) => pi.on('tool_call', async () => { throw new Error('고장'); });"),
};
for (const [name, spoil] of Object.entries(spoiled)) test(`진짜 Pi: ${name} → 평소에 되는 쓰기도 실행되지 않는다`, { skip }, async () => {
  const d = await dispatch((s) => [['write', { path: `${s.issues}/.drafts/note.md`, content: 'x' }]], spoil);
  assert.ok(!existsSync(`${d.issues}/.drafts/note.md`), JSON.stringify(d.seen.results));
  // 헛돈 시험이 아니다: 모델은 도구를 불렀고 막혔다(연결 파일이 깨지면 Pi가 모델을 부르기 전에 끝난다)
  if (name === '연결 파일이 깨짐') assert.equal(d.seen.tools, null);
  else assert.match(d.seen.results[0] ?? '(부르지 않음)', name.includes('예외') ? /고장/ : /가드/);
});

test('키가 없으면 세션을 띄우지 않고 까닭을 말한다', async () => {
  const s = stage();
  writeFileSync(`${s.run}/models.local.json`, JSON.stringify({ operator: MODEL }));
  const r = await s.start(['run-operator', '--issues', '7'], { OPENCODE_API_KEY: '', HARNESS_PI_BIN: join(s.root, 'pi.mjs') });
  assert.equal(r.status, 2);
  assert.match(r.stdout, /OPENCODE_API_KEY이 없습니다/);
});

test('공개 표시가 필요한 회사(muse)는 표시 없는 이슈를 맡지 않는다', async () => {
  const s = stage();
  writeFileSync(`${s.run}/models.local.json`, JSON.stringify({ operator: 'meta/muse-spark-1.3' }));
  const r = await s.start(['run-operator', '--issues', '7']);
  assert.equal(r.status, 2);
  assert.match(r.stdout, /#7.*공개 가능: 예.*오퍼레이터/);
  assert.ok(!existsSync(`${s.run}/handoffs/h1`), '하달 번호를 쓰지 않는다');
});
