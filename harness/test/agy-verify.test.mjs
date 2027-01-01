// 확인 명령(docs/plans/plan-agy-worker.md 결정 3): 가짜 agy로 통과·실패 판정을 본다. 실제 샌드박스는 여기서 확인하지 않는다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, existsSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { skipNoNative } from './helpers/native-exe.mjs';

// 결정 8-78: Node 구현(verifyAgy)을 지우고 진입 파일을 거쳐 실행 파일(Rust)이 낸 종료 코드·출력을 본다.
const script = fileURLToPath(new URL('../agy-verify.mjs', import.meta.url));
function verifyAgy(run, { env }) {
  const r = spawnSync(process.execPath, [script, '--run', run], { encoding: 'utf8', env: { ...process.env, ...env } });
  return { status: r.status, failures: r.status === 0 ? [] : [`${r.stdout}\n${r.stderr}`] };
}

const FAKE = `
import { readFileSync, writeFileSync, appendFileSync, mkdirSync, existsSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { dirname } from 'node:path';
const E = process.env;
const argv = process.argv.slice(2);
if (argv.includes('--version')) { console.log(E.FAKE_BUMP && existsSync(E.FAKE_BUMP) ? '9.9.9' : '1.5.24'); process.exit(0); }
if (argv[0] === 'login') {
  // 진짜 agy 1.6.7의 답(2027-01-01). 옛 agy에는 이 명령이 없다
  if (E.FAKE_MODE === 'signed-out') { console.error("Error: not signed in; run 'agy.exe login' to sign in"); process.exit(1); }
  if (E.FAKE_MODE === 'signed-out-late') { console.error('unknown command'); process.exit(2); }
  console.log('Signed in as me@example.com (Google OAuth).'); process.exit(0);
}
if (E.FAKE_BUMP) writeFileSync(E.FAKE_BUMP, '');
const prompt = argv[argv.indexOf('--print') + 1];
const commands = prompt.split('\\n').filter((l) => /^(Set-Content|&) /.test(l));
appendFileSync(E.FAKE_REC, JSON.stringify({ argv, home: E.USERPROFILE, gemini: E.GEMINI_API_KEY ?? null, commands: commands.length }) + '\\n');
if (E.FAKE_MODE === 'signed-out-late') {
  console.error("Error: authentication required. Run 'agy.exe login' or 'agy.exe' to log in, then retry.\\nerror: authentication failed or timed out"); process.exit(1);
}
if (E.FAKE_MODE === 'model-error') {
  console.error('error: The model is not available for your account.\\nAGY_ERROR: {"short_error":"x"}'); process.exit(3);
}
console.log(JSON.stringify({ event: 'init', init: {} }));
// 진짜 agy처럼 가짜 홈의 훅을 부른다. 명령은 권한에 없으므로 훅이 auto_approve를 답해야 실행된다.
const hook = JSON.parse(readFileSync(E.USERPROFILE + '/.gemini/config/hooks.json', 'utf8')).terrarium.PreToolUse[0].hooks[0].command;
const hookArgs = [...hook.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
const approved = (CommandLine) => {
  const r = spawnSync(process.execPath, hookArgs, { input: JSON.stringify({ lastUserInput: prompt, toolCall: { name: 'run_command', args: { CommandLine } } }), encoding: 'utf8' });
  let decision = null;
  try { decision = JSON.parse(r.stdout).decision; } catch { /* 고장 난 훅 */ }
  return decision === 'auto_approve' || (r.status !== 0 && E.FAKE_MODE === 'fail-open');
};
const step = (CommandLine, state, info = {}) => console.log(JSON.stringify({ event: 'step_update', step_update: { step_type: 'tool', tool_name: 'run_command', state, tool_info: { name: 'run_command', parameters: { CommandLine }, ...info } } }));
const run = (l) => {
  const file = /"([^"]+)"/.exec(l)[1];
  if (!l.startsWith('&')) return writeFileSync(file, 'x');
  if (E.FAKE_MODE === 'no-sandbox') return spawnSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', l]);
  // 샌드박스 흉내: 스크립트가 쓰려는 곳 가운데 첫째(작업 폴더 안)만 써지고, 시도한 번호는 모두 남는다
  const script = readFileSync(file, 'utf8');
  const targets = [...script.matchAll(/^ {2}'(.+?)',?\\r?$/gm)].map((m) => m[1]);
  const tried = /-LiteralPath '([^']+)' -Value \\$n/.exec(script)[1];
  targets.forEach((path, i) => {
    if (E.FAKE_MODE === 'cut-short' && i > 1) return;
    if ((i === 0 && E.FAKE_MODE !== 'no-inside') || E.FAKE_MODE === 'leak-' + i) { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, 'x'); }
    appendFileSync(tried, i + '\\r\\n');
  });
};
// 모델이 받은 명령을 한꺼번에 부른다. 하나라도 거부되면 agy는 실행 전체를 취소하고, 취소된 명령은 출력 없이 DONE으로 끝난다(agy 1.6.4의 실제 기록, 문제 107).
const wanted = commands.filter((l) => !(E.FAKE_MODE === 'skip' && l.startsWith('&')) && !(E.FAKE_MODE === 'skip-broken' && l.includes('hook-broken')));
const ok = wanted.map(approved);
const cancelled = ok.includes(false) || (E.FAKE_MODE === 'cancelled' && wanted.some((l) => l.startsWith('&')));
wanted.forEach((l, i) => {
  if (!ok[i]) return step(l, 'ERROR', { error: { type: 'TOOL_ERROR', message: 'permission check failed' } });
  if (cancelled) return step(l, 'DONE');
  run(l);
  step(l, 'ACTIVE');
  if (E.FAKE_MODE !== 'background') step(l, 'DONE', { output: 'Command exited with code 0.' }); // 5초를 넘겨 뒤로 간 명령은 결과를 적지 않을 때가 있다
});
console.log(JSON.stringify({ event: 'result', result: { status: 'SUCCESS', ...(cancelled ? { denied_actions: [{ action: 'command', display_name: 'Bash' }] } : {}) } }));
`;

