// 이 저장소 개발용 머지 큐(.claude/skills/ci-batch-flow/merge-queue.mjs, 결정 8-49). 가짜 gh를 쓴다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mergeQueue as core } from '../../.claude/skills/ci-batch-flow/merge-queue.mjs';

// 이 저장소의 기본값(직접 돌릴 때와 같다). 옵션을 따로 시험할 때는 o로 덮어쓴다.
const mergeQueue = (o, f) => core({ base: 'WooCH16/beta', deletePrefix: 'bundle/', ...o }, f);

const PASS = [{ name: 'check', bucket: 'pass' }, { name: 'harness-unit', bucket: 'pass' }];
const FAIL = [{ name: 'check', bucket: 'pass' }, { name: 'harness-unit', bucket: 'fail' }];

// prs: { 번호: { state, base, draft, mergeable, mergeState, checks, updateFails, mergeFails } }
function fake(prs, { listed } = {}) {
  const calls = [];
  const heads = {};
  let clock = 0;
  const run = (cmd, args) => {
    const line = `${cmd} ${args.join(' ')}`;
    calls.push(line);
    const out = (stdout, status = 0) => ({ status, stdout, stderr: status ? 'boom' : '' });
    const num = Number(args[2]);
    const pr = prs[num];
    if (line.startsWith('gh pr list')) return out(JSON.stringify((listed ?? Object.keys(prs).map(Number)).map((n) => ({ number: n, isDraft: !!prs[n]?.draft }))));
    if (line.startsWith('gh pr view')) {
      if (!pr) return out('', 1);
      heads[num] ??= `sha${num}a`;
      return out(JSON.stringify({ state: pr.state ?? 'OPEN', baseRefName: pr.base ?? 'WooCH16/beta', headRefName: `bundle/p${num}`, headRefOid: heads[num], isDraft: !!pr.draft, mergeable: pr.mergeable ?? 'MERGEABLE', mergeStateStatus: pr.mergeState ?? 'CLEAN' }));
    }
    if (line.startsWith('gh pr update-branch')) {
      if (pr.updateFails) return out('', 1);
      heads[num] = `sha${num}b`;
      return out('');
    }
    if (line.startsWith('gh pr checks')) { const c = pr.checks ?? PASS; return out(JSON.stringify(c), c.every((x) => x.bucket === 'pass') ? 0 : 8); }
    if (line.startsWith('gh pr merge')) return pr.mergeFails ? out('', 1) : out('');
    if (line.startsWith('gh api repos/') && line.includes('/compare/')) {
      const n = Number(Object.keys(heads).find((k) => line.includes(`...${heads[k]} `)));
      return prs[n]?.compareFails ? out('', 1) : out(`${heads[n]?.endsWith('a') ? prs[n]?.behindBy ?? 0 : 0}\n`);
    }
    return out('');
  };
  return { calls, run, now: () => clock, sleep: async (ms) => { clock += ms; }, log: () => {} };
}
const did = (f, prefix) => f.calls.some((c) => c.startsWith(prefix));
const mergedLines = (f) => f.calls.filter((c) => c.startsWith('gh pr merge'));

test('줄 선 순서대로 하나씩 병합하고 병합한 PR의 원격 브랜치를 지운다', async () => {
  const f = fake({ 3: {}, 5: {} });
  const r = await mergeQueue({ prs: [3, 5] }, f);
  assert.deepEqual(r.merged, [3, 5]);
  assert.deepEqual(r.dropped, []);
  assert.equal(r.ok, true);
  assert.deepEqual(mergedLines(f), ['gh pr merge 3 --merge --match-head-commit sha3a', 'gh pr merge 5 --merge --match-head-commit sha5a']);
  assert.ok(f.calls.includes('git push origin --delete bundle/p3') && f.calls.includes('git push origin --delete bundle/p5'));
});

