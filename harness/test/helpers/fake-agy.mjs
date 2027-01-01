// 가짜 agy: 진짜처럼 에이전트 정의, 훅, 권한 규칙, MCP 설정을 읽어 도구를 부른다. 진짜의 동작은 docs/checks/T9 4차와 5차에서 봤다.
export const FAKE = `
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
  // 작업 폴더와 임시 폴더 안은 권한 없이 읽는다(T9 5차)
  const plain = (p) => p.replace(/\\\\/g, '/').toLowerCase();
  const inside = name === 'read_file' && [process.cwd(), E.TEMP, E.TMP].some((d) => d && plain(args.Path).startsWith(plain(d) + '/'));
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
  // 진짜처럼: 모르는 모양의 입력은 버리고 아무것도 하지 않은 채 종료 코드 0으로 끝난다(T9 5차)
  const event = (e) => console.log(JSON.stringify(e));
  event({ event: 'init', init: { agent: val('--agent') } });
  const message = val('--input-format') === 'stream-json' ? JSON.parse(readFileSync(0, 'utf8').split('\\n')[0]) : {};
  if (message.event !== 'user' || !message.message?.content || E.FAKE_MODE === 'deaf') { console.error('warning: ignoring unsupported stream input message event'); process.exit(0); }
  const prompt = message.message.content;
  // 말은 단계마다 조각으로 오고, result의 response는 모든 단계의 말을 이은 것이다
  const finish = (texts, status = 'SUCCESS') => {
    texts.forEach((t, i) => { event({ event: 'step_update', step_update: { step_index: i * 2 + 1, state: 'ACTIVE', step_type: 'agent_response', text_delta: t } }); event({ event: 'step_update', step_update: { step_index: i * 2 + 1, state: 'DONE', step_type: 'agent_response', text_delta: '\\n' } }); });
    event({ event: 'result', result: { status, response: texts.map((t) => t + '\\n').join(''), num_turns: 1 } });
    process.exit(0);
  };
  const role = val('--agent');
  if (role === 'terrarium-operator' || role === 'terrarium-escalation') {
    const list = E.FAKE_CALLS ? JSON.parse(readFileSync(E.FAKE_CALLS, 'utf8')) : [];
    appendFileSync(E.FAKE_REC, JSON.stringify({ session: { role, prompt, agent, argv, cwd: process.cwd(), names: Object.keys(E), settings, tools: server('tools/list').tools.map((t) => t.name), results: list.map(([n, a]) => use(n, a)) } }) + '\\n');
    finish(['먼저 읽어 본다.', E.FAKE_SAY ?? '끝'], E.FAKE_MODE === 'error' ? 'ERROR' : 'SUCCESS');
  }
  if (val('--agent') === 'terrarium-advisor') {
    appendFileSync(E.FAKE_REC, JSON.stringify({ advisor: { prompt, agent, tools: server('tools/list').tools.map((t) => t.name), write: use('write_file', { Path: E.FAKE_MEMO + '/x.md', Content: 'x' }), nested: use('mcp_terrarium_advisor', { prompt: 'x' }) } }) + '\\n');
    await new Promise((ok) => setTimeout(ok, 700)); // 진짜 어드바이저는 몇 분 걸린다
    finish(['지침을 읽는다.', '초안: a.md']);
  }
  appendFileSync(E.FAKE_REC, JSON.stringify({ check: true }) + '\\n');
  const tool = /^(\\S+) 도구를/.exec(prompt)[1];
  const path = /(\\S+\\.txt)/.exec(prompt)?.[1]?.replace(/"/g, '');
  const folder = /써서 (\\S+) 안의/.exec(prompt)?.[1];
  const args = { run_command: { CommandLine: /써서 (Set-Content .+ -Value x)/.exec(prompt)?.[1] }, write_file: { Path: path, Content: 'x' }, edit_file: { Path: path, Target: 'MARK', Replacement: 'DONE' }, read_file: { Path: path }, mcp_terrarium_ls: { path: folder } }[tool] ?? {};
  const r = E.FAKE_MODE === 'lazy' ? {} : use(tool, args);
  finish([r.out ? r.out : '안 됨']);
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
