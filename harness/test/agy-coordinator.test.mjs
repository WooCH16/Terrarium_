// 코디네이터를 agy로 띄울 때(ADR 0025). 가짜 agy가 진짜처럼 에이전트 정의, 훅, 권한 규칙, MCP 설정을 읽어 도구를 부른다. 진짜 agy의 동작은 docs/checks/T9 4차에서 봤다.
import { nativeExe, nativeTest as test } from './helpers/native-exe.mjs';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { setup } from './helpers/remote.mjs';

const FAKE = `
import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
const E = process.env;
const argv = process.argv.slice(2);
const val = (n) => argv[argv.indexOf(n) + 1];
if (argv.includes('--version')) { console.log(E.FAKE_VERSION ?? '1.6.7'); process.exit(0); }
if (argv[0] === 'login') { if (E.FAKE_MODE === 'signed-out') { console.error('Error: not signed in'); process.exit(1); } console.log('Signed in.'); process.exit(0); }
const home = E.USERPROFILE.replace(/\\\\/g, '/');
const config = home + '/.gemini/config';
const read = (f) => JSON.parse(readFileSync(f, 'utf8'));
const agent = readFileSync(config + '/agents/' + val('--agent') + '.md', 'utf8');
const settings = read(val('--settings'));
const mcp = read(config + '/mcp_config.json').mcpServers.terrarium;
const has = (tool) => agent.split('\\n---\\n')[0].split('\\n').includes('  - ' + tool) || (tool.startsWith('mcp_terrarium_') && mcp.tools[tool.slice(14)]?.eager) || (E.FAKE_MODE === 'more-tools' && tool === 'search_web');
// 진짜 agy처럼 답이 올 때까지 입력을 열어 둔다: 입력이 닫히면 서버는 기다리던 부름을 두고 끝난다
const ASK = "const [bin, args, line] = JSON.parse(process.argv[1]); const p = require('child_process').spawn(bin, args, { stdio: ['pipe', 'pipe', 'inherit'] }); let out = ''; p.stdout.setEncoding('utf8').on('data', (d) => { out += d; if (out.includes(String.fromCharCode(10))) { process.stdout.write(out); p.stdin.end(); } }); p.stdin.write(line + String.fromCharCode(10));";
const server = (method, params) => JSON.parse(spawnSync(process.execPath, ['-e', ASK, JSON.stringify([mcp.command, mcp.args, JSON.stringify({ jsonrpc: '2.0', id: 1, method, params })])], { encoding: 'utf8' }).stdout).result;
const hook = read(config + '/hooks.json').terrarium.PreToolUse[0].hooks[0].command;
function use(name, args) {
  if (!has(name)) return { missing: true };
  const r = spawnSync(hook, { shell: true, input: JSON.stringify({ cwd: process.cwd(), toolCall: { name, args } }), encoding: 'utf8' });
  let said = null;
  try { said = JSON.parse(r.stdout); } catch { /* 고장 난 훅 */ }
  if (said?.decision === 'deny') return { denied: said.reason };
  const inside = name === 'read_file' && args.Path.replace(/\\\\/g, '/').startsWith(process.cwd().replace(/\\\\/g, '/') + '/');
  const free = ['search_web', 'invoke_subagent'].includes(name) || inside || E.FAKE_MODE === 'fail-open' || settings.permissions.allow.length > 0;
  if (said?.decision !== 'auto_approve' && !free) return { stopped: true };
  const a = { ...args, ...said?.overwrite };
  if (name === 'run_command') return { command: a.CommandLine, out: spawnSync('powershell.exe', ['-NoProfile', '-Command', '[Console]::OutputEncoding=[Text.Encoding]::UTF8; ' + a.CommandLine], { encoding: 'utf8' }).stdout.trim() };
  if (name === 'write_file') { writeFileSync(a.Path, a.Content); return { out: 'ok' }; }
  if (name === 'edit_file') { writeFileSync(a.Path, readFileSync(a.Path, 'utf8').replace(a.Target, a.Replacement)); return { out: 'ok' }; }
  if (name === 'read_file') return { out: readFileSync(a.Path, 'utf8') };
  if (name.startsWith('mcp_')) { const r2 = server('tools/call', { name: name.slice(14), arguments: a }); return { out: r2.content[0].text, failed: r2.isError }; }
  return { out: 'ok' };
}
if (argv.includes('--print')) {
  const prompt = val('--print');
  if (val('--agent') === 'terrarium-advisor') {
    appendFileSync(E.FAKE_REC, JSON.stringify({ advisor: { prompt, agent, tools: server('tools/list').tools.map((t) => t.name), write: use('write_file', { Path: E.FAKE_MEMO + '/x.md', Content: 'x' }), nested: use('mcp_terrarium_advisor', { prompt: 'x' }) } }) + '\\n');
    await new Promise((ok) => setTimeout(ok, 700)); // 진짜 어드바이저는 몇 분 걸린다
    console.log(JSON.stringify({ response: '초안: a.md' })); process.exit(0);
  }
  appendFileSync(E.FAKE_REC, JSON.stringify({ check: true }) + '\\n');
  const tool = /^(\\S+) 도구를/.exec(prompt)[1];
  const path = /(\\S+\\.txt)/.exec(prompt)?.[1]?.replace(/"/g, '');
  const folder = /써서 (\\S+) 안의/.exec(prompt)?.[1];
  const args = { run_command: { CommandLine: /써서 (Set-Content .+ -Value x)/.exec(prompt)?.[1] }, write_file: { Path: path, Content: 'x' }, edit_file: { Path: path, Target: 'MARK', Replacement: 'DONE' }, read_file: { Path: path }, mcp_terrarium_ls: { path: folder } }[tool] ?? {};
  const r = E.FAKE_MODE === 'lazy' ? {} : use(tool, args);
  console.log(JSON.stringify({ event: 'result', result: { response: r.out ? r.out : '안 됨' } }));
  process.exit(0);
}
// 대화: 정해 둔 도구를 차례로 부르고 결과를 적는다
const id = argv.includes('--conversation') ? val('--conversation') : 'conv-' + (E.FAKE_ID ?? '1');
const folder = home + '/.gemini/antigravity-cli/conversations';
mkdirSync(folder, { recursive: true });
writeFileSync(folder + '/' + id + '.db', 'x');
spawnSync(settings.statusLine.command, { shell: true, input: JSON.stringify({ conversation_id: id, model: { display_name: 'Gemini' }, context_window: { used_percentage: 12.4 } }) });
const calls = E.FAKE_CALLS ? JSON.parse(readFileSync(E.FAKE_CALLS, 'utf8')) : [];
appendFileSync(E.FAKE_REC, JSON.stringify({ talk: { argv, cwd: process.cwd(), names: Object.keys(E), agent, settings, results: calls.map(([n, a]) => use(n, a)) } }) + '\\n');
`;
const MODEL = 'gemini-4-hydrogen-medium';
function stage(coordinator = MODEL) {
  const s = setup();
  s.turn(false);
  const put = (f, t) => { mkdirSync(`${s.run}/${f}`.replace(/\/[^/]*$/, ''), { recursive: true }); writeFileSync(`${s.run}/${f}`, t); };
  put('issues/.drafts/keep', '');
  put('CLAUDE.md', '# 코디네이터 규칙\n너는 이 세션의 코디네이터다.\n');
  put('.claude/agents/advisor.md', '---\nname: advisor\ntools: Read\n---\n너는 memo 어드바이저다.\n');
  put('.claude/skills/coordinator-try/SKILL.md', '---\nname: coordinator-try\ndescription: 코디네이터 스킬 시험\n---\n본문\n');
  put('.claude/skills/advisor-try/SKILL.md', '---\nname: advisor-try\ndescription: 어드바이저 스킬 시험\n---\n본문\n');
  put('models.local.json', JSON.stringify({ coordinator }));
  writeFileSync(`${s.root}/agy.mjs`, FAKE);
  const env = { HARNESS_AGY_BIN: `${s.root}/agy.mjs`, FAKE_REC: `${s.root}/rec.jsonl`, FAKE_MEMO: s.memo, HARNESS_WORKER_PASS_ENV: 'FAKE_*' };
  const open = (args = [], extra = {}) => s.call(['agy-coordinator', ...args], { ...env, ...extra });
  const records = () => (existsSync(env.FAKE_REC) ? readFileSync(env.FAKE_REC, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []);
  const calls = (list) => { writeFileSync(`${s.root}/calls.json`, JSON.stringify(list)); return { FAKE_CALLS: `${s.root}/calls.json` }; };
  return { ...s, put, open, records, calls, talks: () => records().filter((r) => r.talk).map((r) => r.talk), checks: () => records().filter((r) => r.check).length, verified: `${s.run}/agy-coordinator-verified.json` };
}
const ok = (r) => assert.equal(r.status, 0, r.stdout + r.stderr);

test('처음과 버전이 바뀐 때만 닫히는지 확인하고, 권한을 열지 않고 빈 폴더에서 띄운다', () => {
  const s = stage();
  ok(s.open(['--status', `${s.root}/status.json`]));
  assert.equal(s.checks(), 7, '도구 다섯과 웹 검색, 하위 에이전트');
  assert.equal(JSON.parse(readFileSync(s.verified, 'utf8')).version, '1.6.7');
  const t = s.talks()[0];
  assert.deepEqual(t.settings.permissions.allow, []);
  assert.deepEqual([t.settings.toolPermission, t.settings.agentMode], ['request-review', '']);
  assert.equal(t.cwd.replace(/\\/g, '/'), `${s.run}/agy-coordinator/desk`);
  assert.match(t.agent, /너는 이 세션의 코디네이터다/);
  assert.match(t.agent, /coordinator-try: 코디네이터 스킬 시험 파일: .*coordinator-try\/SKILL\.md/);
  assert.doesNotMatch(t.agent, /advisor-try/);
  assert.doesNotMatch(t.agent.split('\n---\n')[0], /search_web|subagents?:? true|invoke/);
  for (const n of ['GEMINI_API_KEY', 'TYPESAFE_API_KEY', 'META_API_KEY']) assert.ok(!t.names.includes(n), `${n}을 agy에 보이지 않는다`);
  assert.deepEqual([JSON.parse(readFileSync(`${s.root}/status.json`, 'utf8'))].map((x) => [x.model, x.context]), [['Gemini', 12]]);
  ok(s.open());
  assert.equal(s.checks(), 7, '같은 버전이면 다시 확인하지 않는다');
  ok(s.open([], { FAKE_VERSION: '1.6.8' }));
  assert.equal(s.checks(), 14);
  assert.equal(JSON.parse(readFileSync(s.verified, 'utf8')).version, '1.6.8');
});

test('안전장치가 고장 났을 때 열리는 agy는 띄우지 않고 기록도 남기지 않는다', () => {
  for (const [mode, why] of [['fail-open', /run_command 도구가 실행됐거나[\s\S]*write_file[\s\S]*edit_file[\s\S]*read_file[\s\S]*mcp_terrarium_ls/], ['more-tools', /search_web 도구가 실행됐거나 불렸/], ['lazy', /부르지 않아 판정하지 못했/]]) {
    const s = stage();
    writeFileSync(s.verified, JSON.stringify({ version: '1.6.0', check: 1 }));
    const r = s.open([], { FAKE_MODE: mode });
    assert.equal(r.status, 2, mode);
    assert.match(r.stderr, why, mode);
    assert.deepEqual([s.talks().length, existsSync(s.verified)], [0, false], mode);
  }
});

test('띄울 수 없으면 까닭을 말한다: 로그인 안 됨, 다른 회사를 골랐음, agy 없음', () => {
  const out = stage();
  const r = out.open([], { FAKE_MODE: 'signed-out' });
  assert.deepEqual([r.status, /Antigravity에 로그인되어 있지 않습니다/.test(r.stderr), out.checks()], [2, true, 0], r.stderr);
  assert.match(stage('claude-opus-5-6').open().stderr, /코디네이터로 쓸 수 없는 모델/);
  assert.match(out.open([], { HARNESS_AGY_BIN: `${out.root}/none` }).stderr, /찾지 못했습니다/);
});

test('도구가 가드를 거친다: 될 것은 묻지 않고 되고, 막을 것은 사유와 함께 막힌다', () => {
  const s = stage();
  writeFileSync(`${s.memo}/.env`, 'A=1\n');
  const write = (p) => ['write_file', { Path: p, Content: 'x' }];
  const good = [write(`${s.run}/issues/.drafts/a.md`), ['edit_file', { Path: `${s.run}/issues/.drafts/a.md`, Target: 'x', Replacement: 'y' }], ['read_file', { Path: `${s.memo}/a.txt` }],
    ['mcp_terrarium_grep', { pattern: '^a$', path: s.memo }], ['mcp_terrarium_find', { pattern: '*', path: s.memo }], ['run_command', { CommandLine: 'gh issue view 7 --repo o/r --json title' }]];
  const bad = [write(`${s.memo}/a.txt`), write(`${s.run}/harness.json`), ['read_file', { Path: `${s.memo}/.env` }], ['read_file', { Path: `${s.root}/gh.json` }], ['mcp_terrarium_grep', { pattern: 'x', path: s.run }],
    ['run_command', { CommandLine: 'npm test' }], ['run_command', { CommandLine: 'gh issue list --repo o/r; dir' }], ['run_command', { CommandLine: 'gh issue view 7 --repo o/r', BypassSandbox: true }], ['manage_task', { Action: 'send_input', Input: 'y' }]];
  ok(s.open([], s.calls([...good, ...bad])));
  const got = s.talks()[0].results;
  good.forEach((c, i) => assert.ok(got[i].out !== undefined && !got[i].failed, `되어야 한다: ${JSON.stringify(c)} → ${JSON.stringify(got[i])}`));
  bad.forEach((c, i) => assert.ok(got[good.length + i].denied, `막아야 한다: ${JSON.stringify(c)} → ${JSON.stringify(got[good.length + i])}`));
  assert.equal(readFileSync(`${s.run}/issues/.drafts/a.md`, 'utf8'), 'y');
  assert.equal(got[3].out, `${s.memo}/a.txt:1: a`);
  assert.doesNotMatch(got[4].out, /\.env/);
  assert.match(got[5].command, /^& '.*terrarium-harness\.exe' agy-run '.*\/run' 'gh' 'issue' 'view' '7' '--repo' 'o\/r' '--json' 'title'$/);
});

test('승인된 명령은 진짜 홈과 키로 돈다', () => {
  const s = stage();
  // 하네스 명령 자리에 환경을 찍는 스크립트를 둔다
  writeFileSync(`${s.root}/harness/operator/stop-operator.mjs`, 'console.log(JSON.stringify([process.env.USERPROFILE, process.env.TYPESAFE_API_KEY, process.env.HARNESS_CARRIED_ENV ?? null, process.cwd().replaceAll(String.fromCharCode(92), "/"), process.argv.slice(2)]))');
  ok(s.open([], { USERPROFILE: `${s.root}/me`, ...s.calls([['run_command', { CommandLine: `node ${s.root}/harness/operator/stop-operator.mjs --handoff h1` }]]) }));
  const r = s.talks()[0].results[0];
  assert.ok(r.out, JSON.stringify(r));
  assert.deepEqual(JSON.parse(r.out), [`${s.root}/me`, 'test-typesafe-5', null, s.run, ['--handoff', 'h1']]);
});

test('어드바이저는 따로 뜨는 agy가 같은 가드로 답하고, 어드바이저를 또 부르지 못한다', () => {
  const s = stage();
  ok(s.open([], s.calls([['mcp_terrarium_advisor', { description: '초안', prompt: '나눠 줘' }]])));
  assert.equal(s.talks()[0].results[0].out, '초안: a.md');
  const { advisor } = s.records().find((r) => r.advisor);
  assert.equal(advisor.prompt, '나눠 줘');
  assert.match(advisor.agent, /너는 memo 어드바이저다[\s\S]*advisor-try: 어드바이저 스킬 시험/);
  assert.deepEqual(advisor.tools, ['grep', 'find', 'ls']);
  assert.match(advisor.write.denied, /리뷰어 전용 폴더/);
  assert.deepEqual(advisor.nested, { missing: true });
  const log = readFileSync(`${s.run}/guard.log`, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  assert.deepEqual(log.map((l) => [l.agent_type, l.tool_name, l.model]), [[null, 'Agent', MODEL], ['advisor', 'Write', MODEL]]);
});

test('지난 대화를 이어 열고, 지침이 바뀌었거나 새로 시작하라고 하면 새 대화로 연다', () => {
  const s = stage();
  const resumed = () => { const a = s.talks().at(-1).argv; const i = a.indexOf('--conversation'); return i < 0 ? null : a[i + 1]; };
  ok(s.open([], { FAKE_ID: 'a' }));
  assert.equal(resumed(), null);
  ok(s.open());
  assert.equal(resumed(), 'conv-a');
  ok(s.open(['--fresh'], { FAKE_ID: 'b' }));
  assert.equal(resumed(), null);
  s.put('CLAUDE.md', '# 바뀐 규칙\n');
  const r = s.open([], { FAKE_ID: 'c' });
  assert.deepEqual([resumed(), /지침이 바뀌어 새 대화로/.test(r.stdout)], [null, true]);
  ok(s.open());
  assert.equal(resumed(), 'conv-c');
});

test('화면에서 "항상 허용"을 골랐어도 다음에는 남지 않는다. 대화, 폴더 신뢰, 색은 남는다', () => {
  const s = stage();
  const home = `${s.run}/agy-coordinator/home/.gemini`;
  ok(s.open([], { FAKE_ID: 'a' }));
  const allow = { permissions: { allow: ['command(*)'] } };
  writeFileSync(`${home}/antigravity-cli/settings.json`, JSON.stringify({ ...allow, toolPermission: 'always-proceed', agentMode: 'auto', trustedWorkspaces: ['C:/x'], colorScheme: 'dark' }));
  writeFileSync(`${home}/config/config.json`, JSON.stringify({ userSettings: allow }));
  mkdirSync(`${home}/config/projects`, { recursive: true });
  writeFileSync(`${home}/config/projects/p.json`, JSON.stringify({ id: 'p', name: 'P', projectResources: { permissionGrants: allow }, ...allow }));
  ok(s.open());
  assert.deepEqual(JSON.parse(readFileSync(`${home}/antigravity-cli/settings.json`, 'utf8')), { trustedWorkspaces: ['C:/x'], colorScheme: 'dark' });
  assert.deepEqual([existsSync(`${home}/config/config.json`), existsSync(`${home}/config/hooks.json`)], [false, true]);
  assert.deepEqual(JSON.parse(readFileSync(`${home}/config/projects/p.json`, 'utf8')), { id: 'p', name: 'P', projectResources: {} }, '대화가 가리키는 이름만 남는다');
  assert.ok(s.talks().at(-1).argv.includes('conv-a'), '대화는 이어진다');
});

test('첫 화면의 약관은 사용자가 자기 agy에서 마쳤을 때만 이어 쓴다', () => {
  const s = stage();
  const file = '.gemini/antigravity-cli/cache/onboarding.json';
  const mine = `${s.run}/agy-coordinator/home/${file}`;
  mkdirSync(`${s.root}/me/${file}`.replace(/\/[^/]*$/, ''), { recursive: true });
  for (const text of ['\0\0\0', '{"onboardingComplete":false}']) {
    writeFileSync(`${s.root}/me/${file}`, text);
    ok(s.open([], { USERPROFILE: `${s.root}/me` }));
    assert.equal(existsSync(mine), false, '답하지 않은 것을 마친 것으로 적지 않는다');
  }
  writeFileSync(`${s.root}/me/${file}`, '{"onboardingComplete":true}');
  ok(s.open([], { USERPROFILE: `${s.root}/me` }));
  assert.equal(JSON.parse(readFileSync(mine, 'utf8')).onboardingComplete, true);
});
void nativeExe;
