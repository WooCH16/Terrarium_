// agy 워커의 안전장치(docs/plan-agy-worker.md 2단계): PreToolUse 훅 판정, ask_operator MCP 서버, 워커마다 만드는 가짜 홈.
// 훅 입력의 모양(toolCall.name·args)은 agy 1.5.24에서 받은 그대로다(docs/checks/T8-agy-worker-guard.md).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { judge } from '../../scripts/parity/oracle/worker/agy-guard.mjs';
import { handle } from '../../scripts/parity/oracle/worker/agy-mcp.mjs';
import { createAsker } from '../worker/pi-ask.js';
import { buildAgyHome } from '../../scripts/parity/oracle/operator/agy-home.mjs';
import { skipNoNative } from './helpers/native-exe.mjs';

function box(t) {
  const dir = mkdtempSync(join(tmpdir(), 'agy-guard-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const worktree = join(dir, 'wt');
  mkdirSync(join(worktree, 'src'), { recursive: true });
  writeFileSync(join(worktree, 'package.json'), '{\n  "name": "x"\n}\n');
  return { dir, worktree };
}
const call = (name, args = {}) => ({ toolCall: { name, args } });
const never = async () => assert.fail('묻지 않아야 한다');
const reply = (answer, seen = []) => async (kind, text) => { seen.push({ kind, text }); return answer === null ? { none: true } : { answer }; };

test('허용 목록 밖의 도구는 모두 막는다', async (t) => {
  const { worktree } = box(t);
  const names = ['invoke_subagent', 'define_subagent', 'browser_subagent', 'browser_click_element', 'multi_replace_file_content', 'sed_file', 'notebook_edit', 'schedule', 'run_workflow', 'send_command_input', 'search_marketplace', 'ask_permission', 'ask_custom_permission', 'ask_question', 'send_message', 'something_new', undefined];
  for (const name of names) assert.ok(await judge(call(name, { Path: join(worktree, 'a') }), { worktree, ask: never }), String(name));
});

// 실제 agy 1.5.24의 init 줄에 있던 도구 이름 전부(T8 4차). 새 이름을 지어내지 않고 있는 것을 모두 훑는다.
const AGY_TOOLS = 'ask_custom_permission ask_permission ask_question browser_click_element browser_drag_pixel_to_pixel browser_get_dom browser_get_network_request browser_input browser_list_network_requests browser_mouse_down browser_mouse_up browser_move_mouse browser_press_key browser_refresh_page browser_resize_window browser_scroll browser_scroll_dom browser_select_option browser_subagent call_mcp_tool capture_browser_console_logs capture_browser_screenshot click_browser_pixel command_status define_subagent delete_knowledge execute_browser_javascript find_by_name finish generate_image grep_search invoke_subagent list_browser_pages list_dir list_permissions list_plugin_accounts list_resources manage_inbox manage_subagents manage_task multi_replace_file_content notebook_edit notebook_execution open_browser_url read_browser_page read_resource read_url_content replace_file_content run_command run_workflow schedule search_marketplace search_web sed_file send_command_input send_message view_file wait wait_5_seconds write_to_file'.split(' ');
test('agy가 알려 주는 도구는 명령 실행 말고는 인자 없이 통과하지 못한다', async (t) => {
  const { worktree } = box(t);
  for (const name of AGY_TOOLS.filter((n) => n !== 'run_command')) assert.ok(await judge(call(name, {}), { worktree, ask: never }), name);
});

test('MCP는 terrarium의 ask_operator 하나만', async (t) => {
  const { worktree } = box(t);
  assert.equal(await judge(call('call_mcp_tool', { ServerName: 'terrarium', ToolName: 'ask_operator' }), { worktree, ask: never }), null);
  assert.ok(await judge(call('call_mcp_tool', { ServerName: 'terrarium', ToolName: 'other' }), { worktree, ask: never }));
  assert.ok(await judge(call('call_mcp_tool', { ServerName: 'repo', ToolName: 'ask_operator' }), { worktree, ask: never }));
});

test('읽기는 작업 폴더와 정해 준 곳만(권한 자동 거부는 실행을 끝내므로 훅이 이유를 주고 막는다)', async (t) => {
  const { dir, worktree } = box(t);
  const readRoots = [join(dir, 'memo', '.git')];
  const read = (Path) => judge(call('read_file', { Path }), { worktree, readRoots, ask: never });
  for (const p of [worktree, join(worktree, 'src', 'a.js'), join(dir, 'memo', '.git', 'HEAD')]) assert.equal(await read(p), null, p);
  for (const p of [join(dir, 'elsewhere'), join(dir, 'memo', 'secret.env'), `${worktree}-sibling/a`, undefined]) assert.ok(await read(p), String(p));
});

test('쓰기는 작업 폴더 안만(.git·.agents·.claude 제외, .harness는 허용)', async (t) => {
  const { dir, worktree } = box(t);
  const write = (Path) => judge(call('write_file', { Path, Content: 'x', Overwrite: true }), { worktree, ask: never });
  assert.equal(await write(join(worktree, 'src', 'a.js')), null);
  assert.equal(await write(join(worktree, '.harness', 'worker-result.md')), null);
  for (const p of [join(dir, 'outside.txt'), join(worktree, '..', 'outside.txt'), `${worktree}-sibling/a`, join(worktree, '.git'), join(worktree, '.agents', 'hooks.json'), join(worktree, 'src', '.Agents', 'hooks.json'), join(worktree, '.agent', 'hooks.json'), join(worktree, '_agents', 'hooks.json'), join(worktree, 'src', '_Agent', 'mcp_config.json'), join(worktree, '.claude', 'settings.json'), worktree, undefined]) {
    assert.ok(await write(p), String(p));
  }
  assert.ok(await judge(call('edit_file', { Path: join(dir, 'outside.txt'), Target: 'a', Replacement: 'b' }), { worktree, ask: never }));
});

test('결정으로 보이는 명령은 묻고, 첫 줄이 허용일 때만 실행한다', async (t) => {
  const { worktree } = box(t);
  const cmd = (CommandLine, extra) => call('run_command', { CommandLine, WaitMsBeforeAsync: 1000, ...extra });
  assert.equal(await judge(cmd('node --test'), { worktree, ask: never }), null);
  for (const c of ['npm install left-pad', 'Remove-Item tests/a.test.js', '& npm install left-pad', '& "C:/tools/npm.cmd" install left-pad']) {
    const seen = [];
    assert.equal(await judge(cmd(c), { worktree, ask: reply('허용\n필요하다', seen) }), null, c);
    assert.equal(seen[0].kind, '허용 여부');
    assert.ok(seen[0].text.includes(c));
    assert.match(await judge(cmd(c), { worktree, ask: reply('거부: 쓰지 않는다') }), /거부: 쓰지 않는다/);
    assert.match(await judge(cmd(c), { worktree, ask: reply(null) }), /허용 없이는/);
  }
  assert.ok(await judge(cmd('node --test', { BypassSandbox: true }), { worktree, ask: never }));
  assert.ok(await judge(cmd('node --test', { BypassSandbox: 'true' }), { worktree, ask: never }));
});

test('package.json에 의존성을 더하는 쓰기·고치기는 묻고, 결과를 알 수 없는 고치기는 막는다', async (t) => {
  const { worktree } = box(t);
  const Path = join(worktree, 'package.json');
  const added = call('write_file', { Path, Content: '{"name":"x","dependencies":{"left-pad":"1"}}' });
  const seen = [];
  assert.equal(await judge(added, { worktree, ask: reply('허용', seen) }), null);
  assert.ok(seen[0].text.includes('left-pad'));
  assert.ok(await judge(call('edit_file', { Path, Target: '"name": "x"', Replacement: '"name": "x",\n  "dependencies": { "left-pad": "1" }' }), { worktree, ask: reply(null) }));
  assert.equal(await judge(call('edit_file', { Path, Target: '"x"', Replacement: '"y"' }), { worktree, ask: never }), null);
  assert.ok(await judge(call('edit_file', { Path, Target: '없는 글', Replacement: 'z' }), { worktree, ask: never }));
});

test('훅을 프로세스로 부르면 결정 한 줄을 내고, 입력이 깨졌으면 막는다', { skip: skipNoNative }, (t) => {
  const { worktree } = box(t);
  const guard = fileURLToPath(new URL('../worker/agy-guard.mjs', import.meta.url));
  const run = (input) => JSON.parse(spawnSync(process.execPath, [guard, worktree], { input, encoding: 'utf8', env: { ...process.env, HARNESS_ASK_FILE: '' } }).stdout);
  assert.deepEqual(run(JSON.stringify(call('run_command', { CommandLine: 'node --test' }))), { decision: 'auto_approve' }, '명령은 권한 규칙에 없으므로 훅의 승인이 있어야 실행된다');
  assert.equal(run(JSON.stringify(call('run_command', { CommandLine: 'npm install left-pad' }))).decision, 'deny');
  assert.equal(run('{').decision, 'deny');
});

// ---- 훅과 MCP 서버는 다른 프로세스다: 질문 횟수와 순서를 파일로 나눈다 ----
const askEnv = (dir) => ({ HARNESS_ASK_FILE: join(dir, 'asking.md'), HARNESS_ANSWER_PREFIX: join(dir, 'a-'), HARNESS_WORKER_ISSUE: '7', HARNESS_ASK_STATE: join(dir, 'state'), HARNESS_ASK_LIMIT: '2', HARNESS_ASK_WAIT_MS: '5000', HARNESS_ASK_POLL_MS: '5' });
const answerNext = (dir, seen) => setInterval(() => {
  let text;
  try { text = readFileSync(join(dir, 'asking.md'), 'utf8'); } catch { return; }
  const id = text.split('\n')[1];
  if (seen.includes(id)) return;
  seen.push(id);
  writeFileSync(join(dir, `a-${id}.md`), '허용');
}, 10);

test('상태 폴더를 같이 쓰는 두 asker는 한도를 나눠 갖고 한 번에 하나씩 묻는다', async (t) => {
  const { dir } = box(t);
  const [a, b, c] = [1, 2, 3].map(() => createAsker(askEnv(dir)));
  const seen = [];
  const timer = answerNext(dir, seen);
  t.after(() => clearInterval(timer));
  const [r1, r2] = await Promise.all([a.ask('질문', '하나'), b.ask('질문', '둘')]);
  assert.deepEqual([r1.answer, r2.answer], ['허용', '허용']);
  assert.equal(seen.length, 2);
  assert.deepEqual(await c.ask('질문', '셋'), { limit: true });
});

test('죽은 프로세스가 남긴 잠금은 빼앗고, 산 프로세스의 잠금은 시간까지 기다리다 포기한다', async (t) => {
  const { dir } = box(t);
  const lock = join(dir, 'state', 'lock');
  const dead = spawnSync(process.execPath, ['-e', '']).pid;
  mkdirSync(lock, { recursive: true });
  writeFileSync(join(lock, 'pid'), String(dead));
  const seen = [];
  const timer = answerNext(dir, seen);
  t.after(() => clearInterval(timer));
  assert.equal((await createAsker(askEnv(dir)).ask('질문', 'q')).answer, '허용');
  assert.equal(existsSync(lock), false);
  mkdirSync(lock, { recursive: true });
  writeFileSync(join(lock, 'pid'), String(process.pid));
  assert.deepEqual(await createAsker({ ...askEnv(dir), HARNESS_ASK_WAIT_MS: '100' }).ask('질문', 'q'), { none: true });
});

test('MCP 서버: 초기화, 도구 목록, ask_operator 호출', async () => {
  const asker = { limit: 3, ask: async (kind, text) => ({ answer: `${kind}:${text} → 가` }) };
  const init = await handle({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18' } }, asker);
  assert.equal(init.result.protocolVersion, '2025-06-18');
  const list = await handle({ id: 2, method: 'tools/list' }, asker);
  assert.deepEqual(list.result.tools.map((x) => x.name), ['ask_operator']);
  const r = await handle({ id: 3, method: 'tools/call', params: { name: 'ask_operator', arguments: { question: '무엇?' } } }, asker);
  assert.match(r.result.content[0].text, /질문:무엇\? → 가/);
  assert.equal((await handle({ id: 4, method: 'tools/call', params: { name: 'other' } }, asker)).error.code, -32602);
  assert.equal((await handle({ id: 5, method: 'server/discover' }, asker)).error.code, -32601);
  assert.equal(await handle({ method: 'notifications/initialized' }, asker), null);
});

test('가짜 홈: 훅·MCP·권한을 쓰고, 안전장치와 답 폴더는 쓰기 금지, .git은 커밋에 필요한 곳만', (t) => {
  const { dir, worktree } = box(t);
  const gitCommonDir = join(dir, 'memo', '.git');
  const made = buildAgyHome({ home: join(dir, 'home'), worktree, gitCommonDir, gitDir: join(gitCommonDir, 'worktrees', 'issue-7'), branch: 'h1/issue-7', harnessDir: join(dir, 'harness'), answersDir: join(dir, 'answers'), excludeFile: join(dir, 'worker-7.exclude'), askEnv: { HARNESS_ASK_FILE: join(worktree, '.harness', 'asking.md'), HARNESS_ANSWER_PREFIX: join(dir, 'answers', 'a-'), HARNESS_WORKER_ISSUE: '7' } });
  const read = (p) => JSON.parse(readFileSync(p, 'utf8'));
  const fwd = (p) => p.replaceAll('\\', '/');
  const settings = read(made.settingsFile);
  const git = fwd(gitCommonDir);
  // 훅이 고장 나면 agy는 도구를 통과시킨다(1.5.25). 명령을 권한에 열지 않고 auto 모드를 꺼야 그때 막힌다(T9).
  assert.equal(settings.agentMode, '');
  assert.equal(settings.toolPermission, 'request-review');
  assert.deepEqual(settings.permissions.allow, [`write_file(${fwd(worktree)})`, `read_file(${fwd(worktree)})`, `read_file(${git})`, `read_file(${fwd(join(dir, 'home'))}/.gemini/antigravity-cli)`, `read_file(${fwd(join(dir, 'worker-7.exclude'))})`,
    `write_file(${git}/objects)`, `write_file(${git}/refs/heads/h1)`, `write_file(${git}/logs/refs/heads/h1)`, `write_file(${git}/worktrees/issue-7)`,
    'mcp(terrarium/*)', 'read_url(registry.npmjs.org)']);
  assert.deepEqual(settings.permissions.deny, [...['home', 'harness', 'answers'].map((d) => fwd(join(dir, d))), ...['.agents', '.agent', '_agents', '_agent'].map((d) => `${fwd(worktree)}/${d}`)].map((p) => `write_file(${p})`));
  assert.equal(settings.enableTerminalSandbox, true);
  const hook = read(join(dir, 'home', '.gemini', 'config', 'hooks.json')).terrarium.PreToolUse[0];
  assert.equal(hook.matcher, '*');
  assert.ok(hook.hooks[0].command.includes(`"${git}"`) && hook.hooks[0].command.includes('/.gemini/antigravity-cli"'),'읽기를 허용할 곳을 훅에 알린다');
  assert.match(hook.hooks[0].command, /^node "[^"]*agy-guard\.mjs" "/, 'agy에서 확인한 모양(node "스크립트" "워크트리")');
  assert.ok(hook.hooks[0].command.includes(fwd(worktree)));
  assert.ok(hook.hooks[0].timeout > 30 * 60, '훅 제한 시간은 질문 대기(30분)보다 길다');
  const server = read(join(dir, 'home', '.gemini', 'config', 'mcp_config.json')).mcpServers.terrarium;
  assert.equal(server.timeoutSeconds, -1);
  assert.equal(server.env.HARNESS_WORKER_ISSUE, '7');
  assert.ok(server.env.HARNESS_ASK_STATE.startsWith(fwd(join(dir, 'home'))));
  assert.equal(made.env.USERPROFILE, join(dir, 'home'));
  assert.equal(made.env.HOME, join(dir, 'home'));
  assert.equal(made.env.HARNESS_ASK_STATE, server.env.HARNESS_ASK_STATE);
  assert.equal(made.env.NODE_USE_ENV_PROXY, '1');
  assert.equal(made.env.PSExecutionPolicyPreference, 'Bypass');
  assert.ok(made.env.npm_config_cache.startsWith(fwd(join(worktree, '.harness'))));
  assert.ok(made.env.PSModuleAnalysisCachePath.startsWith(fwd(join(worktree, '.harness'))), '오래 도는 PowerShell이 작업 폴더에 Microsoft/를 만들지 않게(T8 6차)');
  assert.ok(made.guardFiles.every((p) => existsSync(p)) && made.guardFiles.length === 3);
  // 같은 워크트리의 다음 시도: 앞 시도의 질문 횟수와 남은 잠금을 지운다(Pi는 프로세스마다 새로 센다)
  mkdirSync(join(made.env.HARNESS_ASK_STATE, 'lock'), { recursive: true });
  writeFileSync(join(made.env.HARNESS_ASK_STATE, 'count'), '3');
  const input = { home: join(dir, 'home'), worktree, gitCommonDir, gitDir: join(gitCommonDir, 'worktrees', 'issue-7'), branch: 'h1/issue-7', harnessDir: join(dir, 'harness'), answersDir: join(dir, 'answers'), askEnv: {} };
  buildAgyHome(input);
  assert.equal(existsSync(made.env.HARNESS_ASK_STATE), false);
  // 폴더 없는 브랜치면 refs/heads 전체(main 포함)가 열리므로 만들지 않는다
  assert.throws(() => buildAgyHome({ ...input, branch: 'issue' }), /브랜치/);
});
