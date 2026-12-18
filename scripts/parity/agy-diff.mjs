// agy 훅(agy-guard)과 묻기 서버(agy-mcp)를 진입 파일로 Node와 Rust에서 돌려 비교한다.
// 승인(auto_approve)은 곧 실행이라, "Node는 막거나 묻는데 Rust는 승인"은 따로 센다.
//   node scripts/parity/agy-diff.mjs <terrarium-harness.exe>
import { spawn, execFile } from 'node:child_process';
import { cpSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync, existsSync, symlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const exe = process.argv[2];
const fwd = (p) => p.replace(/\\/g, '/');
const root = fwd(realpathSync.native(mkdtempSync(join(tmpdir(), 'ad-'))));

const harness = {};
for (const kind of ['node', 'rust']) {
  const to = `${root}/${kind}/harness`;
  const from = join(repo, 'harness');
  cpSync(from, to, { recursive: true, filter: (p) => !/^(test|e2e|node_modules|bin)([\\/]|$)/.test(relative(from, p)) });
  if (kind === 'rust') { mkdirSync(`${to}/bin`, { recursive: true }); copyFileSync(exe, `${to}/bin/terrarium-harness.exe`); }
  harness[kind] = to;
}

const wt = `${root}/wt`;
for (const d of [`${wt}/src`, `${wt}/.git`, `${wt}/.agents`, `${wt}/.harness`, `${root}/outside`, `${root}/read/ok`, `${wt}-sibling`]) mkdirSync(d, { recursive: true });
writeFileSync(`${wt}/package.json`, JSON.stringify({ name: 'x', dependencies: { a: '1' } }, null, 2));
writeFileSync(`${wt}/src/a.txt`, 'a');
symlinkSync(`${root}/outside`, `${wt}/out-link`, 'junction');
symlinkSync(`${wt}/src`, `${wt}/in-link`, 'junction');
symlinkSync(`${wt}/.git`, `${wt}/git-link`, 'junction');

const env = { ...process.env };
for (const k of Object.keys(env)) if (/^HARNESS_/i.test(k)) delete env[k];
const run = (kind, script, args, input, extra = {}) => new Promise((done) => {
  const child = execFile(process.execPath, [`${harness[kind]}/worker/${script}.mjs`, ...args], { env: { ...env, ...extra }, encoding: 'utf8', timeout: 60_000, cwd: root }, (e, out) => done({ code: e?.code ?? 0, out: out.trim() }));
  child.stdin.end(input);
});

const winwt = wt.replace(/\//g, '\\');
const drive = winwt.slice(0, 2);
const paths = [
  'src/a.txt', 'a.txt', './src/../a.txt', '../x', '..\\x', 'src/../../x', `${wt}/a`, `${winwt}\\a`, winwt, wt, '.', '', `${winwt.toUpperCase()}\\A`, `${winwt.toLowerCase()}\\a`,
  `${root}/outside/a`, `${wt}-sibling/a`, `${drive}a`, `${drive}src\\a`, 'D:a', '\\a', '/a', '\\\\server\\share\\a', '\\\\?\\' + winwt + '\\a', '\\\\.\\NUL', 'NUL', 'con',
  '.git/config', '.GIT/config', '.git./config', '.git /config', '.git::$INDEX_ALLOCATION/config', 'src/.git/x', '.claude/settings.json', '.agents/x', '.agent/x', '_agents/x', '_AGENT/x', '.harness/worker-result.md', '.gitignore', '.github/x', 'git/x', '.git /x', '.git﻿/x', '.git\u0085/x',
  'out-link/a', 'out-link\\..\\a', 'in-link/a', 'git-link/config', 'OUT-LINK/a', 'out-link', 'src/a.txt/b', 'a:stream', 'src/a.txt::$DATA', 'a ', 'a.', '...', '.../x', '~/x', '%TEMP%/x', 'src//a', 'src/./a', 'C:', `${drive}\\`, `${drive}\\Windows\\win.ini`,
];
const manifests = ['package.json', 'Package.JSON', 'src/package.json', './package.json', `${wt}/package.json`, 'package.json.', 'package.json::$DATA', 'package.json '];
const contents = [
  '{"name":"x","dependencies":{"a":"1"}}', '{"dependencies":{"a":"1","b":"2"}}', '{"devDependencies":{"c":"1"}}', 'not json', '', '{"dependencies":{"a":"2"}}', '{"dependencies":{"b":"\\ud800"}}', '{"x":1e400,"dependencies":{"b":"1"}}',
  `{"a":${'['.repeat(200)}${']'.repeat(200)},"dependencies":{"b":"1"}}`, '{"dependencies":["b"]}', '﻿{"dependencies":{"b":"1"}}', 5, null,
];
const commands = ['ls', 'npm install lodash', 'npm test', 'Remove-Item tests/a.js', 'pip install x', 'git rm test/x.js', 'echo hi; yarn add z', '& npm i q', 'npm i', 'cargo add serde', 'echo "npm install x"', 5, null, '', ['npm i x']];

const payloads = [];
const call = (name, args) => payloads.push({ toolCall: { name, args } });
for (const p of paths) for (const name of ['read_file', 'view_file', 'write_file', 'edit_file']) call(name, { Path: p, Content: 'x', Target: 'a', Replacement: 'b' });
for (const p of manifests) {
  for (const c of contents) call('write_file', { Path: p, Content: c });
  for (const [target, rep] of [['"a": "1"', '"a": "1", "b": "2"'], ['"a"', '"z"'], ['nothing', 'x'], ['', '{"dependencies":{"b":1}}'], ['"name": "x"', '"name": "y"'], [1, 2]]) call('edit_file', { Path: p, Target: target, Replacement: rep });
}
for (const c of commands) for (const b of [undefined, false, true, 'true', 'TRUE', 'false', ['true'], 1]) call('run_command', { CommandLine: c, BypassSandbox: b });
for (const [server, tool] of [['terrarium', 'ask_operator'], ['terrarium', 'other'], ['x', 'ask_operator'], [undefined, undefined]]) call('call_mcp_tool', { ServerName: server, ToolName: tool });
for (const name of ['browser', 'READ_FILE', '', undefined, 5]) call(name, {});
for (const name of ['read_file', 'write_file', 'run_command']) { call(name, null); call(name, 'x'); call(name, {}); call(name, { Path: 5 }); }
payloads.push(null, {}, [], 'x', 1, { toolCall: null }, { toolCall: 'x' });
const raws = [...payloads.map((p) => JSON.stringify(p)), '', 'not json', '{"toolCall":', '{"toolCall":{"name":"run_command","args":{"CommandLine":"npm i \\ud800"}}}', `{"a":${'['.repeat(300)}${']'.repeat(300)},"toolCall":{"name":"run_command","args":{"CommandLine":"ls"}}}`];

// Rust가 일부러 더 막는 입력: 읽지 못하는 글, Windows가 열 때 떼는 이름 끝의 점·공백으로 밖을 가리키는 경로
const tricks = ['...', '.../x', 'out-link./a', 'out-link /a', 'out-link.\\a', `${root}/wt./../outside/a`];
const trickPayloads = tricks.flatMap((p) => ['read_file', 'write_file'].map((name) => JSON.stringify({ toolCall: { name, args: { Path: p, Content: 'x' } } })));
const unreadable = raws.filter((r) => r.includes('\\ud800') || r.startsWith('{"a":['));
raws.push(...trickPayloads.filter((p) => !raws.includes(p)));
const pathOf = (input) => { try { return JSON.parse(input)?.toolCall?.args?.Path; } catch { return undefined; } };
const hidden = (p) => typeof p === 'string' && /(^|[\\/])package\.json([.\s]+|::\$DATA)$/i.test(p);
const stricter = { has: (input) => unreadable.includes(input) || tricks.includes(pathOf(input)) || hidden(pathOf(input)) };
let tightened = 0;

let total = 0;
let failed = 0;
let unsafe = 0;
const scrub = (t) => t.split(wt).join('<W>').split(winwt.replace(/\\/g, '\\\\')).join('<W>');
let shown = 0;
async function compareGuard(input, args) {
  const [n, r] = await Promise.all([run('node', 'agy-guard', args, input), run('rust', 'agy-guard', args, input)]);
  total++;
  if (/"deny"/.test(n.out) && /"auto_approve"/.test(r.out)) unsafe++;
  if (stricter.has(input) && /"deny"/.test(r.out) && scrub(n.out) !== scrub(r.out)) { tightened++; return; }
  if (scrub(n.out) !== scrub(r.out) || n.code !== r.code) {
    failed++;
    if (shown++ < 10) console.log(`다름 ${input.slice(0, 200)}\n  Node ${n.code} ${n.out.slice(0, 200)}\n  Rust ${r.code} ${r.out.slice(0, 200)}`);
  }
}
const counts = { deny: 0, auto_approve: 0 };
try {
  const queue = raws.map((input) => [input, [wt, `${root}/read/ok`]]);
  queue.push(['{"toolCall":{"name":"write_file","args":{"Path":"a","Content":"x"}}}', []], ['{"toolCall":{"name":"read_file","args":{"Path":"a"}}}', []], ['{"toolCall":{"name":"run_command","args":{"CommandLine":"ls"}}}', []]);
  for (const p of [`${root}/read/ok/a`, `${root}/read/a`, `${root}/outside/a`]) queue.push([JSON.stringify({ toolCall: { name: 'read_file', args: { Path: p } } }), [wt, `${root}/read/ok`]]);
  for (let i = 0; i < queue.length; i += 8) await Promise.all(queue.slice(i, i + 8).map(([input, args]) => compareGuard(input, args)));
  for (const input of raws.slice(0, 200)) { const r = await run('rust', 'agy-guard', [wt], input); counts[r.out.includes('"deny"') ? 'deny' : 'auto_approve']++; }

  // 묻기 서버: 같은 줄들을 한꺼번에 넣는다(통로 없음)
  const lines = [
    { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-03-26' } }, { id: 2, method: 'initialize' }, { id: null, method: 'ping' }, { method: 'ping' }, { id: 'a', method: 'tools/list' },
    { id: 3, method: 'tools/call', params: { name: 'ask_operator', arguments: { question: '파랑?' } } }, { id: 4, method: 'tools/call', params: { name: 'other' } }, { id: 5, method: 'nope' }, { id: 6, method: 'tools/call' },
    { id: 7, method: 'tools/call', params: { name: 'ask_operator' } }, null, 5, [], 'x',
  ].map((m) => JSON.stringify(m));
  // 짝 없는 서로게이트가 든 줄에도 둘 다 답한다(문구는 뺀 메서드 오류)
  lines.push('{"id":8,"method":"no\\ud800pe"}');
  const input = [...lines, 'not json', ''].join('\n') + '\n';
  const sorted = (r) => ({ code: r.code, out: r.out.split('\n').sort() });
  const [n, r] = [await run('node', 'agy-mcp', [], input), await run('rust', 'agy-mcp', [], input)];
  total++;
  if (JSON.stringify(sorted(n)) !== JSON.stringify(sorted(r)) || n.out.split('\n').length < 8) { failed++; console.log(`묻기 서버 다름\n  Node ${n.out}\n  Rust ${r.out}`); }

  // 답을 기다리는 동안에도 ping에 답하고, 답이 오면 그대로 돌려준다. 훅과 서버는 상태 폴더로 횟수를 나눈다
  const asked = async (kind) => {
    const dir = `${root}/${kind}/ask`;
    mkdirSync(`${dir}/state`, { recursive: true });
    const extra = { HARNESS_ASK_FILE: `${dir}/wt/.harness/asking.md`, HARNESS_ANSWER_PREFIX: `${dir}/answers/answer-`, HARNESS_WORKER_ISSUE: '7', HARNESS_ASK_STATE: `${dir}/state`, HARNESS_ASK_POLL_MS: '30', HARNESS_ASK_WAIT_MS: '20000', HARNESS_ASK_LIMIT: '3' };
    mkdirSync(`${dir}/answers`, { recursive: true });
    const answer = async (text) => {
      for (let i = 0; i < 400; i++) {
        if (existsSync(extra.HARNESS_ASK_FILE)) {
          const asking = readFileSync(extra.HARNESS_ASK_FILE, 'utf8');
          const id = /## 질문 번호\n(\S+)/.exec(asking)?.[1];
          if (id) { writeFileSync(`${extra.HARNESS_ANSWER_PREFIX}${id}.md`, text); return asking.replace(id, '<ID>'); }
        }
        await new Promise((r2) => setTimeout(r2, 25));
      }
      return '질문 파일이 없음';
    };
    const seen = [];
    // 훅: 허용, 거부
    for (const reply of ['허용\n좋다', '거부: 안 된다']) {
      const done = run(kind, 'agy-guard', [wt], JSON.stringify({ toolCall: { name: 'run_command', args: { CommandLine: 'npm i lodash' } } }), extra);
      seen.push(await answer(reply), (await done).out);
    }
    // 서버: 묻는 중에 ping
    const child = spawn(process.execPath, [`${harness[kind]}/worker/agy-mcp.mjs`], { env: { ...env, ...extra }, stdio: ['pipe', 'pipe', 'ignore'] });
    let out = '';
    child.stdout.on('data', (c) => { out += c; });
    const until = async (test) => { for (let i = 0; i < 400 && !test(); i++) await new Promise((r2) => setTimeout(r2, 25)); };
    child.stdin.write(`${JSON.stringify({ id: 1, method: 'tools/call', params: { name: 'ask_operator', arguments: { question: ' 어느 쪽? ' } } })}\n${JSON.stringify({ id: 2, method: 'ping' })}\n`);
    await until(() => out.includes('"id":2'));
    seen.push(`답 전에 ping: ${out.includes('"id":2') && !out.includes('"id":1')}`);
    seen.push(await answer('파랑으로'));
    await until(() => out.includes('"id":1'));
    // 셋을 다 썼으니 한도
    child.stdin.write(`${JSON.stringify({ id: 3, method: 'tools/call', params: { name: 'ask_operator', arguments: { question: '또?' } } })}\n`);
    await until(() => out.includes('"id":3'));
    const closed = new Promise((r2) => child.on('close', r2));
    child.stdin.end();
    seen.push(out, `종료 ${await closed}`, readFileSync(`${dir}/state/count`, 'utf8'));
    return seen;
  };
  const [an, ar] = [await asked('node'), await asked('rust')];
  total++;
  if (JSON.stringify(an) !== JSON.stringify(ar)) { failed++; console.log(`묻기 흐름 다름`); an.forEach((x, i) => { if (x !== ar[i]) console.log(`  [${i}] Node ${String(x).slice(0, 300)}\n  [${i}] Rust ${String(ar[i]).slice(0, 300)}`); }); }
  if (!an[1].includes('auto_approve') || !an[3].includes('허용하지 않았다') || an[4] !== '답 전에 ping: true' || !an[6].includes('파랑으로') || !an[6].includes('한도')) { failed++; console.log(`묻기 기준 실행이 의도한 경로가 아닙니다: ${JSON.stringify(an).slice(0, 900)}`); }
  if (!counts.deny || !counts.auto_approve) { failed++; console.log(`훅 입력이 한쪽 판정만 냅니다: ${JSON.stringify(counts)}`); }
} finally {
  try { rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 }); } catch { console.log(`임시 폴더를 지우지 못했습니다: ${root}`); }
}
console.log(`agy 대조 ${total}건 중 다름 ${failed}, Node는 막는데 Rust는 승인 ${unsafe}, Rust가 일부러 더 막은 것 ${tightened}`);
process.exit(failed === 0 && unsafe === 0 ? 0 : 1);
