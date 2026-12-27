// 옮긴 명령의 기존 Node 시험을 Rust main으로 돌린다. 시험 파일과 제품 코드는 그대로다.
//   node scripts/parity/command-tests.mjs <cmd-replay 실행 파일> [--shard 1|2]
// --shard: CI에서 둘로 나눠 돌린다. 2는 아래 SHARD2에 적은 파일, 1은 나머지 전부(새 시험 파일은 저절로 1에 들어간다).
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const exe = process.argv[2];
if (!exe) { process.stderr.write('쓰임: node scripts/parity/command-tests.mjs <cmd-replay>\n'); process.exit(2); }
// 옮긴 명령 → 그 명령의 main을 부르는 시험 파일
export const PORTED = {
  'wait-operator': ['background.test.mjs'],
  'stop-operator': ['operator-research-stop.test.mjs', 'roles-base.test.mjs'],
  'ask-advisor': ['advisor-escalation.test.mjs'],
  'result-draft': ['result-draft-facts.test.mjs', 'run8-fixes.test.mjs'],
  'route-issue': ['route-issue.test.mjs'],
  'run-operator': ['operator-launch.test.mjs', 'operator-gh-calls.test.mjs', 'operator-research-stop.test.mjs', 'operator-rework.test.mjs', 'owner-decision.test.mjs', 'roles-base.test.mjs', 'run8-fixes.test.mjs', 'scenario.test.mjs', 'github-flow.test.mjs'],
  'run-research': ['operator-research-stop.test.mjs', 'roles-base.test.mjs'],
  'run-reviewer': ['run-reviewer.test.mjs', 'operator-rework.test.mjs', 'policy.test.mjs'],
  'merge-adapter-enqueue': ['operator-merge.test.mjs', 'operator-rework.test.mjs', 'operator-launch.test.mjs'],
  'merge-adapter-land': ['operator-merge.test.mjs'],
  'run-reflect': ['operator-merge.test.mjs', 'operator-rework.test.mjs', 'roles-base.test.mjs'],
  'push-branch': ['github-flow.test.mjs'],
  'run-train': ['github-flow.test.mjs'],
  'local-adapter': ['operator-merge.test.mjs'],
  'run-worker': ['run-worker.test.mjs', 'operator-worker.test.mjs', 'operator-launch.test.mjs', 'operator-policy.test.mjs', 'roles-base.test.mjs', 'run8-fixes.test.mjs', 'skills.test.mjs'],
};
// 오래 걸리는 것 가운데 operator-merge는 1에 두고 이 셋을 2로 보내 두 쪽의 시간을 맞춘다(2026-12-27 CI에서 잰 값)
const SHARD2 = ['github-flow.test.mjs', 'operator-worker.test.mjs', 'run-worker.test.mjs'];
const shard = process.argv.includes('--shard') ? process.argv[process.argv.indexOf('--shard') + 1] : null;
if (shard !== null && !['1', '2'].includes(shard)) { process.stderr.write('--shard는 1 또는 2여야 한다\n'); process.exit(2); }
const mine = (f) => shard === null || SHARD2.includes(f) === (shard === '2');
const commands = Object.keys(PORTED);
// 불렸는지는 명령마다 한 쪽에서만 본다: 시험 파일이 하나라도 1에 있으면 1, 모두 2에 있으면 2
const expected = commands.filter((c) => shard === null || PORTED[c].every((f) => SHARD2.includes(f)) === (shard === '2'));
const files = [...new Set(Object.values(PORTED).flat())].filter(mine).map((f) => join(root, 'harness', 'test', f));
const work = mkdtempSync(join(tmpdir(), 'cmdt-'));
const counter = join(work, 'calls.log');
const env = {
  ...process.env,
  NODE_OPTIONS: `${process.env.NODE_OPTIONS ?? ''} --no-warnings --import ${pathToFileURL(join(here, 'rust-main-register.mjs')).href}`.trim(),
  TERRARIUM_PARITY_EXE: exe,
  TERRARIUM_PARITY_COMMANDS: commands.join(','),
  TERRARIUM_PARITY_COUNT: counter,
};
const r = spawnSync(process.execPath, ['--test', '--test-reporter=spec', ...files], { cwd: root, env, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
const out = `${r.stdout}${r.stderr}`;
const counts = existsSync(counter) ? readFileSync(counter, 'utf8').split('\n').filter(Boolean) : [];
rmSync(work, { recursive: true, force: true });
const summary = out.split('\n').filter((l) => /^ℹ (tests|pass|fail|skipped) /.test(l)).map((l) => l.slice(2)).join(', ');
if (r.status !== 0) process.stdout.write(`${out.split('\n').filter((l) => /✖|Error|expected|actual|\+ |- /.test(l)).slice(0, 60).join('\n')}\n`);
// 어댑터 훅은 local-enqueue·local-land 이름으로 센다
const missing = expected.filter((c) => !counts.includes(c) && !(c === 'local-adapter' && counts.some((x) => x.startsWith('local-'))));
if (missing.length) process.stdout.write(`Rust로 바꿔 끼운 main이 한 번도 불리지 않았다: ${missing.join(', ')}\n`);
process.stdout.write(`Rust main 호출 ${counts.length}번(${commands.map((c) => `${c} ${counts.filter((x) => x === c).length}`).join(', ')}) | ${summary}\n`);
process.exitCode = r.status !== 0 || missing.length ? 1 : 0;
