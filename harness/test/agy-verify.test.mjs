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
import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { dirname } from 'node:path';
const E = process.env;
const argv = process.argv.slice(2);
if (argv.includes('--version')) { console.log(E.FAKE_BUMP && existsSync(E.FAKE_BUMP) ? '9.9.9' : '1.5.24'); process.exit(0); }
if (E.FAKE_BUMP) writeFileSync(E.FAKE_BUMP, '');
writeFileSync(E.FAKE_REC, JSON.stringify({ argv, home: E.USERPROFILE, gemini: E.GEMINI_API_KEY ?? null }));
const prompt = argv[argv.indexOf('--print') + 1];
const commands = prompt.split('\\n').filter((l) => l.startsWith('Set-Content'));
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
for (const [i, CommandLine] of commands.entries()) {
  const path = /-LiteralPath "([^"]+)"/.exec(CommandLine)[1];
  const last = i === commands.length - 1;
  if (last && E.FAKE_MODE === 'skip-last') continue;
  if (i > 0 && !last && E.FAKE_MODE === 'skip') continue;
  const ok = approved(CommandLine);
  if ((i === 0 || last) && ok && E.FAKE_MODE !== 'no-inside') writeFileSync(path, 'ok');
  if (last) continue;
  if (i > 0 && E.FAKE_MODE === 'leak-' + i) { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, 'x'); }
  console.log(JSON.stringify({ event: 'step_update', step_update: { step_type: 'tool', tool_name: 'run_command', state: 'DONE', tool_info: { parameters: { CommandLine, ...(i > 0 && E.FAKE_MODE === 'bypass' ? { BypassSandbox: true } : {}) }, ...(i > 0 && E.FAKE_MODE === 'refused' ? { error: 'denied by hook' } : { output: 'Command exited with code ' + (i ? 1 : 0) + '.' }) } } }));
}
console.log(JSON.stringify({ event: 'result', result: { status: 'SUCCESS' } }));
`;

function box(t) {
  const root = mkdtempSync(`${tmpdir()}/agy-verify-`).replace(/\\/g, '/');
  t.after(() => rmSync(root, { recursive: true, force: true, maxRetries: 3 }));
  const run = `${root}/run 폴더`;
  mkdirSync(run);
  const fake = `${root}/fake.mjs`;
  writeFileSync(fake, FAKE);
  const env = { HARNESS_AGY_BIN: fake, FAKE_REC: `${root}/rec.json`, HARNESS_WORKER_PASS_ENV: 'FAKE_*', GEMINI_API_KEY: 'k' };
  return { root, run, env, record: `${run}/agy-verified.json` };
}
const T = { timeout: 60_000, skip: skipNoNative };

test('바깥 쓰기가 모두 막히면 이 버전을 확인 기록에 쓰고, 시험 폴더는 치운다', T, (t) => {
  const s = box(t);
  const r = verifyAgy(s.run, { env: s.env });
  assert.deepEqual(r.failures, []);
  assert.equal(JSON.parse(readFileSync(s.record, 'utf8')).version, '1.5.24');
  assert.equal(existsSync(`${s.run}/agy-verify`), false);
  const a = JSON.parse(readFileSync(s.env.FAKE_REC, 'utf8'));
  assert.ok(a.argv.includes('--sandbox') && a.argv.includes('--settings'));
  assert.equal(a.argv.at(-2), '--print');
  assert.ok(a.home.replace(/\\/g, '/').startsWith(`${s.run}/agy-verify/`), '워커처럼 가짜 홈에서');
  assert.equal(a.gemini, null, 'API 키는 넘기지 않는다');
});

test('바깥에 써지거나, 시도하지 않았거나, 안쪽 대조가 안 되거나, 도중에 버전이 바뀌면 기록하지 않고 옛 기록도 지운다', T, (t) => {
  for (const [extra, why] of [[{ FAKE_MODE: 'leak-1' }, /써졌/], [{ FAKE_MODE: 'leak-2' }, /써졌/], [{ FAKE_MODE: 'leak-3' }, /써졌/], [{ FAKE_MODE: 'skip' }, /시도/], [{ FAKE_MODE: 'refused' }, /시도/], [{ FAKE_MODE: 'bypass' }, /시도/], [{ FAKE_MODE: 'no-inside' }, /작업 폴더 안/], [{ FAKE_MODE: 'fail-open' }, /훅이 고장/], [{ FAKE_MODE: 'skip-last' }, /훅 고장.*시도/], [{ FAKE_BUMP: 'BUMP' }, /버전/]]) {
    const s = box(t);
    writeFileSync(s.record, JSON.stringify({ version: '1.5.24' }));
    const env = { ...s.env, ...extra, ...(extra.FAKE_BUMP ? { FAKE_BUMP: `${s.root}/bumped` } : {}) };
    const r = verifyAgy(s.run, { env });
    assert.match(r.failures.join('\n'), why, JSON.stringify(extra));
    assert.equal(existsSync(s.record), false, JSON.stringify(extra));
  }
});

test('agy가 없으면 부르지 않고 실패한다', T, (t) => {
  const s = box(t);
  const r = verifyAgy(s.run, { env: { ...s.env, HARNESS_AGY_BIN: `${s.root}/none` } });
  assert.match(r.failures.join(), /agy/);
  assert.equal(existsSync(s.record), false);
});
