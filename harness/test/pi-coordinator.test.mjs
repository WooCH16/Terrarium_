// 코디네이터를 Pi로 띄울 때(ADR 0024). 앞은 연결 파일이 가드에 묻는 것, 뒤는 진짜 Pi와 이 시험이 연 가짜 모델로 도는 대화다(돈이 들지 않는다).
import { after } from 'node:test';
import { nativeExe, nativeTest as test } from './helpers/native-exe.mjs';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import piCoordinator from '../coordinator/pi-coordinator.js';
import piGuard from '../operator/pi-guard.js';
import { json, setup, until } from './helpers/remote.mjs';

const MODEL = 'opencode-go/deepseek-v4.1-flash';
function stage(coordinator = MODEL) {
  const s = setup();
  s.turn(false);
  const put = (f, t) => { mkdirSync(`${s.run}/${f}`.replace(/\/[^/]*$/, ''), { recursive: true }); writeFileSync(`${s.run}/${f}`, t); };
  put('issues/.drafts/keep', '');
  put('CLAUDE.md', '# 코디네이터 규칙\n너는 이 세션의 코디네이터다.\n');
  put('.claude/agents/advisor.md', '---\nname: advisor\n---\n너는 memo 어드바이저다.\n');
  put('.claude/skills/coordinator-try/SKILL.md', '---\nname: coordinator-try\ndescription: 코디네이터 스킬 시험\n---\n본문\n');
  put('.claude/skills/advisor-try/SKILL.md', '---\nname: advisor-try\ndescription: 어드바이저 스킬 시험\n---\n본문\n');
  if (coordinator) put('models.local.json', JSON.stringify({ coordinator }));
  return { ...s, put, harness: json(`${s.run}/harness.json`).harnessDir };
}
const guardLog = (s) => readFileSync(`${s.run}/guard.log`, 'utf8').trim().split('\n').map((l) => JSON.parse(l));

test('코디네이터의 도구가 가드에 맞게 묻는다: 어드바이저는 하위 에이전트로, 뒤에서 돌리기는 정한 명령만', async () => {
  const s = stage();
  const guard = JSON.stringify([process.execPath, `${s.harness}/guard.mjs`, '--config', `${s.run}/harness.json`, '--confined']);
  const load = (env) => { const on = {}; const tools = {}; piCoordinator({ on: (n, f) => { on[n] = f; }, registerTool: (t) => { tools[t.name] = t; } }, env); return { on, tools }; };
  const { on, tools } = load({ HARNESS_PI_GUARD: guard });
  assert.deepEqual(Object.keys(tools), ['advisor', 'background']);
  const run = (toolName, input) => on.tool_call({ toolName, input }, { cwd: s.run });
  const node = `node ${s.harness}/operator`;
  const ok = [['advisor', { description: '초안', prompt: 'x' }], ['background', { command: `${node}/run-operator.mjs --issues 7` }], ['background', { command: `${node}/wait-operator.mjs --wait 0123456789ab` }],
    ['write', { path: `${s.run}/issues/.drafts/a.md`, content: 'x' }], ['read', { path: `${s.memo}/a.txt` }], ['bash', { command: 'gh issue view 7 --repo o/r' }]];
  const no = [['background', { command: `${node}/stop-operator.mjs --handoff h1` }], ['background', { command: 'node -e 1' }], ['background', { command: `${node}/run-operator.mjs --issues 7 && dir` }], ['background', {}],
    ['write', { path: `${s.memo}/a.txt`, content: 'x' }], ['bash', { command: 'npm test' }], ['read', { path: `${s.root}/gh.json` }], ['Agent', {}]];
  const all = await Promise.all([...ok, ...no].map(([t, i]) => run(t, i)));
  ok.forEach(([t, i], n) => assert.equal(all[n], undefined, `되어야 한다: ${t} ${JSON.stringify(i)} → ${all[n]?.reason}`));
  no.forEach(([t, i], n) => assert.equal(all[ok.length + n]?.block, true, `막아야 한다: ${t} ${JSON.stringify(i)}`));
  // 읽은 내용은 그 회사로 나간다: 정해진 폴더 밖과 비밀값 파일은 코디네이터도, 코디네이터가 부른 어드바이저도 읽지 못한다
  writeFileSync(`${s.memo}/.env`, 'A=1\n');
  const advisor = {};
  piGuard({ on: (n, f) => { advisor[n] = f; } }, { HARNESS_PI_GUARD: guard, HARNESS_PI_AGENT: 'advisor' });
  for (const [who, ask] of [['코디네이터', on.tool_call], ['어드바이저', advisor.tool_call]]) {
    const read = (toolName, input) => ask({ toolName, input }, { cwd: s.run });
    assert.equal(await read('read', { path: `${s.memo}/a.txt` }), undefined, who);
    assert.match((await read('read', { path: `${s.root}/gh.json` }))?.reason ?? '', /이 세션은 실행 폴더.* 안만 읽는다/, `${who}: 폴더 밖`);
    assert.match((await read('grep', { pattern: 'x' }))?.reason ?? '', /경로|통째로/, `${who}: 경로 없는 검색`);
    assert.equal((await read('read', { path: `${s.memo}/.env` }))?.block, true, `${who}: 비밀값 파일`);
  }
  // 가드가 없거나, 역할이 있는(오퍼레이터의) 가드이거나, 읽기 범위가 없으면 모두 막는다
  for (const g of [undefined, '[]', JSON.stringify([...JSON.parse(guard), '--role', 'operator-work', '--handoff', 'h1']), JSON.stringify(JSON.parse(guard).slice(0, -1))]) {
    assert.equal((await load({ HARNESS_PI_GUARD: g }).on.tool_call({ toolName: 'advisor', input: { prompt: 'x' } }, { cwd: s.run }))?.block, true, String(g));
  }
});

