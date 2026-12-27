// ci-batch-flow의 PR 올리고 병합하는 스크립트(.claude/skills/ci-batch-flow/pr-merge.mjs). 가짜 git·gh를 쓴다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { prMerge } from '../../.claude/skills/ci-batch-flow/pr-merge.mjs';

const PASS = [{ name: 'check', bucket: 'pass' }, { name: 'harness-unit', bucket: 'pass' }];

// checks: 확인할 때마다 하나씩 꺼내 준다(마지막 것은 계속)
function fake({ branch = 'bundle/x', dirty = '', behind = '0', existing = [], checks = [PASS], fails = [] } = {}) {
  const calls = [];
  const queue = [...checks];
  let clock = 0;
  const run = (cmd, args) => {
    const line = `${cmd} ${args.join(' ')}`;
    calls.push(line);
    const out = (stdout, status = 0) => ({ status, stdout, stderr: status ? 'boom' : '' });
    if (fails.some((f) => line.startsWith(f))) return out('', 1);
    if (line === 'git rev-parse --abbrev-ref HEAD') return out(`${branch}\n`);
    if (line === 'git rev-parse HEAD') return out('abc123\n');
    if (line.startsWith('git status')) return out(dirty);
    if (line.startsWith('git rev-list')) return out(`${behind}\n`);
    if (line.startsWith('gh pr list')) return out(JSON.stringify(existing));
    if (line.startsWith('gh pr create')) return out('https://github.com/o/r/pull/7\n');
    if (line.startsWith('gh pr checks')) {
      const next = queue.length > 1 ? queue.shift() : queue[0];
      return next.length ? out(JSON.stringify(next), next.every((c) => c.bucket === 'pass') ? 0 : 8) : out('', 1);
    }
    return out('');
  };
  return { calls, run, now: () => clock, sleep: async (ms) => { clock += ms; }, log: () => {} };
}
const opts = { base: 'WooCH16/beta', title: '제목', bodyFile: 'body.md' };
const did = (f, prefix) => f.calls.some((c) => c.startsWith(prefix));

test('통과하면 그 커밋만 병합 커밋으로 병합하고 브랜치를 지운다', async () => {
  const f = fake({ checks: [[], [PASS[0], { name: 'harness-unit', bucket: 'pending' }], PASS] });
  const r = await prMerge(opts, f);
  assert.deepEqual(r, { ok: true, number: 7 });
  assert.ok(f.calls.includes('gh pr merge 7 --merge --match-head-commit abc123'));
  for (const c of ['git switch WooCH16/beta', 'git pull --ff-only', 'git branch -d bundle/x', 'git push origin --delete bundle/x']) assert.ok(f.calls.includes(c), c);
});

test('필수 검사가 하나만 보이는 동안은 병합하지 않고 기다린다', async () => {
  const f = fake({ checks: [[PASS[0]]] });
  const r = await prMerge({ ...opts, waitSeconds: 60 }, f);
  assert.equal(r.ok, false);
  assert.match(r.reason, /시간/);
  assert.ok(!did(f, 'gh pr merge'));
});

test('검사가 실패하면 병합하지 않고 브랜치를 남긴다', async () => {
  const f = fake({ checks: [[PASS[0], { name: 'harness-unit', bucket: 'fail' }]] });
  const r = await prMerge(opts, f);
  assert.equal(r.ok, false);
  assert.match(r.reason, /harness-unit/);
  assert.ok(!did(f, 'gh pr merge') && !did(f, 'git branch -d'));
});

test('main 대상, 묶음이 아닌 브랜치, 커밋 안 된 변경, 뒤처진 브랜치는 push 전에 멈춘다', async () => {
  for (const [o, f] of [
    [{ ...opts, base: 'main' }, fake()],
    [opts, fake({ branch: 'WooCH16/beta' })],
    [opts, fake({ dirty: ' M a.js\n' })],
    [opts, fake({ behind: '2' })],
  ]) {
    const r = await prMerge(o, f);
    assert.equal(r.ok, false, r.reason);
    assert.ok(!did(f, 'git push') && !did(f, 'gh pr create'), r.reason);
  }
});

test('이미 열린 PR이 있으면 다시 만들지 않고, 대상이 다르면 멈춘다', async () => {
  const f = fake({ existing: [{ number: 5, baseRefName: 'WooCH16/beta' }] });
  assert.deepEqual(await prMerge(opts, f), { ok: true, number: 5 });
  assert.ok(!did(f, 'gh pr create'));
  const g = fake({ existing: [{ number: 5, baseRefName: 'main' }] });
  assert.equal((await prMerge(opts, g)).ok, false);
  assert.ok(!did(g, 'gh pr merge'));
});

test('push나 병합이 실패하면 그 뒤를 하지 않는다', async () => {
  const f = fake({ fails: ['git push -u'] });
  assert.equal((await prMerge(opts, f)).ok, false);
  assert.ok(!did(f, 'gh pr create'));
  const g = fake({ fails: ['gh pr merge'] });
  assert.equal((await prMerge(opts, g)).ok, false);
  assert.ok(!did(g, 'git branch -d'));
});

test('기다리는 시간이 숫자가 아니면 올리기 전에 멈춘다(끝없이 기다리지 않게)', async () => {
  const f = fake({ checks: [[]] });
  let naps = 0;
  const r = await prMerge({ ...opts, waitSeconds: Number('15m') }, { ...f, sleep: async () => { if (++naps > 100) throw new Error('끝나지 않는다'); } }).catch((e) => ({ ok: null, reason: e.message }));
  assert.equal(r.ok, false);
  assert.match(r.reason, /--wait-seconds/);
  assert.ok(!did(f, 'git push'));
});
