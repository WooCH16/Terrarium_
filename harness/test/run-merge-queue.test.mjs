// 코디네이터가 부르는 머지 큐 진입점(harness/operator/run-merge-queue.mjs)과 훅 허용 모양(결정 8-49).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { main } from '../operator/run-merge-queue.mjs';
import { decide } from '../policy.mjs';

const CONFIG = { harnessDir: 'C:/src/h', targetProject: 'C:/run/memo', designatedRepo: 'owner/harness-issues', targetRepo: 'owner/app', targetRemote: 'https://github.com/owner/app.git' };

// pr: view 결과를 덮어쓰는 칸. checks: 확인할 때마다 하나씩 꺼낸다(마지막 것은 계속).
function setup(t, { config = CONFIG, pr = {}, checks = [[{ name: 'ci', bucket: 'pass' }]], defaultBranch = 'develop' } = {}) {
  const run = mkdtempSync(join(tmpdir(), 'mq-'));
  t.after(() => rmSync(run, { recursive: true, force: true }));
  writeFileSync(join(run, 'harness.json'), JSON.stringify(config));
  const calls = [];
  const out = [];
  const errs = [];
  const queue = [...checks];
  let clock = 0;
  const exec = (cmd, args) => {
    const line = `${cmd} ${args.join(' ')}`;
    calls.push(line);
    const ok = (stdout) => ({ status: 0, stdout, stderr: '' });
    if (line.startsWith('gh repo view')) return ok(`${defaultBranch}\n`);
    if (line.startsWith('gh api repos/owner/app/compare/')) return ok('0\n');
    if (line.startsWith('gh pr view')) return ok(JSON.stringify({ state: 'OPEN', baseRefName: 'dev', headRefName: 'feature/x', headRefOid: 'abc', isDraft: false, isCrossRepository: false, mergeable: 'MERGEABLE', mergeStateStatus: 'CLEAN', ...pr }));
    if (line.startsWith('gh pr checks')) { const next = queue.length > 1 ? queue.shift() : queue[0]; return ok(JSON.stringify(next)); }
    return ok('');
  };
  const deps = { run: exec, now: () => clock, sleep: async (ms) => { clock += ms; }, write: (l) => out.push(l), writeErr: (l) => errs.push(l) };
  return { calls, out, errs, go: (argv) => main(argv, { HARNESS_RUN_DIR: run }, deps), merged: () => calls.filter((c) => c.startsWith('gh pr merge')) };
}

test('대상 저장소는 harness.json에서만 읽고, 적은 PR만 병합하며 브랜치는 지우지 않는다', async (t) => {
  const s = setup(t);
  assert.equal(await s.go(['--base', 'dev', '--prs', '3,5']), 0);
  assert.deepEqual(s.merged(), ['gh pr merge 3 --merge --match-head-commit abc --repo owner/app', 'gh pr merge 5 --merge --match-head-commit abc --repo owner/app']);
  assert.ok(!s.calls.some((c) => c.startsWith('gh pr list') || c.startsWith('git ') || c.includes('DELETE')));
  assert.deepEqual(JSON.parse(s.out.at(-1)), { repo: 'owner/app', base: 'dev', merged: [3, 5], dropped: [] });
});

test('main, 기본 브랜치, 하네스 브랜치로는 병합하지 않는다', async (t) => {
  for (const base of ['main', 'master', 'develop', 'integration/h1', 'h1/issue-2', 'train/20261204-1']) {
    const s = setup(t);
    assert.equal(await s.go(['--base', base, '--prs', '3']), 2, base);
    assert.deepEqual(s.merged(), [], base);
  }
});

test('--base와 --prs가 모두 있어야 하고 다른 인자(--repo 포함)는 받지 않는다', async (t) => {
  for (const argv of [[], ['--base', 'dev'], ['--prs', '3'], ['--base', 'dev', '--prs', 'x'], ['--base', 'dev', '--prs', '3', '--repo', 'a/b'], ['--base', 'dev', '--base', 'dev2']]) {
    const s = setup(t);
    assert.equal(await s.go(argv), 2, argv.join(' '));
    assert.equal(s.calls.length, 0, argv.join(' '));
  }
});

test('대상 원격이 없으면 종료 코드 4로 아무것도 하지 않는다', async (t) => {
  const s = setup(t, { config: { harnessDir: 'C:/src/h', targetProject: 'C:/run/memo', designatedRepo: 'owner/harness-issues' } });
  assert.equal(await s.go(['--base', 'dev', '--prs', '3']), 4);
  assert.equal(s.calls.length, 0);
});

test('포크에서 온 PR은 병합하지 않는다', async (t) => {
  const s = setup(t, { pr: { isCrossRepository: true } });
  assert.equal(await s.go(['--base', 'dev', '--prs', '3']), 1);
  assert.deepEqual(s.merged(), []);
});

test('검사가 하나도 없으면 병합하지 않는다', async (t) => {
  const s = setup(t, { checks: [[]] });
  assert.equal(await s.go(['--base', 'dev', '--prs', '3']), 1);
  assert.deepEqual(s.merged(), []);
});

test('늦게 등록된 검사가 실패하면 병합하지 않는다(검사 목록이 두 번 같을 때만 통과로 본다)', async (t) => {
  const s = setup(t, { checks: [[{ name: 'lint', bucket: 'pass' }], [{ name: 'lint', bucket: 'pass' }, { name: 'test', bucket: 'fail' }]] });
  assert.equal(await s.go(['--base', 'dev', '--prs', '3']), 1);
  assert.deepEqual(s.merged(), []);
});

const run = 'C:/run';
const hook = { ...CONFIG, issuesClone: `${run}/issues`, runDir: run };
const bash = (command, config = hook) => decide({ tool_name: 'Bash', tool_input: { command }, cwd: run }, config, { visibility: () => 'PRIVATE', readFile: () => { throw new Error('none'); }, realpath: (p) => p });
const Q = `node ${CONFIG.harnessDir}/operator/run-merge-queue.mjs`;

test('훅: 코디네이터는 정해진 모양으로만 큐를 부른다', () => {
  for (const args of ['--base dev --prs 3', '--prs 3,5,8 --base release/next']) assert.equal(bash(`${Q} ${args}`).allow, true, args);
  for (const args of ['--base main --prs 3', '--base origin/master --prs 3', '--base integration/h1 --prs 3', '--base h1/issue-1 --prs 3', '--base a..b --prs 3', '--base dev', '--prs 3', '--base dev --prs 0', '--base dev --prs 3 --repo a/b', '--base dev --prs 3 && git push']) {
    assert.equal(bash(`${Q} ${args}`).allow, false, args);
  }
});

test('훅: 오퍼레이터 세션은 큐를 부르지 못한다', () => {
  for (const role of ['operator-work', 'operator-research', 'operator-reflect']) {
    assert.equal(bash(`${Q} --base dev --prs 3`, { ...hook, role, handoff: 'h1', issue: 4 }).allow, false, role);
  }
});
