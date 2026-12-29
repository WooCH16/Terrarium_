// 개발용 검증 스킬(.claude/skills/verify-change/verify.mjs): 바뀐 파일로 돌릴 검증을 고르고, 차례로 돌리고, 결과를 한 표로 낸다. 진짜 검증은 돌리지 않는다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { planFor, runPlan, parse } from '../../.claude/skills/verify-change/verify.mjs';

const ids = (changed, options) => planFor(changed, { base: 'origin/x', hasExe: true, ...options }).steps.map((s) => s.id);

test('바뀐 자리마다 돌릴 검증과 차례', () => {
  for (const [changed, want] of [
    [['README.md'], ['check']],
    [['docs/app-screen.md'], ['check', 'harness']],
    [['harness/coordinator/AGENT.md'], ['check', 'harness']],
    [['rust/src/port/cmd/push_branch.rs'], ['check', 'native', 'cargo', 'harness']],
    [['rust/src/app/ui.rs'], ['check', 'cargo', 'window']],
    [['rust/shell/src/main.rs'], ['check', 'window']],
    [['rust/shell/test/smoke.mjs'], ['check', 'window']],
    [['app/tower/js/live.js'], ['check', 'harness', 'window']],
    [['app/package.json'], ['check', 'harness', 'window']],
    [['app/test/tower.test.mjs'], ['check', 'harness']],
    [['rust/tests/golden.rs'], ['check', 'cargo']],
    [['rust/Cargo.lock'], ['check', 'native', 'cargo', 'licenses', 'harness', 'window']],
    [['rust/shell/Cargo.lock'], ['check', 'licenses', 'window']],
    [['.claude/skills/ci-batch-flow/pr-merge.mjs'], ['check', 'harness']],
    [['.claude/skills/release/SKILL.md'], ['check', 'harness']],
    [['rust/src/app/ui.rs', 'harness/coordinator/AGENT.md'], ['check', 'cargo', 'harness', 'window']],
    [[], []],
  ]) assert.deepEqual(ids(changed), want, changed.join(', '));
});

test('Rust가 바뀌면 하네스 시험은 고르지 않고 빠른 것 전부, 아니면 바뀐 부분만. 느린 시험은 넣지 않는다', () => {
  const harness = (changed) => planFor(changed, { base: 'origin/x', hasExe: true }).steps.find((s) => s.id === 'harness').args.join(' ');
  assert.equal(harness(['rust/src/policy.rs']), 'scripts/test.mjs --fast');
  assert.equal(harness(['harness/worker/AGENT.md']), 'scripts/test.mjs --changed origin/x --fast');
  for (const path of ['rust/src/policy.rs', 'harness/setup.mjs', 'app/tower/x.js']) for (const s of planFor([path], { base: 'b', hasExe: true }).steps) assert.doesNotMatch(s.args.join(' '), /--slow|parity/);
});

test('실행 파일이 없으면 하네스 시험 전에 만들고, --no-window면 창 시험을 뺀 것을 알린다', () => {
  assert.deepEqual(ids(['harness/setup.mjs'], { hasExe: false }), ['check', 'native', 'harness']);
  const plan = planFor(['rust/src/app/ui.rs'], { base: 'b', hasExe: true, window: false });
  assert.deepEqual(plan.steps.map((s) => s.id), ['check', 'cargo']);
  assert.match(plan.skipped.join('\n'), /창 시험/);
});

test('실패해도 나머지를 돌리지만, 실행 파일을 못 만들면 옛 실행 파일로 하네스 시험을 하지 않는다', () => {
  const ran = [];
  const run = (fails) => { ran.length = 0; return runPlan(planFor(['rust/src/policy.rs'], { base: 'b', hasExe: true }), { exec: (s) => { ran.push(s.id); return { status: fails.includes(s.id) ? 1 : 0, log: 'x.log', tail: '끝줄' }; }, log: () => {}, now: () => 0 }); };
  assert.deepEqual([run([]), [...ran]], [0, ['check', 'native', 'cargo', 'harness']]);
  assert.deepEqual([run(['check']), [...ran]], [1, ['check', 'native', 'cargo', 'harness']]);
  assert.deepEqual([run(['native']), [...ran]], [1, ['check', 'native', 'cargo']]);
});

test('인자', () => {
  assert.deepEqual(parse([]), { base: 'origin/WooCH16/beta', plan: false, window: true });
  assert.deepEqual(parse(['--base', 'abc123', '--plan', '--no-window']), { base: 'abc123', plan: true, window: false });
  for (const bad of [['--base'], ['--base', '--plan'], ['--slow'], ['x']]) assert.equal(parse(bad), null, bad.join(' '));
});

test('무엇을 돌릴지는 이 스크립트에만 적는다: 다른 개발 스킬은 가리키기만 한다', () => {
  for (const name of ['ci-batch-flow', 'issue-flow', 'verify-change']) {
    const text = readFileSync(new URL(`../../.claude/skills/${name}/SKILL.md`, import.meta.url), 'utf8');
    assert.ok(text.includes('.claude/skills/verify-change/verify.mjs'), name);
    assert.doesNotMatch(text, /`rust\/src\/app\/`, `app\/tower\/`/, `${name}: 창 시험을 돌릴 자리를 옮겨 적지 않는다`);
  }
});
