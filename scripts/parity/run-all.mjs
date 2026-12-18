// Rust 이식의 대조를 한 번에 돌린다(scripts/test.mjs는 Node만 돌린다). Windows와 cargo가 필요하다.
//   node scripts/parity/run-all.mjs [--cargo <cargo 실행 파일>] [--quick]
// GNU 툴체인은 빌드에 MinGW의 dlltool.exe가 PATH에 있어야 한다(TLS 라이브러리 schannel).
// 순서: cargo build·test → 정책 코퍼스 → 함수 코퍼스 → 무작위 대조(정책·잎 모듈·설정·흐름) → 실제 파일시스템의 guard 대조.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const args = process.argv.slice(2);
const cargo = args.includes('--cargo') ? args[args.indexOf('--cargo') + 1] : 'cargo';
const quick = args.includes('--quick');
// CI에서 셋으로 나눠 병렬로 돌린다(각각 cargo build부터). 기본은 all(전부).
//   core: cargo test·코퍼스·무작위 대조·직접 대조  commands: 명령 시험·워커 대조  entries: 진입 파일·합치기·올리기·agy·설치·guard 파일시스템
const group = args.includes('--group') ? args[args.indexOf('--group') + 1] : 'all';
if (!['all', 'core', 'commands', 'entries'].includes(group)) throw new Error(`--group은 all, core, commands, entries 중 하나여야 한다: ${group}`);
const want = (g) => group === 'all' || group === g;
const rel = join(root, 'rust', 'target', 'release');
const work = mkdtempSync(join(tmpdir(), 'parity-'));
const failed = [];

function step(name, file, argv, opts = {}) {
  const started = Date.now();
  const r = spawnSync(file, argv, { cwd: root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, ...opts });
  const out = `${r.stdout ?? ''}${r.stderr ?? ''}`.trim().split('\n');
  const ok = r.status === 0;
  if (!ok) failed.push(name);
  const secs = ((Date.now() - started) / 1000).toFixed(1);
  process.stdout.write(`${ok ? '통과' : '실패'} ${name} (${secs}초): ${ok ? out.at(-1) ?? '' : `\n${out.slice(-20).join('\n')}`}\n`);
  return ok;
}
const node = (name, script, ...argv) => step(name, process.execPath, [join(here, script), ...argv]);

try {
  const manifest = ['--manifest-path', join(root, 'rust', 'Cargo.toml'), '--release', '--locked'];
  if (step('cargo build', cargo, ['build', ...manifest])) {
    if (want('core')) step('cargo test', cargo, ['test', ...manifest]);
    const replay = join(rel, 'policy-replay.exe');
    const fnReplay = join(rel, 'fn-replay.exe');
    const data = join(here, 'data');
    const count = quick ? '300' : '3000';
    const file = (n) => join(work, n);
    if (want('core')) {
    node('정책 코퍼스', 'replay-policy.mjs', join(data, 'policy-corpus.jsonl'), '--cmd', replay);
    node('함수 코퍼스', 'replay-fn.mjs', join(data, 'fn-corpus.jsonl'), '--cmd', fnReplay);
    if (node('무작위 정책 만들기', 'fuzz-policy.mjs', join(data, 'policy-corpus.jsonl'), '--n', quick ? '2000' : '20000', '--out', file('p.jsonl'))) node('무작위 정책', 'replay-policy.mjs', file('p.jsonl'), '--cmd', replay);
    if (node('무작위 잎 모듈 만들기', 'fuzz-fn.mjs', '1', count, file('f.jsonl'))) node('무작위 잎 모듈', 'replay-fn.mjs', file('f.jsonl'), '--cmd', fnReplay);
    if (node('무작위 설정 만들기', 'fuzz-config.mjs', '1', quick ? '300' : '2500', file('c'), file('c.jsonl'))) node('무작위 설정', 'replay-fn.mjs', file('c.jsonl'), '--cmd', fnReplay, '--loose');
    if (node('무작위 흐름 만들기', 'fuzz-flow.mjs', '1', quick ? '200' : '1500', file('w'), file('w.jsonl'))) node('무작위 흐름', 'replay-fn.mjs', file('w.jsonl'), '--cmd', fnReplay);
    if (node('무작위 파일·프로세스 만들기', 'fuzz-io.mjs', '1', quick ? '20' : '60', file('io'), file('io.jsonl'))) node('무작위 파일·프로세스', 'replay-fn.mjs', file('io.jsonl'), '--cmd', fnReplay);
    if (node('무작위 합치기 판단 만들기', 'fuzz-merge.mjs', file('m.jsonl'), quick ? '600' : '6000')) node('무작위 합치기 판단', 'replay-fn.mjs', file('m.jsonl'), '--cmd', fnReplay);
  if (node('무작위 사전 점검 만들기', 'fuzz-preflight.mjs', file('pf.jsonl'), quick ? '300' : '3000')) node('무작위 사전 점검', 'replay-fn.mjs', file('pf.jsonl'), '--cmd', fnReplay);
  if (node('무작위 앱 로직 만들기', 'fuzz-app.mjs', file('app.jsonl'), quick ? '200' : '2000')) node('무작위 앱 로직', 'replay-fn.mjs', file('app.jsonl'), '--cmd', fnReplay);
if (node('무작위 명령 판별 만들기', 'fuzz-ask.mjs', file('a.jsonl'), quick ? '2000' : '30000')) node('무작위 명령 판별', 'replay-fn.mjs', file('a.jsonl'), '--cmd', fnReplay);
  if (node('무작위 실행 모듈 만들기', 'fuzz-run.mjs', '1', quick ? '200' : '1500', file('r.jsonl'))) node('무작위 실행 모듈', 'replay-fn.mjs', file('r.jsonl'), '--cmd', fnReplay);
    node('직접 대조', 'live-diff.mjs', fnReplay);
    }
    if (want('commands')) {
    node('명령 시험(Rust main)', 'command-tests.mjs', join(rel, 'cmd-replay.exe'));
    node('워커 대조(Node·Rust)', 'worker-diff.mjs', join(rel, 'cmd-replay.exe'));
    }
    if (want('entries')) {
    node('진입 파일 대조(Node·Rust)', 'entry-diff.mjs', join(rel, 'terrarium-harness.exe'));
    node('합치기 대조(Node·Rust)', 'merge-diff.mjs', join(rel, 'terrarium-harness.exe'));
    node('올리기·트레인 대조(Node·Rust)', 'push-diff.mjs', join(rel, 'terrarium-harness.exe'));
    node('agy 훅·묻기 대조(Node·Rust)', 'agy-diff.mjs', join(rel, 'terrarium-harness.exe'));
    node('설치 대조(Node·Rust)', 'setup-diff.mjs', join(rel, 'terrarium-harness.exe'));
    node('agy 확인 대조(Node·Rust)', 'agy-verify-diff.mjs', join(rel, 'terrarium-harness.exe'));
    node('guard 파일시스템', 'guard-cli-diff.mjs', join(rel, 'guard.exe'));
    }
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
process.stdout.write(failed.length ? `실패 ${failed.length}: ${failed.join(', ')}\n` : '모두 통과\n');
process.exitCode = failed.length ? 1 : 0;
