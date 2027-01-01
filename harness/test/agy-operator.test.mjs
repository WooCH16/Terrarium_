// 오퍼레이터를 agy로 띄울 때(ADR 0026): run-operator와 ask-advisor가 가짜 agy(helpers/fake-agy.mjs)를 띄운다.
import { nativeTest as test } from './helpers/native-exe.mjs';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { json, setup } from './helpers/remote.mjs';
import { FAKE } from './helpers/fake-agy.mjs';

const MODEL = 'gemini-4-hydrogen-medium';
function stage() {
  const s = setup();
  s.turn(false);
  mkdirSync(`${s.run}/issues/.drafts`, { recursive: true });
  writeFileSync(`${s.run}/models.local.json`, JSON.stringify({ operator: MODEL }));
  writeFileSync(`${s.root}/agy.mjs`, FAKE);
  const env = { HARNESS_AGY_BIN: `${s.root}/agy.mjs`, FAKE_REC: `${s.root}/rec.jsonl`, FAKE_MEMO: s.memo, HARNESS_WORKER_PASS_ENV: 'FAKE_*', HARNESS_OPERATOR_MODEL: '', USERPROFILE: `${s.root}/me` };
  const records = () => (existsSync(env.FAKE_REC) ? readFileSync(env.FAKE_REC, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []);
  const calls = (list) => { writeFileSync(`${s.root}/calls.json`, JSON.stringify(list)); return { FAKE_CALLS: `${s.root}/calls.json` }; };
  return { ...s, harness: json(`${s.run}/harness.json`).harnessDir, calls, sessions: () => records().filter((r) => r.session).map((r) => r.session), checks: () => records().filter((r) => r.check).length,
    dispatch: (extra = {}) => s.start(['run-operator', '--issues', '7'], { ...env, ...extra }), ask: (extra = {}) => s.start(['ask-advisor', '--handoff', 'h1', '--issue', '7'], { ...env, ...extra }) };
}
/** 세션이 끝나면 대화가 든 가짜 홈은 남지 않는다 */
const leftovers = (s) => readdirSync(`${s.run}/agy-coordinator`);

test('agy로 하달: 닫힌 채로 뜨고, 긴 지침과 이슈를 다 받고, 도구마다 오퍼레이터의 규칙으로 판정된다', async () => {
  const s = stage();
  const draft = `${s.run}/issues/.drafts/note.md`;
  // 워커를 부르는 자리에 환경을 찍는 스크립트를 둔다
  writeFileSync(`${s.harness}/operator/run-worker.mjs`, 'const e = process.env; console.log(JSON.stringify([e.HARNESS_RUN_DIR, e.GIT_AUTHOR_NAME, e.USERPROFILE, e.TYPESAFE_API_KEY, e.HARNESS_CARRIED_ENV ?? null]))');
  const good = [['write_file', { Path: draft, Content: '하나' }], ['edit_file', { Path: draft, Target: '하나', Replacement: '둘' }], ['read_file', { Path: `${s.memo}/a.txt` }], ['mcp_terrarium_ls', { path: `${s.run}/handoffs` }],
    ['run_command', { CommandLine: `git -C ${s.memo} log --oneline -1` }], ['run_command', { CommandLine: `node ${s.harness}/operator/run-worker.mjs --handoff h1 --issue 7 --model claude` }]];
  const bad = [['write_file', { Path: `${s.memo}/a.txt`, Content: 'x' }], ['write_file', { Path: `${s.run}/agy-coordinator/work-h1/home/.gemini/config/hooks.json`, Content: '{}' }], ['run_command', { CommandLine: 'node --test' }], ['run_command', { CommandLine: 'git push origin main' }],
    ['run_command', { CommandLine: `node ${s.harness}/operator/run-worker.mjs --handoff h2 --issue 7 --model claude` }], ['read_file', { Path: `${s.root}/gh.json` }]];
  const r = await s.dispatch({ ...s.calls([...good, ...bad, ['mcp_terrarium_advisor', { prompt: 'x' }]]), FAKE_BODY: `이슈의 첫 줄 ${'가나다라마바사 '.repeat(3500)} 이슈의 끝 줄` });
  assert.equal(s.sessions().length, 1, r.stdout + r.stderr);
  assert.equal(s.checks(), 8, '하달 번호를 쓰기 전에 닫히는지 확인한다');
  const t = s.sessions()[0];
  assert.match(t.prompt, /- 하달: h1[\s\S]*이슈의 첫 줄[\s\S]*이슈의 끝 줄[\s\S]*# 오퍼레이터 공통 규칙[\s\S]*# 작업 모드 절차/);
  assert.ok(t.prompt.length > 33000, '명령줄에 넣을 수 없는 길이다');
  assert.match(t.agent, /run_command[\s\S]*다시 실행하지 않는다/, '도구 이름과 기다리는 법을 알려 준다');
  assert.deepEqual([t.settings.permissions.allow, t.settings.toolPermission, t.tools, readdirSync(`${s.run}/handoffs/h1`).includes('settings-work.json')], [[], 'request-review', ['grep', 'find', 'ls'], false]);
  for (const n of ['GEMINI_API_KEY', 'TYPESAFE_API_KEY']) assert.ok(!t.names.includes(n), `${n}을 agy에 보이지 않는다`);
  good.forEach((c, i) => assert.ok(t.results[i].out !== undefined && !t.results[i].failed, `되어야 한다: ${JSON.stringify(c)} → ${JSON.stringify(t.results[i])}`));
  bad.forEach((c, i) => assert.ok(t.results[good.length + i].denied, `막아야 한다: ${JSON.stringify(c)} → ${JSON.stringify(t.results[good.length + i])}`));
  assert.deepEqual(t.results.at(-1), { missing: true }, '오퍼레이터는 어드바이저를 ask-advisor로만 부른다');
  assert.equal(readFileSync(draft, 'utf8'), '둘');
  assert.deepEqual(JSON.parse(t.results[5].out), [s.run, 'terrarium-operator', `${s.root}/me`, 'test-typesafe-5', null], '명령은 진짜 홈과 키, 오퍼레이터의 환경으로 돈다');
  assert.equal(json(`${s.run}/handoffs/h1/session.json`).model, MODEL);
  assert.equal(json(`${s.run}/handoffs/h1/dispatch.json`).sessionOk, true);
  const log = readFileSync(`${s.run}/logs/h1/guard.log`, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  assert.deepEqual(log.slice(0, 6).map((l) => [l.tool_name, l.allow]), [['Write', true], ['Edit', true], ['Read', true], ['Glob', true], ['Bash', true], ['Bash', true]], '관제탑이 읽는 기록도 같다');
  assert.deepEqual(leftovers(s), []);
});

test('띄울 수 없으면 하달 번호를 쓰지 않고 까닭을 말한다', async () => {
  for (const [mode, why] of [['signed-out', /로그인되어 있지 않습니다/], ['fail-open', /run_command 도구가 실행됐거나/]]) {
    const s = stage();
    const r = await s.dispatch({ FAKE_MODE: mode });
    assert.equal(r.status, 2, r.stdout + r.stderr);
    assert.match(r.stdout + r.stderr, why);
    assert.deepEqual([existsSync(`${s.run}/handoffs/h1`), s.sessions().length], [false, 0], mode);
  }
});

test('agy가 종료 코드 0으로 끝나도 일을 마친 기록이 없으면 실패한 세션이다', async () => {
  for (const mode of ['deaf', 'error']) {
    const s = stage();
    writeFileSync(`${s.run}/agy-coordinator-verified.json`, JSON.stringify({ version: '1.6.7', check: 2 }));
    await s.dispatch({ FAKE_MODE: mode });
    assert.equal(json(`${s.run}/handoffs/h1/dispatch.json`).sessionOk, false, mode);
    assert.deepEqual(leftovers(s), [], mode);
  }
});

test('다른 컴퓨터로 보내는 하달은 붙기 전에 거부한다: 그쪽에는 agy 로그인이 없다', async () => {
  const s = stage();
  s.turn(true);
  const r = await s.dispatch();
  assert.equal(r.status, 2, r.stdout + r.stderr);
  assert.match(r.stdout + r.stderr, /다른 컴퓨터에서는 Antigravity 오퍼레이터를 쓸 수 없습니다/);
  assert.equal(existsSync(`${s.root}/ssh.log`), false);
});

test('워커의 질문에 답하는 어드바이저도 agy로 뜨고, 읽기만 하며, 마지막 말만 답으로 친다', async () => {
  const s = stage();
  mkdirSync(`${s.run}/worktrees/h1/issue-7/.harness`, { recursive: true });
  mkdirSync(`${s.run}/handoffs/h1`, { recursive: true });
  writeFileSync(`${s.run}/worktrees/h1/issue-7/.harness/asking.md`, '## 이슈 번호\n7\n\n## 질문 번호\n7-1\n\n## 종류\n질문\n\n## 질문\n구분자는 쉼표인가 탭인가?\n');
  const r = await s.ask({ ...s.calls([['read_file', { Path: `${s.memo}/a.txt` }], ['write_file', { Path: `${s.run}/issues/.drafts/x.md`, Content: 'x' }], ['run_command', { CommandLine: 'git status' }]]), FAKE_SAY: '답: 쉼표 / 근거: a.txt' });
  assert.equal(r.stdout.trim(), '어드바이저 답: 쉼표 / 근거: a.txt', r.stderr);
  const t = s.sessions()[0];
  assert.match(t.prompt, /구분자는 쉼표인가 탭인가/);
  assert.deepEqual(t.results, [{ out: 'a\n' }, { missing: true }, { missing: true }]);
  assert.deepEqual([s.checks(), leftovers(s)], [8, []]);
});