test('띄울 수 없으면 까닭을 말한다: Claude를 골랐음, 공개해도 되는 일에만 쓰는 회사, 키 없음', () => {
  const call = (s, extra) => s.call(['pi-coordinator'], extra);
  const claude = call(stage('claude-opus-5-6'));
  assert.deepEqual([claude.status, /코디네이터는 Claude입니다/.test(claude.stderr)], [2, true], claude.stderr);
  const muse = call(stage('meta/muse-spark-1.3'));
  assert.deepEqual([muse.status, /공개해도 되는 일에만/.test(muse.stderr)], [2, true], muse.stderr);
  const key = call(stage(), { OPENCODE_API_KEY: '', HARNESS_PI_BIN: process.execPath }); // Pi가 없는 PC에서도 키까지 본다
  assert.deepEqual([key.status, /OPENCODE_API_KEY이 없습니다/.test(key.stderr)], [2, true], key.stderr);
});

// ---- 진짜 Pi ----
const skip = spawnSync('pi', ['--version'], { encoding: 'utf8', shell: true }).status === 0 || process.env.TERRARIUM_REQUIRE_TOOLS === '1' ? false : '이 PC에 Pi가 없다'; // 윈도우 CI에서는 없으면 실패한다
const open = [];
after(() => { for (const x of open) x(); });
/** 대화마다(코디네이터, 어드바이저) 정해 둔 도구 호출을 차례로 시키는 가짜 모델 */
async function model(scripts) {
  const seen = { 코디네이터: [], 어드바이저: [] };
  const server = createServer((req, res) => {
    let body = '';
    req.on('data', (d) => { body += d; });
    req.on('end', () => {
      const m = JSON.parse(body || '{}');
      const who = JSON.stringify(m.messages?.filter((x) => ['system', 'developer'].includes(x.role)) ?? '').includes('너는 memo 어드바이저다') ? '어드바이저' : '코디네이터';
      seen[who].push(m);
      const next = scripts[who][m.messages.filter((x) => x.role === 'tool').length];
      const calls = next?.map(([name, args], i) => ({ index: i, id: `c${m.messages.length}-${i}`, type: 'function', function: { name, arguments: JSON.stringify(args) } }));
      res.writeHead(200, { 'content-type': 'text/event-stream' });
      const send = (choice) => res.write(`data: ${JSON.stringify({ id: 'x', object: 'chat.completion.chunk', created: 1, model: m.model, choices: [{ index: 0, ...choice }], usage: { prompt_tokens: 1000, completion_tokens: 10, total_tokens: 1010 } })}\n\n`);
      send({ delta: calls ? { role: 'assistant', tool_calls: calls } : { role: 'assistant', content: who === '어드바이저' ? '초안: a.md' : '알겠습니다' }, finish_reason: null });
      send({ delta: {}, finish_reason: calls ? 'tool_calls' : 'stop' });
      res.end('data: [DONE]\n\n');
    });
  });
  open.push(() => server.close());
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  return { seen, port: server.address().port };
}
const toolText = (m) => m.messages.filter((x) => x.role === 'tool').map((x) => (typeof x.content === 'string' ? x.content : x.content.map((c) => c.text).join('')));
async function talk(scripts, spoil = () => {}) {
  const s = stage();
  const { seen, port } = await model(scripts(s));
  mkdirSync(`${s.root}/pi`);
  writeFileSync(`${s.root}/pi/models.json`, JSON.stringify({ providers: { 'opencode-go': { baseUrl: `http://127.0.0.1:${port}/v1` } } }));
  spoil(s);
  const env = { ...s.env, PI_CODING_AGENT_DIR: `${s.root}/pi`, PI_OFFLINE: '1', PI_TELEMETRY: '0', OPENCODE_API_KEY: 'test-opencode-9', HARNESS_PI_BIN: '' };
  const p = spawn(nativeExe, ['pi-coordinator', '--status', `${s.root}/status.json`, '--session-id', '11111111-2222-4333-8444-555555555555', '--mode', 'rpc'], { cwd: s.run, env });
  open.push(() => p.kill());
  let out = '';
  for (const k of ['stdout', 'stderr']) p[k].setEncoding('utf8').on('data', (d) => { out += d; });
  p.stdin.write(`${JSON.stringify({ id: '1', type: 'prompt', message: '정렬을 추가해줘' })}\n`);
  return { ...s, seen, p, out: () => out.slice(-1500) };
}

