// harness/guard.mjs와 명령 진입 파일이 harness/bin의 실행 파일(Rust)에 일을 넘기는지, 실행 파일이 없을 때 닫히는지 본다(결정 8-74·8-77).
//  - 가드: 실행 파일이 없음·실행 자체가 안 됨·로더 오류·종료 코드가 0도 2도 아님·시간 초과·신호로 죽음 → 모두 거부(종료 코드 2). Node 판정으로 돌아가지 않는다.
//  - 명령: 실행 파일이 없거나 못 띄우면 아무것도 실행하지 않고 종료 코드 127.
// 하네스 폴더를 임시 폴더로 복사해 그 안의 bin/을 바꿔 가며 시험한다. 새 환경 변수는 쓰지 않는다.
// 앞쪽 시험은 실행 파일 없이 돈다(ubuntu 포함). 실행 파일이 필요한 시험은 만든 실행 파일이 없으면 건너뛴다(윈도우 rust 작업의 harness-native 갈래에서 돈다).
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, cpSync, mkdirSync, copyFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { classifyGuardRun, NO_NATIVE_EXIT } from '../native.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const realHarness = join(here, '..');
const builtExe = join(realHarness, '..', 'rust', 'target', 'release', 'terrarium-harness.exe');
const needExe = !existsSync(builtExe) && 'rust/target/release/terrarium-harness.exe 없음: node scripts/build-native.mjs 먼저';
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

// 명령 진입 파일(node <하네스>/…mjs). 실행 파일이 없으면 모두 닫혀야 한다.
const COMMANDS = [
  'setup.mjs', 'preflight.mjs', 'agy-verify.mjs', 'compact-notice.mjs',
  'worker/agy-guard.mjs', 'worker/agy-mcp.mjs',
  ...['ask-advisor', 'merge-adapter-enqueue', 'merge-adapter-land', 'push-branch', 'result-draft', 'route-issue', 'run-operator', 'run-reflect', 'run-research', 'run-reviewer', 'run-train', 'run-worker', 'stop-operator', 'wait-operator'].map((n) => `operator/${n}.mjs`),
];

test('classifyGuardRun: 0은 허용, 2는 거부(사유는 실행 파일이 이미 stderr에 냄), 그 밖은 닫힌 거부', () => {
  assert.deepEqual(classifyGuardRun({ status: 0 }), { kind: 'exit', code: 0 });
  assert.deepEqual(classifyGuardRun({ status: 2 }), { kind: 'exit', code: 2 });
  for (const r of [{ status: 1 }, { status: 3 }, { status: -1 }, { status: null, signal: 'SIGKILL' }, { status: 255 }]) {
    const c = classifyGuardRun(r);
    assert.equal(c.kind, 'deny', JSON.stringify(r));
    assert.match(c.reason, /가드/);
  }
});

test('classifyGuardRun: 시간 초과·시작 못 함·로더 오류는 모두 거부다(Node 판정으로 돌아가지 않는다)', () => {
  for (const code of ['ETIMEDOUT', 'ENOBUFS', 'ENOENT', 'EACCES', 'EPERM', 'UNKNOWN', 'EFTYPE']) assert.equal(classifyGuardRun({ error: { code }, status: null }).kind, 'deny', code);
  // 프로그램이 시작도 못 한 윈도우 로더 상태(DLL 없음·잘못된 이미지·DLL 초기화 실패)도 거부한다
  for (const status of [0xC0000135, 0xC000007B, 0xC0000142]) {
    const c = classifyGuardRun({ status });
    assert.equal(c.kind, 'deny', String(status));
    assert.match(c.reason, /로더 오류/);
  }
});

test('가드: 실행 파일이 없으면 허용할 입력도 거부한다(Node 판정으로 돌아가지 않는다)', () => {
  const s = sandbox('none');
  for (const input of [allowedRead(s), BAD_JSON, '']) {
    const r = invoke(s, input);
    assert.equal(r.status, 2, r.stderr);
    assert.match(r.stderr, /하네스 가드\] 거부: .*실행 파일/);
    assert.doesNotMatch(r.stderr, V8_TAIL);
  }
});

test('가드: 실행 파일이 시작조차 안 되면(실행 파일이 아님) 허용할 입력도 거부한다', () => {
  const s = sandbox('empty');
  const r = invoke(s, allowedRead(s));
  assert.equal(r.status, 2, r.stderr);
  assert.match(r.stderr, /하네스 가드\] 거부/);
});

test('가드: 실행됐는데 가드가 아니면(종료 코드 1) 허용할 입력도 거부한다', () => {
  const s = sandbox('node');
  const r = invoke(s, allowedRead(s));
  assert.equal(r.status, 2, r.stderr);
  assert.match(r.stderr, /하네스 가드\] 거부: .*가드/);
});

test('명령 진입 파일: 실행 파일이 없으면 아무것도 실행하지 않고 종료 코드 127로 닫힌다', () => {
  const s = sandbox('none');
  for (const rel of COMMANDS) {
    const r = spawnSync(process.execPath, [join(s.harness, rel), '--help'], { input: '', encoding: 'utf8', timeout: 60_000, cwd: s.run });
    assert.equal(r.status, NO_NATIVE_EXIT, `${rel}: 종료 ${r.status}\n${r.stdout}\n${r.stderr}`);
    assert.match(r.stderr, /하네스 실행 파일/, rel);
    assert.equal(r.stdout, '', `${rel}: 표준 출력이 있으면 안 된다`);
  }
});

test('명령 진입 파일: 실행 파일이 시작조차 안 되면(실행 파일이 아님) 종료 코드 127로 닫힌다', () => {
  const s = sandbox('empty');
  for (const rel of ['operator/run-worker.mjs', 'operator/run-reflect.mjs', 'setup.mjs', 'preflight.mjs']) {
    const r = spawnSync(process.execPath, [join(s.harness, rel), '--help'], { input: '', encoding: 'utf8', timeout: 60_000, cwd: s.run });
    assert.equal(r.status, NO_NATIVE_EXIT, `${rel}: 종료 ${r.status}\n${r.stderr}`);
    assert.match(r.stderr, /하네스 실행 파일/, rel);
  }
});

test('가드: 실행 파일이 있으면 Rust 판정이다(잘못된 입력의 꼬리가 serde 문구), 허용·거부가 맞다', { skip: needExe }, () => {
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
