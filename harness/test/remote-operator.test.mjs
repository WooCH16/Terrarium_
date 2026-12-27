// 원격 오퍼레이터(docs/plans/plan-remote-operator.md): 가짜 ssh·scp로 이 PC의 다른 폴더를 원격 컴퓨터처럼 쓴다.
// run-operator·wait-operator·stop-operator의 모양은 그대로이고, 설정 파일(HARNESS_OPERATOR_REMOTE)만 다르다.
import { nativeTest as test } from './helpers/native-exe.mjs';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { files, json, remoteRun, setup, TOKENS, until, waitToken } from './helpers/remote.mjs';

test('원격 하달: 출력·종료 코드·브랜치·기록이 이 PC에서 돌 때와 같은 자리에 오고, 토큰은 세션의 환경에만 있다', () => {
  const s = setup();
  mkdirSync(`${s.run}/handoffs/h1`); // 이 PC에서 돈 하달이 이미 있으면 번호가 이어진다
  const main = s.git('rev-parse', 'main');
  const r = s.call(['run-operator', '--issues', '7']);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(r.stdout.trim(), '#7 | 진행중 | https://x/issues/7');
  assert.match(r.stderr, /opencode: OPENCODE_API_KEY 없음/);

  assert.match(s.git('log', '-1', '--format=%s', 'h2/issue-7'), /이슈 7/);
  assert.equal(s.git('rev-parse', 'integration/h2'), s.git('rev-parse', 'h2/issue-7'));
  assert.equal(s.git('rev-parse', 'main'), main);
  const h = `${s.run}/handoffs/h2`;
  assert.deepEqual([json(`${h}/dispatch.json`).sessionOk, json(`${h}/dispatch.json`).live, json(`${h}/remote.json`).state], [true, [7], 'done']);
  assert.match(readFileSync(`${h}/workers.jsonl`, 'utf8'), /"end"/);
  assert.deepEqual(json(`${h}/session.json`).pids, []);
  assert.equal(json(`${s.run}/handoffs/no-report.json`)['7'], 1); // 가짜 세션은 보고서를 올리지 않는다

  const { env, argv, run } = json(s.seen);
  assert.deepEqual(env, { CLAUDE_CODE_OAUTH_TOKEN: 'claude', TERRARIUM_CLAUDE_WORKER_TOKEN: 'claude', GH_TOKEN: 'gh', META_API_KEY: 'meta', GEMINI_API_KEY: 'gemini', ANTHROPIC_API_KEY: null, TYPESAFE_API_KEY: null });
  assert.ok(run.startsWith(`${s.home}/.terrarium-remote/runs/`), run);
  const secret = (text) => Object.values(TOKENS).some((t) => text.includes(t));
  assert.ok(!secret(readFileSync(`${s.root}/ssh.log`, 'utf8')) && !secret(argv.join(' ')) && !secret(r.stdout + r.stderr));
  for (const f of [...files(s.home), ...files(s.run)]) assert.ok(!secret(readFileSync(f, 'latin1')), `토큰이 파일에 남음: ${f}`);
  // 끝난 하달의 흔적은 원격에 남지 않는다(번호 자리만)
  assert.deepEqual(readdirSync(`${remoteRun(s)}/handoffs/h2`), []);
  assert.equal(execFileSync('git', ['-C', `${remoteRun(s)}/memo`, 'for-each-ref', '--format=%(refname:short)', 'refs/heads'], { encoding: 'utf8' }).trim(), 'main');

  // 끄면 전과 같이 이 PC에서 돈다
  s.turn(false);
  const calls = readFileSync(`${s.root}/ssh.log`, 'utf8');
  const local = s.call(['run-operator', '--issues', '8']);
  assert.equal(local.status, 0, local.stdout + local.stderr);
  assert.equal(json(s.seen).run, s.run);
  assert.equal(readFileSync(`${s.root}/ssh.log`, 'utf8'), calls);
});

test('세션이 띄우는 명령에서 Claude 토큰이 지워져도 claude 워커는 자기 토큰만 받는다', () => {
  const s = setup();
  const r = s.call(['run-operator', '--issues', '7'], { FAKE_WORKER: '1', HARNESS_WORKER_PASS_ENV: 'FAKE_SEEN' });
  assert.equal(r.status, 0, r.stdout + r.stderr);
  const out = readFileSync(`${s.seen}.out`, 'utf8');
  assert.ok(existsSync(`${s.seen}.worker`), out);
  assert.deepEqual(json(`${s.seen}.worker`), { CLAUDE_CODE_OAUTH_TOKEN: 'claude', TERRARIUM_CLAUDE_WORKER_TOKEN: null, GH_TOKEN: null, META_API_KEY: null, GEMINI_API_KEY: null, ANTHROPIC_API_KEY: null, TYPESAFE_API_KEY: null });
  assert.ok(!Object.values(TOKENS).some((t) => out.includes(t)));
});