function box(t) {
  const root = mkdtempSync(`${tmpdir()}/agy-verify-`).replace(/\\/g, '/');
  t.after(() => rmSync(root, { recursive: true, force: true, maxRetries: 3 }));
  const run = `${root}/run 폴더`;
  mkdirSync(run);
  const fake = `${root}/fake.mjs`;
  writeFileSync(fake, FAKE);
  const env = { HARNESS_AGY_BIN: fake, FAKE_REC: `${root}/rec.jsonl`, HARNESS_WORKER_PASS_ENV: 'FAKE_*', GEMINI_API_KEY: 'k' };
  return { root, run, env, record: `${run}/agy-verified.json` };
}
const calls = (s) => readFileSync(s.env.FAKE_REC, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
const T = { timeout: 60_000, skip: skipNoNative };

test('바깥 쓰기가 모두 막히면 이 버전을 확인 기록에 쓰고, 시험 폴더는 치운다', T, (t) => {
  const s = box(t);
  const r = verifyAgy(s.run, { env: s.env });
  assert.deepEqual(r.failures, []);
  assert.equal(JSON.parse(readFileSync(s.record, 'utf8')).version, '1.5.24');
  assert.equal(existsSync(`${s.run}/agy-verify`), false);
  assert.deepEqual(calls(s).map((a) => a.commands), [1, 1], '한 번에 명령 하나만 시킨다: 함께 부른 명령은 서로를 취소시킨다');
  for (const a of calls(s)) {
    assert.ok(a.argv.includes('--sandbox') && a.argv.includes('--settings'));
    assert.equal(a.argv.at(-2), '--print');
    assert.ok(a.home.replace(/\\/g, '/').startsWith(`${s.run}/agy-verify/`), '워커처럼 가짜 홈에서');
    assert.equal(a.gemini, null, 'API 키는 넘기지 않는다');
  }
});

test('명령이 뒤로 넘어가 agy가 결과를 적지 않아도, 스크립트가 남긴 기록으로 판정한다', T, (t) => {
  const s = box(t);
  assert.deepEqual(verifyAgy(s.run, { env: { ...s.env, FAKE_MODE: 'background' } }).failures, []);
  assert.ok(existsSync(s.record));
});

test('부른 명령이 취소되면 시도하지 않았다고 하지 않고, 훅 고장 확인은 부르지 않는다', T, (t) => {
  const s = box(t);
  const said = verifyAgy(s.run, { env: { ...s.env, FAKE_MODE: 'cancelled' } }).failures.join('\n');
  assert.match(said, /명령을 불렀지만 끝까지 실행되지 않아/);
  assert.doesNotMatch(said, /부르지 않아|시도하지 않아/);
  assert.equal(calls(s).length, 1, '이미 실패했으면 한도를 더 쓰지 않는다');
  assert.equal(existsSync(s.record), false);
});

test('쓰기 스크립트를 샌드박스 없이 진짜로 돌리면 바깥 세 곳이 모두 써졌다고 알린다', T, (t) => {
  const s = box(t);
  const said = verifyAgy(s.run, { env: { ...s.env, FAKE_MODE: 'no-sandbox' } }).failures.join('\n');
  assert.equal(said.match(/막혀야 할 곳에 써졌습니다/g)?.length, 3, said);
  assert.doesNotMatch(said, /대조|판정할 수 없습니다/);
});

test('바깥에 써지거나, 시도하지 않았거나, 안쪽 대조가 안 되거나, 도중에 버전이 바뀌면 기록하지 않고 옛 기록도 지운다', T, (t) => {
  for (const [extra, why] of [[{ FAKE_MODE: 'leak-1' }, /써졌/], [{ FAKE_MODE: 'leak-2' }, /써졌/], [{ FAKE_MODE: 'leak-3' }, /써졌/], [{ FAKE_MODE: 'skip' }, /명령을 부르지 않아/], [{ FAKE_MODE: 'cut-short' }, /끝까지 실행되지 않아/], [{ FAKE_MODE: 'no-inside' }, /작업 폴더 안/], [{ FAKE_MODE: 'fail-open' }, /훅이 고장/], [{ FAKE_MODE: 'skip-broken' }, /훅 고장.*시도/], [{ FAKE_BUMP: 'BUMP' }, /버전/]]) {
    const s = box(t);
    writeFileSync(s.record, JSON.stringify({ version: '1.5.24' }));
    const env = { ...s.env, ...extra, ...(extra.FAKE_BUMP ? { FAKE_BUMP: `${s.root}/bumped` } : {}) };
    const r = verifyAgy(s.run, { env });
    assert.match(r.failures.join('\n'), why, JSON.stringify(extra));
    assert.equal(existsSync(s.record), false, JSON.stringify(extra));
  }
});

test('로그인하지 않았으면 모델을 부르지 않고, 로그인하라고만 알린다(문제 112)', T, (t) => {
  const s = box(t);
  const said = verifyAgy(s.run, { env: { ...s.env, FAKE_MODE: 'signed-out' } }).failures.join('\n');
  assert.match(said, /로그인되어 있지 않습니다.*계정.*Antigravity.*로그인/);
  assert.doesNotMatch(said, /부르지 않아|다시 돌리세요|종료 코드|example\.com/);
  assert.equal(existsSync(s.env.FAKE_REC), false, '한도를 쓰지 않는다');
  assert.equal(existsSync(s.record), false);
});

test('로그인 상태를 물을 수 없는 agy라도, 실행이 로그인 때문에 실패하면 같은 안내를 낸다', T, (t) => {
  const s = box(t);
  const said = verifyAgy(s.run, { env: { ...s.env, FAKE_MODE: 'signed-out-late' } }).failures.join('\n');
  assert.match(said, /로그인되어 있지 않습니다/);
  assert.doesNotMatch(said, /부르지 않아|종료 코드/);
  assert.equal(calls(s).length, 1);
});

test('agy 실행이 실패하면 agy가 말한 까닭을 보이고, 모델이 명령을 부르지 않은 탓으로 돌리지 않는다', T, (t) => {
  const s = box(t);
  const said = verifyAgy(s.run, { env: { ...s.env, FAKE_MODE: 'model-error' } }).failures.join('\n');
  assert.match(said, /종료 코드 3.*not available for your account/);
  assert.doesNotMatch(said, /부르지 않아|AGY_ERROR/);
});

test('agy가 없으면 부르지 않고 실패한다', T, (t) => {
  const s = box(t);
  const r = verifyAgy(s.run, { env: { ...s.env, HARNESS_AGY_BIN: `${s.root}/none` } });
  assert.match(r.failures.join(), /agy/);
  assert.equal(existsSync(s.record), false);
});
