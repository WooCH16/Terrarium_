// 한 실행 폴더에서 하달 여럿이 끝까지 겹쳐 돈다(docs/plans/plan-parallel-handoffs.md). 진짜 git 저장소 하나, 가짜 세션.
import { nativeTest as test } from './helpers/native-exe.mjs';
import assert from 'node:assert/strict';
import { existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { json, setup, until, waitToken } from './helpers/remote.mjs';

// 이슈 7, 8, 9를 하나씩 겹쳐 하달하고, 8은 멈추고, 나머지는 끝까지 받는다
async function threeAtOnce(serverless) {
  const s = setup({ serverless });
  writeFileSync(`${s.run}/handoffs/no-report.json`, JSON.stringify({ 5: 1, 9: 1 }));
  for (const n of [7, 8, 9]) writeFileSync(`${s.hold}-${n}`, '');
  const [a, b, c] = await Promise.all([7, 8, 9].map((n) => s.start(['run-operator', '--issues', String(n)], { HARNESS_BG_WAIT_MS: '1000' })));
  assert.deepEqual([a.status, b.status, c.status], [8, 8, 8], a.stdout + b.stdout + c.stdout);
  const names = ['h1', 'h2', 'h3'];
  await until('셋 다 도는 기록', () => names.every((h) => existsSync(`${s.run}/handoffs/${h}/workers.jsonl`)));
  const of = (n) => names.find((h) => json(`${s.run}/handoffs/${h}/remote.json`).issues[0] === String(n));
  assert.equal(new Set([7, 8, 9].map(of)).size, 3);
  const stopped = await s.start(['stop-operator', '--handoff', of(8)]);
  assert.equal(stopped.status, 3, stopped.stdout + stopped.stderr);
  for (const n of [7, 9]) rmSync(`${s.hold}-${n}`);
  const ends = await Promise.all([a, b, c].map((r) => s.start(['wait-operator', '--wait', waitToken(r)])));
  assert.deepEqual(ends.map((r) => r.status), [0, 3, 0], JSON.stringify(ends));
  for (const n of [7, 9]) assert.match(s.git('log', '-1', '--format=%s', `${of(n)}/issue-${n}`), new RegExp(`이슈 ${n}`));
  assert.equal(s.git('for-each-ref', '--format=%(refname:short)', `refs/heads/${of(8)}`), '');
  // 결과 없음 횟수: 겹쳐 끝나도 서로 지우지 않고, 하달하지 않은 이슈는 그대로다
  const counts = json(`${s.run}/handoffs/no-report.json`);
  assert.deepEqual([counts['5'], counts['7'], counts['9']], [1, 1, 2]);
}

for (const serverless of [false, true]) test(`원격에서 하달 셋이 동시에 돌고, 하나를 멈춰도 나머지는 끝까지 간다(${serverless ? '서버 없이' : '서버로'})`, () => threeAtOnce(serverless));

test('이 PC에서 하달 둘이 저장소 하나에서 워커 작업 폴더까지 만들며 동시에 돈다', async () => {
  const s = setup();
  s.turn(false);
  writeFileSync(`${s.run}/handoffs/no-report.json`, JSON.stringify({ 5: 1 }));
  for (const n of [7, 8]) writeFileSync(`${s.hold}-${n}`, '');
  const both = [7, 8].map((n) => s.start(['run-operator', '--issues', String(n)], { FAKE_WORKER: '1', HARNESS_WORKER_PASS_ENV: 'FAKE_SEEN' }));
  await until('둘 다 도는 기록', () => ['h1', 'h2'].every((h) => existsSync(`${s.run}/handoffs/${h}/workers.jsonl`) && /"end"/.test(readFileSync(`${s.run}/handoffs/${h}/workers.jsonl`, 'utf8'))), 40000, both);
  for (const n of [7, 8]) rmSync(`${s.hold}-${n}`);
  for (const r of await Promise.all(both)) assert.equal(r.status, 0, r.stdout + r.stderr);
  const subjects = s.git('for-each-ref', '--format=%(subject)', 'refs/heads/h1', 'refs/heads/h2').split('\n').sort();
  assert.deepEqual(subjects, ['이슈 7', '이슈 8']);
  assert.deepEqual(json(`${s.run}/handoffs/no-report.json`), { 5: 1, 7: 1, 8: 1 });
  s.git('fsck', '--no-dangling');
});

test('앱이 바뀌었는데 옛 버전의 하달이 돌고 있으면 새 하달을 시작하지 않는다', async () => {
  const s = setup();
  writeFileSync(s.hold, '');
  const first = s.call(['run-operator', '--issues', '7'], { HARNESS_BG_WAIT_MS: '1000' });
  await until('도는 기록', () => existsSync(`${s.run}/handoffs/h1/workers.jsonl`));
  writeFileSync(`${json(`${s.run}/harness.json`).harnessDir}/new.txt`, '새 버전');
  const r = s.call(['run-operator', '--issues', '8']);
  assert.equal(r.status, 2, r.stdout + r.stderr);
  assert.match(r.stdout, /원격에서 h1가 옛 버전으로 아직 돌고 있습니다/);
  assert.ok(!existsSync(`${s.run}/handoffs/h2`), '번호를 쓰지 않는다');
  rmSync(s.hold);
  assert.equal(s.call(['wait-operator', '--wait', waitToken(first)]).status, 0);
  assert.equal(s.call(['run-operator', '--issues', '8']).status, 0);
});

test('기다리던 하달이 먼저 실패하면 시간을 다 쓰지 않고 그 하달의 말을 보인다', async () => {
  const s = setup();
  s.turn(false);
  writeFileSync(`${s.root}/gh.mjs`, "console.error('가짜 gh가 죽음'); process.exit(1);");
  const one = s.start(['run-operator', '--issues', '7']);
  const t0 = Date.now();
  await assert.rejects(until('도는 기록', () => false, 40000, [one]), /도는 기록[\s\S]*종료 코드 2[\s\S]*가짜 gh가 죽음/);
  assert.ok(Date.now() - t0 < 30000, '40초를 다 기다리지 않는다');
  // 누구를 기다리는지 주지 않아도, 시간이 다 되면 뒤에서 돌던 하달의 말이 남는다
  await assert.rejects(until('오지 않는 것', () => false, 1), /오지 않는 것[\s\S]*가짜 gh가 죽음/);
});