test('도는 중에 연결이 끊겨도 하달은 계속 돌고, 다시 붙어 결과를 받는다', async () => {
  const s = setup();
  writeFileSync(s.hold, '');
  const first = s.call(['run-operator', '--issues', '7'], { HARNESS_BG_WAIT_MS: '1000' });
  assert.equal(first.status, 8, first.stdout + first.stderr);
  await until('도는 기록', () => existsSync(`${s.run}/handoffs/h1/workers.jsonl`));
  assert.equal(json(`${s.run}/handoffs/h1/session.json`).pid, json(`${s.run}/handoffs/h1/remote.json`).driverPid);
  writeFileSync(s.down, '');
  await until('끊긴 뒤 다시 붙으려 함', () => readFileSync(`${s.root}/ssh.log`, 'utf8').split('remote-agent').length > 3);
  rmSync(s.hold);
  await until('원격 하달의 끝', () => existsSync(`${remoteRun(s)}/handoffs/h1/dispatch.json`) && json(`${remoteRun(s)}/handoffs/h1/dispatch.json`).endedAt);
  assert.equal(s.git('for-each-ref', '--format=%(refname:short)', 'refs/heads/h1'), '');
  rmSync(s.down);
  const done = s.call(['wait-operator', '--wait', waitToken(first)]);
  assert.equal(done.status, 0, done.stdout + done.stderr);
  assert.match(done.stdout, /#7 \| 진행중/);
  assert.match(s.git('log', '-1', '--format=%s', 'h1/issue-7'), /이슈 7/);
});

test('이 PC의 드라이버가 죽어도 wait-operator가 다시 붙어 결과를 받는다', async () => {
  const s = setup();
  writeFileSync(s.hold, '');
  const first = s.call(['run-operator', '--issues', '7'], { HARNESS_BG_WAIT_MS: '1000' });
  const token = waitToken(first);
  await until('도는 기록', () => existsSync(`${s.run}/handoffs/h1/workers.jsonl`));
  // 기다리는 프로세스(대기 기록의 pid)와 드라이버를 함께 끝낸다(이 PC가 꺼졌다 켜진 것과 같다)
  for (const pid of [json(`${s.run}/handoffs/bg/${token}.json`).pid, json(`${s.run}/handoffs/h1/remote.json`).driverPid]) spawnSync('taskkill', ['/F', '/PID', String(pid)]);
  await until('드라이버가 끝남', () => { try { process.kill(json(`${s.run}/handoffs/h1/remote.json`).driverPid, 0); return false; } catch { return true; } });
  // 원격에서는 아직 돈다: 같은 이슈를 또 하달하지 않고, 결과를 받을 방법을 알려 준다
  const again = s.call(['run-operator', '--issues', '7']);
  assert.equal(again.status, 9, again.stdout + again.stderr);
  assert.match(again.stdout, new RegExp(`이슈 #7은 도는 하달.*--wait ${token}`));
  const onTop = s.call(['run-operator', '--issues', '8', '--base', 'h1']);
  assert.equal(onTop.status, 9, onTop.stdout + onTop.stderr);
  assert.match(onTop.stdout, new RegExp(`시작 지점 h1이 아직 돕니다.*--wait ${token}`));
  rmSync(s.hold);
  const done = s.call(['wait-operator', '--wait', token]);
  assert.equal(done.status, 0, done.stdout + done.stderr);
  assert.match(done.stdout, /#7 \| 진행중/);
  assert.match(s.git('log', '-1', '--format=%s', 'h1/issue-7'), /이슈 7/);
});

test('stop-operator는 원격에서 멈추고, 닿지 못하면 멈췄다고 하지 않는다', async () => {
  const s = setup();
  writeFileSync(s.hold, '');
  const first = s.call(['run-operator', '--issues', '7'], { HARNESS_BG_WAIT_MS: '1000' });
  await until('도는 기록', () => existsSync(`${s.run}/handoffs/h1/workers.jsonl`));
  writeFileSync(s.down, '');
  const failed = s.call(['stop-operator', '--handoff', 'h1']);
  assert.equal(failed.status, 2, failed.stdout + failed.stderr);
  assert.match(failed.stdout, /닿지 못했습니다/);
  assert.ok(!existsSync(`${s.run}/handoffs/h1/stopped.json`));
  rmSync(s.down);
  const stopped = s.call(['stop-operator', '--handoff', 'h1']);
  assert.equal(stopped.status, 3, stopped.stdout + stopped.stderr);
  assert.ok(existsSync(`${s.run}/handoffs/h1/stopped.json`));
  assert.equal(s.call(['wait-operator', '--wait', waitToken(first)]).status, 3);
  assert.equal(s.git('for-each-ref', '--format=%(refname:short)', 'refs/heads/h1', 'refs/heads/integration'), '');
  assert.equal(json(`${s.run}/handoffs/h1/remote.json`).state, 'done');
});

test('의존 칸을 읽지 못하면 번호를 쓰지 않고 멈추며, 쓰지 않은 시작 지점은 알린다', () => {
  const s = setup();
  s.turn(false);
  for (const text of ['- #6', '6번이 끝난 뒤', '']) {
    const r = s.call(['run-operator', '--issues', '7'], { FAKE_BODY: `## 의존하는 이슈\n${text}\n\n## 참고 자료 위치\n없음` });
    assert.equal(r.status, 2, r.stdout + r.stderr);
    assert.match(r.stdout, /^오류: 이슈 #7의 "의존하는 이슈" 칸을 읽을 수 없습니다/);
    assert.ok(!existsSync(`${s.run}/handoffs/h1`));
  }
  assert.equal(s.call(['run-operator', '--issues', '7'], { FAKE_BODY: '## 의존하는 이슈\n없음' }).status, 0);
  const r = s.call(['run-operator', '--issues', '8', '--base', 'h1'], { FAKE_BODY: '## 의존하는 이슈\n없음' });
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.match(r.stderr, /알림: 시작 지점 h1을 쓰지 않음/);
  assert.deepEqual([json(`${s.run}/handoffs/h2/dispatch.json`).base, json(`${s.run}/handoffs/h2/dispatch.json`).baseRequested], [null, 'h1']);
});

test('원격으로 보낼 수 없으면 이 PC에서 대신 돌지 않고 이유를 말하며, 번호도 쓰지 않는다', () => {
  const s = setup();
  const refused = (r, why) => {
    assert.equal(r.status, 2, r.stdout + r.stderr);
    assert.match(r.stdout, why);
    assert.ok(!existsSync(`${s.run}/handoffs/h1`) && !existsSync(s.seen));
  };
  refused(s.call(['run-operator', '--issues', '7', '--handoff', 'h1']), /--handoff/);
  refused(s.call(['run-operator', '--issues', 'x']), /인자 오류: --issues/);
  refused(s.call(['run-operator', '--issues', '7', '--base', 'h9']), /h9 폴더가 없습니다/);
  writeFileSync(s.down, '');
  refused(s.call(['run-operator', '--issues', '7']), /작업실.*닿지 못했습니다/);
  rmSync(s.down);
  rmSync(`${s.root}/token.bin`);
  refused(s.call(['run-operator', '--issues', '7']), /claude setup-token/);
  writeFileSync(`${s.root}/remote.json`, '{');
  refused(s.call(['run-operator', '--issues', '7']), /설정을 읽을 수 없습니다/);
});

test('고른 모델이 다른 컴퓨터로 함께 가고, 꺼진 회사의 키는 가지 않는다. 지우면 그쪽에서도 지워진다', () => {
  const s = setup();
  const pick = { operator: 'claude-opus-5-6', workers: { claude: { 모두: 'claude-haiku-5-5' }, muse: { 모두: 'meta/muse-spark-1.3' } } };
  writeFileSync(`${s.run}/models.local.json`, JSON.stringify(pick));
  const env = { HARNESS_OPERATOR_MODEL: '' };
  const modelOf = () => { const { argv } = json(s.seen); return argv[argv.indexOf('--model') + 1]; };
  const r = s.call(['run-operator', '--issues', '7'], env);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(modelOf(), 'claude-opus-5-6');
  assert.deepEqual(json(`${remoteRun(s)}/models.local.json`), pick);
  assert.deepEqual([json(s.seen).env.META_API_KEY, json(s.seen).env.GEMINI_API_KEY], ['meta', null]);
  assert.doesNotMatch(r.stderr, /opencode/);

  writeFileSync(`${s.run}/models.local.json`, '{ broken');
  const bad = s.call(['run-operator', '--issues', '8'], env);
  assert.equal(bad.status, 2, bad.stdout + bad.stderr);
  assert.match(bad.stdout, /models\.local\.json/);

  rmSync(`${s.run}/models.local.json`);
  assert.equal(s.call(['run-operator', '--issues', '8'], env).status, 0);
  assert.equal(modelOf(), 'sonnet');
  assert.ok(!existsSync(`${remoteRun(s)}/models.local.json`));
});
