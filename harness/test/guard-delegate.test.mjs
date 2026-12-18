// harness/guard.mjs가 harness/bin의 실행 파일(Rust 판 가드)이 있으면 판정을 넘기는지 본다(docs/plan-rust-port.md).
//  - 실행 파일 없음·실행 자체가 안 됨 → Node 판정
//  - 실행됐는데 종료 코드가 0도 2도 아님·시간 초과·신호로 죽음 → 거부(닫힘)
// 하네스 폴더를 임시 폴더로 복사해 그 안의 bin/을 바꿔 가며 시험한다. 새 환경 변수는 쓰지 않는다.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, cpSync, mkdirSync, copyFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { classifyGuardRun } from '../native.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const realHarness = join(here, '..');
const builtExe = join(realHarness, '..', 'rust', 'target', 'release', 'terrarium-harness.exe');
const made = [];
after(() => { for (const d of made) rmSync(d, { recursive: true, force: true }); });

// 시험 폴더 하나: 하네스 복사본(시험 폴더·bin 제외) + 실행 폴더 + 설정
function sandbox(binKind) {
  const root = mkdtempSync(join(tmpdir(), 'gd-'));
  made.push(root);
  const harness = join(root, 'harness');
  cpSync(realHarness, harness, { recursive: true, filter: (s) => !/[\\/](test|bin|node_modules)([\\/]|$)/.test(s.slice(realHarness.length)) });
  const bin = join(harness, 'bin', 'terrarium-harness.exe');
  if (binKind !== 'none') mkdirSync(dirname(bin), { recursive: true });
  if (binKind === 'real') copyFileSync(builtExe, bin);
  if (binKind === 'node') copyFileSync(process.execPath, bin); // 실행은 되지만 가드가 아니다: `guard`라는 스크립트를 못 찾고 종료 코드 1
  if (binKind === 'empty') writeFileSync(bin, ''); // 실행 파일이 아니라 시작 자체가 안 된다
  const run = join(root, 'run');
  mkdirSync(run);
  const configPath = join(run, 'harness.json');
  writeFileSync(configPath, JSON.stringify({ designatedRepo: 'owner/harness-issues', issuesClone: join(run, 'issues'), targetProject: join(run, 'memo'), harnessDir: harness, runDir: run }));
  return { root, harness, run, configPath, config: { targetProject: join(run, 'memo') } };
}
const invoke = (s, stdin) => spawnSync(process.execPath, [join(s.harness, 'guard.mjs'), '--config', s.configPath, '--visibility-stub', 'PRIVATE'], { input: stdin, encoding: 'utf8' });
const allowedRead = (s) => JSON.stringify({ tool_name: 'Read', tool_input: { file_path: join(s.config.targetProject, 'cli.mjs') } });
const deniedWrite = (s) => JSON.stringify({ tool_name: 'Write', tool_input: { file_path: join(s.root, 'outside.txt'), content: 'x' } });
const BAD_JSON = '{not json';
// 같은 잘못된 입력에 Node(V8)와 Rust(serde)는 꼬리 문구가 다르다. 어느 쪽이 판정했는지 가려내는 표지로 쓴다.
const V8_TAIL = /Expected property name|in JSON at position/;
const SERDE_TAIL = /key must be a string|at line 1 column/;

test('classifyGuardRun: 0은 허용, 2는 거부(사유는 실행 파일이 이미 stderr에 냄), 그 밖은 닫힌 거부', () => {
  assert.deepEqual(classifyGuardRun({ status: 0 }), { kind: 'exit', code: 0 });
  assert.deepEqual(classifyGuardRun({ status: 2 }), { kind: 'exit', code: 2 });
  for (const r of [{ status: 1 }, { status: 3 }, { status: -1 }, { status: null, signal: 'SIGKILL' }, { status: 255 }]) {
    const c = classifyGuardRun(r);
    assert.equal(c.kind, 'deny', JSON.stringify(r));
    assert.match(c.reason, /가드/);
  }
});

test('classifyGuardRun: 시간 초과는 거부, 시작 못 함·로더 오류만 Node 판정으로 돌아간다', () => {
  assert.equal(classifyGuardRun({ error: { code: 'ETIMEDOUT' }, status: null }).kind, 'deny');
  assert.equal(classifyGuardRun({ error: { code: 'ENOBUFS' }, status: null }).kind, 'deny');
  for (const code of ['ENOENT', 'EACCES', 'EPERM', 'UNKNOWN', 'EFTYPE']) assert.equal(classifyGuardRun({ error: { code }, status: null }).kind, 'node', code);
  // 프로그램이 시작도 못 한 윈도우 로더 상태(DLL 없음·잘못된 이미지·DLL 초기화 실패)는 입력을 읽지 않았으므로 Node가 이어받는다
  for (const status of [0xC0000135, 0xC000007B, 0xC0000142]) assert.equal(classifyGuardRun({ status }).kind, 'node', String(status));
});

test('실행 파일이 없으면 Node 판정(잘못된 입력의 꼬리가 V8 문구)', () => {
  const s = sandbox('none');
  const bad = invoke(s, BAD_JSON);
  assert.equal(bad.status, 2);
  assert.match(bad.stderr, V8_TAIL);
  assert.equal(invoke(s, allowedRead(s)).status, 0);
});

test('실행 파일이 시작조차 안 되면 Node 판정으로 돌아가 입력을 그대로 판정한다', () => {
  const s = sandbox('empty');
  assert.equal(invoke(s, allowedRead(s)).status, 0);
  const bad = invoke(s, BAD_JSON);
  assert.equal(bad.status, 2);
  assert.match(bad.stderr, V8_TAIL);
});

test('실행됐는데 가드가 아니면(종료 코드 1) 허용할 입력도 거부한다', () => {
  const s = sandbox('node');
  const r = invoke(s, allowedRead(s));
  assert.equal(r.status, 2, r.stderr);
  assert.match(r.stderr, /하네스 가드\] 거부: .*가드/);
});

test('실행 파일이 있으면 Rust 판정이다(잘못된 입력의 꼬리가 serde 문구), 허용·거부는 Node와 같다', { skip: !existsSync(builtExe) && 'rust/target/release/terrarium-harness.exe 없음: node scripts/build-native.mjs 먼저' }, () => {
  const s = sandbox('real');
  const bad = invoke(s, BAD_JSON);
  assert.equal(bad.status, 2);
  assert.match(bad.stderr, SERDE_TAIL);
  assert.doesNotMatch(bad.stderr, V8_TAIL);
  assert.equal(invoke(s, allowedRead(s)).status, 0);
  const w = invoke(s, deniedWrite(s));
  assert.equal(w.status, 2);
  assert.match(w.stderr, /지정 저장소 클론 밖에는 쓰지 않는다/);
});
