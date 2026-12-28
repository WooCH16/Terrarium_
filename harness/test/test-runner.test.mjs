// 이슈 #27: 시험 실행 스크립트(scripts/test.mjs)의 빠른·느린 나누기와 진짜 CLI 덫.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { SLOW, pick, parseArgs, choose } from '../../scripts/test.mjs';
import { PORTED_TESTS } from '../../scripts/parity/ported.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const files = readdirSync(here).filter((f) => f.endsWith('.test.mjs')).sort();

test('#27: SLOW 목록의 파일은 모두 있고, 빠른·느린 묶음은 겹치지 않으며 합치면 전체다', () => {
  for (const f of SLOW) assert.ok(files.includes(f), f);
  const fast = pick('fast', files);
  const slow = pick('slow', files);
  assert.equal(fast.filter((f) => slow.includes(f)).length, 0);
  assert.deepEqual([...fast, ...slow].sort(), files);
  assert.ok(fast.includes('test-runner.test.mjs'));
});

test('#27: 덫은 진짜 CLI 대신 불리면 종료 코드 97로 끝나고 기록을 남긴다', () => {
  const r = spawnSync(process.execPath, [join(here, 'helpers', 'cli-trap.mjs'), '-p', 'x'], { encoding: 'utf8', env: { ...process.env, HARNESS_CLI_TRAP_LOG: '' } });
  assert.equal(r.status, 97);
  assert.match(r.stderr, /시험 덫/);
});

// 결정 8-49: 로컬에서는 느린 시험을 돌리지 않는다. 바뀐 부분만 고를 때도 --fast로 뺄 수 있어야 한다.
test('--changed에 --fast를 같이 주면 받고, --slow를 같이 주면 거절한다', () => {
  assert.deepEqual(parseArgs(['--changed', 'main', '--fast']), { mode: 'fast', base: 'main' });
  assert.deepEqual(parseArgs(['--changed', 'main']), { mode: 'all', base: 'main' });
  for (const bad of [['--changed', 'main', '--slow'], ['--changed'], ['--changed', '--fast'], ['--fast', '--slow'], ['--nope']]) assert.equal(parseArgs(bad), null, bad.join(' '));
});

test('--changed --fast는 고른 것에서도 전체일 때도 느린 시험을 뺀다', () => {
  const some = { all: false, tests: ['operator-merge.test.mjs', 'test-runner.test.mjs'] };
  assert.deepEqual(choose(files, 'fast', some), ['test-runner.test.mjs']);
  assert.deepEqual(choose(files, 'fast', { all: true }), pick('fast', files));
  assert.deepEqual(choose(files, 'all', some), ['operator-merge.test.mjs', 'test-runner.test.mjs']);
  assert.deepEqual(choose(files, 'all', { all: true }), files);
});

test('--skip-ported는 명령 시험이 Rust로 돌리는 파일만 빼고, 둘을 합치면 전체다', () => {
  assert.deepEqual(parseArgs(['--fast', '--skip-ported']), { mode: 'fast', base: null, skipPorted: true });
  assert.equal(parseArgs(['--changed', 'main', '--skip-ported']), null, '바뀐 것만 고를 때는 명령 시험을 돌리지 않으므로 빼지 않는다');
  for (const f of PORTED_TESTS) assert.ok(files.includes(f), f);
  const left = ['fast', 'slow'].flatMap((m) => pick(m, files, { skipPorted: true }));
  assert.deepEqual([...left, ...PORTED_TESTS].sort(), files);
});

test('CI: 뺀 시험은 명령 시험이 실행 파일과 함께 돌리고, 실행 파일이 없으면 건너뛰지 않고 실패한다', () => {
  const ci = readFileSync(join(here, '..', '..', '.github', 'workflows', 'ci.yml'), 'utf8').replace(/\r\n/g, '\n');
  assert.match(ci, /part: \[.*commands-1, commands-2.*harness-fast, harness-slow\]/);
  assert.match(ci, /TERRARIUM_REQUIRE_EXE: 1/);
  const step = ci.slice(ci.indexOf('name: Build the harness exe'), ci.indexOf('name: Parity ('));
  assert.match(step, /harness-/);
  assert.match(step, /commands-/);
  for (const helper of ['native-exe.mjs', 'rust-commands.mjs']) {
    const r = spawnSync(process.execPath, ['--input-type=module', '-e', `const m = await import(${JSON.stringify(new URL(`helpers/${helper}`, import.meta.url).href)}); console.log(m.skipNoNative ?? m.skipNoRustCmd);`], { encoding: 'utf8', env: { ...process.env, TERRARIUM_REQUIRE_EXE: '1' } });
    assert.equal(r.stdout.trim(), 'false', helper);
  }
});

test('CI: 진짜 Pi와 js-yaml이 필요한 시험은 고정한 버전을 설치해 돌리고, 없으면 건너뛰지 않고 실패한다', () => {
  const root = join(here, '..', '..');
  const ci = readFileSync(join(root, '.github', 'workflows', 'ci.yml'), 'utf8').replace(/\r\n/g, '\n');
  const step = ci.slice(ci.indexOf('name: Install Pi and js-yaml'), ci.indexOf('name: Harness tests with the exe'));
  assert.match(step, /if: matrix\.part == 'harness-fast'/);
  assert.match(step, /npm ci --ignore-scripts .*--prefix \.github\/ci-tools/);
  assert.match(step, /npm ci --ignore-scripts .*--prefix app/);
  assert.match(ci, /TERRARIUM_REQUIRE_TOOLS: 1/);
  const tools = (n) => JSON.parse(readFileSync(join(root, '.github', 'ci-tools', n), 'utf8'));
  const want = tools('package.json').dependencies;
  assert.deepEqual(Object.keys(want), ['@earendil-works/pi-coding-agent']);
  const { packages } = tools('package-lock.json');
  for (const [name, v] of Object.entries(want)) {
    assert.match(v, /^\d+\.\d+\.\d+$/, '범위가 아니라 버전 하나로 고정한다');
    assert.equal(packages[`node_modules/${name}`].version, v);
  }
  for (const [k, p] of Object.entries(packages)) if (k) assert.ok(p.integrity && p.resolved.startsWith('https://registry.npmjs.org/'), k);
  for (const f of ['pi-operator', 'pi-coordinator', 'workflows']) assert.match(readFileSync(join(here, `${f}.test.mjs`), 'utf8'), /TERRARIUM_REQUIRE_TOOLS === '1'/, f);
});
