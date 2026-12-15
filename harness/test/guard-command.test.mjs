import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { guardCommandPrefix } from '../guard-command.mjs';
import { sessionSettings } from '../operator/launch.mjs';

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