test('번호를 주지 않으면 beta 대상 열린 PR을 번호 순으로 줄 세우고 초안은 뺀다', async () => {
  const f = fake({ 9: {}, 4: {}, 6: { draft: true } }, { listed: [9, 6, 4] });
  const r = await mergeQueue({}, f);
  assert.deepEqual(r.merged, [4, 9]);
  assert.ok(did(f, 'gh pr list --base WooCH16/beta'));
});

test('beta보다 뒤처진 PR은 최신에 맞추고, 맞춘 뒤의 커밋만 병합한다', async () => {
  const f = fake({ 3: { mergeState: 'BEHIND' } });
  const r = await mergeQueue({ prs: [3] }, f);
  assert.deepEqual(r.merged, [3]);
  assert.ok(f.calls.includes('gh pr update-branch 3'));
  assert.deepEqual(mergedLines(f), ['gh pr merge 3 --merge --match-head-commit sha3b']);
});

test('검사가 실패하거나 충돌이 나면 그 PR만 줄에서 빼고 다음으로 간다', async () => {
  const f = fake({ 3: { checks: FAIL }, 4: { mergeable: 'CONFLICTING' }, 5: {} });
  const r = await mergeQueue({ prs: [3, 4, 5] }, f);
  assert.deepEqual(r.merged, [5]);
  assert.deepEqual(r.dropped.map((d) => d.number), [3, 4]);
  assert.match(r.dropped[0].reason, /harness-unit/);
  assert.match(r.dropped[1].reason, /충돌/);
  assert.equal(r.ok, false);
  assert.ok(!mergedLines(f).some((c) => c.startsWith('gh pr merge 3') || c.startsWith('gh pr merge 4')));
});

test('맞추기나 병합이 실패해도 그 PR만 빼고 계속한다', async () => {
  const f = fake({ 3: { mergeState: 'BEHIND', updateFails: true }, 4: { mergeFails: true }, 5: {} });
  const r = await mergeQueue({ prs: [3, 4, 5] }, f);
  assert.deepEqual(r.merged, [5]);
  assert.deepEqual(r.dropped.map((d) => d.number), [3, 4]);
});

test('main 대상 큐, 대상이 다른 PR, 닫힌 PR, 초안은 병합하지 않는다', async () => {
  const g = fake({ 1: {} });
  const bad = await mergeQueue({ base: 'main', prs: [1] }, g);
  assert.equal(bad.ok, false);
  assert.ok(!did(g, 'gh pr merge'));
  const f = fake({ 2: { base: 'main' }, 3: { state: 'MERGED' }, 4: { draft: true }, 5: {} });
  const r = await mergeQueue({ prs: [2, 3, 4, 5] }, f);
  assert.deepEqual(r.merged, [5]);
  assert.deepEqual(r.dropped.map((d) => d.number), [2, 3, 4]);
});

test('필수 검사가 끝나지 않으면 시간 초과로 그 PR을 뺀다', async () => {
  const f = fake({ 3: { checks: [PASS[0]] } });
  const r = await mergeQueue({ prs: [3], waitSeconds: 60 }, f);
  assert.deepEqual(r.merged, []);
  assert.match(r.dropped[0].reason, /시간/);
  assert.ok(!did(f, 'gh pr merge'));
});

test('--repo를 주면 모든 gh 호출이 그 저장소를 가리키고 브랜치는 gh api로 지운다(작업 폴더의 git을 쓰지 않는다)', async () => {
  const f = fake({ 3: {} });
  const r = await core({ base: 'WooCH16/beta', repo: 'o/r', prs: [3], deletePrefix: 'bundle/' }, f);
  assert.deepEqual(r.merged, [3]);
  const ghCalls = f.calls.filter((c) => c.startsWith('gh ') && !c.startsWith('gh api'));
  assert.ok(ghCalls.length > 0 && ghCalls.every((c) => c.endsWith('--repo o/r')), ghCalls.join('\n'));
  assert.ok(f.calls.includes('gh api -X DELETE repos/o/r/git/refs/heads/bundle/p3 --silent'));
  assert.ok(!did(f, 'git '));
});

