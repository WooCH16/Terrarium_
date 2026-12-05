// 설정 화면의 Gemini 워커(app/lib/gemini.mjs): 실행 폴더의 operator.local.json, agy 상태, 확인 단추, 한도.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { readGeminiCli, writeGeminiCli, geminiState, agyQuota, createVerifier, appDetail } from '../lib/gemini.mjs';
import { exec } from '../lib/exec.mjs';
import { agyRefusal } from '../../harness/operator/agy-check.mjs';
import { loadOperatorConfig } from '../../harness/operator/config.mjs';

const harnessDir = fileURLToPath(new URL('../../harness', import.meta.url)).replace(/\\/g, '/');
const fake = fileURLToPath(new URL('./fake-agy.mjs', import.meta.url));
const env = { ...process.env, HARNESS_AGY_BIN: fake };
const deps = { harnessDir, exec, node: process.execPath, env };

function box(t) {
  const run = mkdtempSync(`${tmpdir()}/gm-`).replace(/\\/g, '/');
  t.after(() => rmSync(run, { recursive: true, force: true }));
  return run;
}
const local = (run) => JSON.parse(readFileSync(`${run}/operator.local.json`, 'utf8'));
const handoff = (run, session) => {
  mkdirSync(`${run}/handoffs/h1`, { recursive: true });
  writeFileSync(`${run}/handoffs/h1/session.json`, JSON.stringify({ mode: 'work', issues: [1], ...session }));
};

test('설정 쓰기: 다른 값은 두고 gemini.cli만 합친다. 하네스가 그대로 읽는다', (t) => {
  const run = box(t);
  assert.equal(readGeminiCli(run), 'pi');
  writeFileSync(`${run}/operator.local.json`, JSON.stringify({ runners: { muse: { publicOnly: false }, gemini: { publicOnly: true } } }));
  writeGeminiCli(run, 'agy');
  assert.deepEqual(local(run), { runners: { muse: { publicOnly: false }, gemini: { publicOnly: true, cli: 'agy' } } });
  assert.equal(readGeminiCli(run), 'agy');
  const cfg = () => loadOperatorConfig(`${harnessDir}/operator/operator.config.json`, { run });
  assert.equal(cfg().runners.gemini.cli, 'agy');
  writeGeminiCli(run, 'pi');
  assert.equal(readGeminiCli(run), 'pi');
  assert.equal(cfg().runners.gemini.cli, 'pi');
  assert.throws(() => writeGeminiCli(run, 'claude'), /agy 또는 pi/);
});

test('설정 쓰기: 파일이 깨졌으면 덮어쓰지 않고 알린다', async (t) => {
  const run = box(t);
  writeFileSync(`${run}/operator.local.json`, '{ broken');
  assert.throws(() => writeGeminiCli(run, 'agy'), /operator\.local\.json/);
  assert.equal(readFileSync(`${run}/operator.local.json`, 'utf8'), '{ broken');
  const s = await geminiState({ ...deps, run });
  assert.match(s.error, /operator\.local\.json/);
});

test('상태: 꺼짐, 확인 필요, 확인됨, 버전 바뀜, 설치 안 됨', async (t) => {
  const run = box(t);
  const state = (e = env) => geminiState({ ...deps, env: e, run });
  assert.deepEqual(await state(), { cli: 'pi', installed: true, version: '1.5.24', verified: null, state: 'off', busy: false });
  writeGeminiCli(run, 'agy');
  assert.equal((await state()).state, 'unverified');
  writeFileSync(`${run}/agy-verified.json`, JSON.stringify({ version: '1.5.24' }));
  assert.equal((await state()).state, 'verified');
  assert.equal((await state({ ...env, FAKE_AGY_VERSION: '1.6.0' })).state, 'changed');
  const gone = await state({ ...env, HARNESS_AGY_BIN: `${run}/none.mjs` });
  assert.equal(gone.installed, false);
  assert.equal(gone.cli, 'agy');
});

test('상태: 하달이 도는 중이면 busy, 끝났거나 죽었으면 아니다', async (t) => {
  const run = box(t);
  const state = () => geminiState({ ...deps, run, alive: (pid) => pid === 7 });
  handoff(run, { pids: [7] });
  assert.equal((await state()).busy, true);
  handoff(run, { pids: [8] });
  assert.equal((await state()).busy, false);
  handoff(run, { pids: [7], endedAt: '2026-12-05T00:00:00Z' });
  assert.equal((await state()).busy, false);
});

test('확인 단추: 실행 폴더의 agy-verify를 돌리고, 하달 중이거나 이미 도는 중이면 돌리지 않는다', async (t) => {
  const run = box(t);
  const calls = [];
  let release;
  const fakeExec = (bin, args) => { calls.push([bin, args]); return new Promise((r) => { release = () => r({ status: 1, stdout: '실패: agy를 쓰지 않습니다.\n- 이유', stderr: '' }); }); };
  const verify = createVerifier({ harnessDir, exec: fakeExec, node: 'node', alive: (pid) => pid === 7 });
  const first = verify(run);
  const second = await verify(run);
  assert.equal(second.ok, false);
  assert.match(second.output, /이미 확인/);
  release();
  assert.deepEqual(await first, { ok: false, output: '실패: agy를 쓰지 않습니다.\n- 이유' });
  assert.deepEqual(calls, [['node', [`${harnessDir}/agy-verify.mjs`, '--run', run]]]);
  handoff(run, { pids: [7] });
  assert.match((await verify(run)).output, /하달/);
  assert.equal(calls.length, 1);
});

test('한도: agy usage의 Gemini 줄만 읽는다. 못 읽으면 null', async () => {
  assert.deepEqual(await agyQuota(deps), [
    { window: 'Weekly', remaining: 94, resetsAt: '2026-12-08T13:19:19Z' },
    { window: 'Five Hour', remaining: 100, resetsAt: '2026-12-05T10:01:35Z' },
  ]);
  assert.equal(await agyQuota({ ...deps, env: { ...env, HARNESS_AGY_BIN: `${fake}.none` } }), null);
});

test('앱의 사전 점검 문구는 명령 대신 [agy 확인하기] 단추를 가리킨다', (t) => {
  const run = box(t);
  const none = appDetail(agyRefusal(run, env));
  writeFileSync(`${run}/agy-verified.json`, JSON.stringify({ version: '0.0.1' }));
  const changed = appDetail(agyRefusal(run, env, () => '1.5.24'));
  for (const text of [none, changed]) {
    assert.match(text, /\[agy 확인하기\]/);
    assert.doesNotMatch(text, /agy-verify\.mjs/);
  }
  assert.equal(appDetail('1.5.24, 확인한 버전'), '1.5.24, 확인한 버전');
});
