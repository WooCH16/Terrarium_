import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { guardCommandPrefix } from '../../scripts/parity/oracle/guard-command.mjs';
import { sessionSettings } from '../../scripts/parity/oracle/operator/launch.mjs';

const made = [];
after(() => { for (const d of made) rmSync(d, { recursive: true, force: true }); });
function fakeBin() {
  const d = mkdtempSync(join(tmpdir(), 'gc-'));
  made.push(d);
  const f = join(d, 'guard.exe');
  writeFileSync(f, '');
  return f;
}

test('기본은 Node 판 guard.mjs', () => {
  assert.equal(guardCommandPrefix('C:/h', {}), 'node "C:/h/guard.mjs"');
  assert.equal(guardCommandPrefix('C:/h', { HARNESS_GUARD_BIN: '' }), 'node "C:/h/guard.mjs"');
});

test('HARNESS_GUARD_BIN이 있는 파일이면 그 실행 파일을 쓴다(역슬래시는 슬래시로)', () => {
  const bin = fakeBin();
  assert.equal(guardCommandPrefix('C:/h', { HARNESS_GUARD_BIN: bin }), `"${bin.replace(/\\/g, '/')}"`);
});

test('없는 파일이나 셸에서 풀리는 문자가 든 경로는 쓰지 않고 Node 판으로 돌아간다', () => {
  assert.equal(guardCommandPrefix('C:/h', { HARNESS_GUARD_BIN: join(tmpdir(), 'nope-guard.exe') }), 'node "C:/h/guard.mjs"');
  const bin = fakeBin();
  assert.equal(guardCommandPrefix('C:/h', { HARNESS_GUARD_BIN: `${bin}"; rm -rf x; "` }), 'node "C:/h/guard.mjs"');
});

test('오퍼레이터 세션 env에 HARNESS_GUARD_BIN이 실려 run-worker(오퍼레이터의 Bash)까지 전해지고, 꺼져 있으면 키가 없다', () => {
  const bin = fakeBin();
  const before = process.env.HARNESS_GUARD_BIN;
  try {
    delete process.env.HARNESS_GUARD_BIN;
    const off = sessionSettings({ mode: 'work', handoff: 'h1', run: 'C:/x/run', harnessDir: 'C:/x/harness', issues: [7] });
    assert.ok(!('HARNESS_GUARD_BIN' in off.env));
    process.env.HARNESS_GUARD_BIN = bin;
    for (const args of [{ mode: 'work', issues: [7] }, { mode: 'research', issue: 9 }, { mode: 'reflect' }]) {
      const on = sessionSettings({ handoff: 'h1', run: 'C:/x/run', harnessDir: 'C:/x/harness', ...args });
      assert.equal(on.env.HARNESS_GUARD_BIN, bin.replace(/\\/g, '/'), args.mode);
    }
    // 없는 파일이면 전하지 않는다(훅 명령도 Node 판으로 돌아간다)
    process.env.HARNESS_GUARD_BIN = join(tmpdir(), 'nope-guard.exe');
    assert.ok(!('HARNESS_GUARD_BIN' in sessionSettings({ mode: 'work', handoff: 'h1', run: 'C:/x/run', harnessDir: 'C:/x/harness', issues: [7] }).env));
  } finally {
    if (before === undefined) delete process.env.HARNESS_GUARD_BIN; else process.env.HARNESS_GUARD_BIN = before;
  }
});

test('역할 세션 훅 명령이 환경 변수로 Rust 실행 파일로 바뀌고 나머지 인자는 그대로다', () => {
  const bin = fakeBin();
  const before = process.env.HARNESS_GUARD_BIN;
  process.env.HARNESS_GUARD_BIN = bin;
  try {
    const s = sessionSettings({ mode: 'worker', handoff: 'h1', run: 'C:/x/run', harnessDir: 'C:/x/harness', issue: 7, worktree: 'C:/x/wt' });
    const cmd = s.hooks.PreToolUse[0].hooks[0].command;
    assert.ok(cmd.startsWith(`"${bin.replace(/\\/g, '/')}" --config "C:/x/run/harness.json" --role worker --handoff h1 --issue 7 --worktree "C:/x/wt"`), cmd);
    assert.equal(s.hooks.PreToolUse[0].hooks[0].onFailure, 'block');
  } finally {
    if (before === undefined) delete process.env.HARNESS_GUARD_BIN; else process.env.HARNESS_GUARD_BIN = before;
  }
});