test('지울 접두어를 주지 않았거나 맞지 않으면 원격 브랜치를 지우지 않는다', async () => {
  const none = fake({ 3: {} });
  assert.deepEqual((await core({ base: 'WooCH16/beta', prs: [3] }, none)).merged, [3]);
  assert.ok(!did(none, 'git push') && !did(none, 'gh api -X DELETE'));
  const other = fake({ 3: {} });
  await core({ base: 'WooCH16/beta', prs: [3], deletePrefix: 'release/' }, other);
  assert.ok(!did(other, 'git push') && !did(other, 'gh api -X DELETE'));
});

test('--base가 없거나 모양이 틀리거나 --repo·--delete-prefix 모양이 틀리면 아무것도 하지 않는다', async () => {
  for (const o of [{}, { base: '-x' }, { base: 'a b' }, { base: 'dev', repo: 'no-slash' }, { base: 'dev', deletePrefix: '../' }, { base: 'origin/main' }]) {
    const f = fake({ 1: {} });
    const r = await core({ prs: [1], ...o }, f);
    assert.equal(r.ok, false, JSON.stringify(o));
    assert.equal(f.calls.length, 0, JSON.stringify(o));
  }
});

test('GitHub가 BEHIND라고 알려 주지 않아도(보호 규칙 없는 브랜치) 비교로 뒤처짐을 알아내 최신에 맞춘다', async () => {
  const f = fake({ 3: { behindBy: 2 } }); // mergeStateStatus는 CLEAN
  const r = await mergeQueue({ prs: [3] }, f);
  assert.deepEqual(r.merged, [3]);
  assert.ok(f.calls.includes('gh pr update-branch 3'));
  assert.ok(did(f, 'gh api repos/{owner}/{repo}/compare/WooCH16/beta...sha3a'));
  assert.deepEqual(mergedLines(f), ['gh pr merge 3 --merge --match-head-commit sha3b']);
});

test('뒤처졌는지 확인하지 못하면 병합하지 않는다', async () => {
  const f = fake({ 3: { compareFails: true } });
  const r = await mergeQueue({ prs: [3] }, f);
  assert.deepEqual(r.merged, []);
  assert.deepEqual(mergedLines(f), []);
});

test('한 PR에서 예외가 나도 앞서 병합한 목록은 남고 그 PR만 뺀다', async () => {
  const f = fake({ 3: {}, 5: {}, 7: {} });
  const inner = f.run;
  f.run = (cmd, args) => (`${cmd} ${args.join(' ')}`.startsWith('gh pr checks 5') ? { status: 1, stdout: 'not json', stderr: '' } : inner(cmd, args));
  const r = await mergeQueue({ prs: [3, 5, 7] }, f);
  assert.deepEqual(r.merged, [3, 7]);
  assert.deepEqual(r.dropped.map((d) => d.number), [5]);
});

test('열린 PR이 한도를 넘으면 경고만 하고 계속한다', async () => {
  const lines = [];
  const f = fake({ 1: {}, 2: {}, 3: {} });
  f.log = (l) => lines.push(l);
  const r = await mergeQueue({ prs: [1, 2, 3], maxOpen: 2 }, f);
  assert.deepEqual(r.merged, [1, 2, 3]);
  assert.ok(lines.some((l) => /묶/.test(l)));
});

test('기다리는 시간이 숫자가 아니면 시작하지 않는다(끝없이 기다리지 않게)', async () => {
  const f = fake({ 3: { checks: [] } });
  let naps = 0;
  const r = await mergeQueue({ prs: [3], waitSeconds: Number('15m') }, { ...f, sleep: async () => { if (++naps > 100) throw new Error('끝나지 않는다'); } });
  assert.equal(r.ok, false);
  assert.match(r.dropped[0].reason, /--wait-seconds/);
  assert.equal(f.calls.length, 0);
});