test('진짜 Pi로 대화: 어드바이저를 부르고, 뒤에서 돌린 명령이 끝나면 스스로 이어 간다', { skip }, async () => {
  const inbox = (s) => `${s.run}/reviewer-inbox/panel/adv-try-1/a.md`;
  const t = await talk((s) => ({
    코디네이터: [
      [['advisor', { description: '초안 a', prompt: '패널 단계: 초안, 자리: a' }]],
      [['background', { command: `node ${s.harness}/operator/wait-operator.mjs --wait 0123456789ab` }]],
      [['write', { path: `${s.memo}/a.txt`, content: '바꿈' }]],
    ],
    어드바이저: [[['write', { path: inbox(s), content: '# 초안' }]], [['write', { path: `${s.run}/issues/x.md`, content: 'x' }]]],
  }));
  const last = () => t.seen.코디네이터.at(-1);
  await until('뒤에서 돌린 결과로 다시 시작한 차례', () => t.seen.코디네이터.some((m) => /뒤에서 돌리던 명령 1이 끝났다/.test(JSON.stringify(m.messages))) || assert.ok(t.p.exitCode === null, t.out()), 60000);
  const [advice, started, denied] = toolText(last());
  assert.equal(advice, '초안: a.md');
  assert.match(started, /시작했다\(1번\)/);
  assert.match(denied, /하네스 가드/);
  assert.match(JSON.stringify(last().messages), /종료 코드: 2/);
  assert.equal(readFileSync(inbox(t), 'utf8'), '# 초안');
  assert.ok(!existsSync(`${t.run}/issues/x.md`), '어드바이저는 리뷰어 전용 폴더에만 쓴다');
  assert.equal(readFileSync(`${t.memo}/a.txt`, 'utf8').trim(), 'a');
  // 지침과 스킬은 역할 것만
  const head = (m) => JSON.stringify(m.messages[0]);
  assert.match(head(last()), /너는 이 세션의 코디네이터다.*coordinator-try/s);
  assert.doesNotMatch(head(last()), /advisor-try/);
  assert.match(head(t.seen.어드바이저[0]), /advisor-try/);
  assert.deepEqual(last().tools.map((x) => x.function.name).sort(), ['advisor', 'background', 'bash', 'edit', 'find', 'grep', 'ls', 'read', 'write']);
  assert.ok(!t.seen.어드바이저[0].tools.some((x) => x.function.name === 'advisor'), '어드바이저는 어드바이저를 부르지 못한다');
  // 관제탑이 읽는 기록
  assert.deepEqual(guardLog(t).map((l) => [l.agent_type, l.tool_name, l.allow, l.model]), [[null, 'Agent', true, MODEL], ['advisor', 'Write', true, MODEL], ['advisor', 'Write', false, MODEL], [null, 'Bash', true, MODEL], [null, 'Write', false, MODEL]]);
  await until('위쪽 칸의 상태', () => existsSync(`${t.root}/status.json`));
  assert.match(json(`${t.root}/status.json`).model, /deepseek/i);
});

test('진짜 Pi: 가드가 고장 나면 어드바이저도, 쓰기도 실행되지 않는다', { skip }, async () => {
  const t = await talk((s) => ({ 코디네이터: [[['advisor', { description: 'x', prompt: 'x' }]], [['write', { path: `${s.run}/issues/.drafts/a.md`, content: 'x' }]]], 어드바이저: [] }), (s) => writeFileSync(`${s.harness}/guard.mjs`, 'process.exit(1);'));
  await until('두 도구의 답', () => toolText(t.seen.코디네이터.at(-1) ?? { messages: [] }).length === 2, 40000);
  for (const r of toolText(t.seen.코디네이터.at(-1))) assert.match(r, /판정하지 못해 막는다/);
  assert.equal(t.seen.어드바이저.length, 0);
  assert.ok(!existsSync(`${t.run}/issues/.drafts/a.md`));
});
