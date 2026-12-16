// 진입 파일(node <harness>/operator/<명령>.mjs)을 실제 프로세스로 돌려, 실행 파일이 있는 하네스(Rust)와 없는 하네스(Node)를 비교한다.
// 분리 실행과 대기는 띄우는 쪽과 기다리는 쪽을 섞어서도 본다(대기 기록 파일을 두 구현이 서로 읽어야 한다).
//   node scripts/parity/entry-diff.mjs <terrarium-harness.exe>
import { spawnSync, execFileSync } from 'node:child_process';
import { cpSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const exe = process.argv[2];
const fwd = (p) => p.replace(/\\/g, '/');
const root = fwd(realpathSync.native(mkdtempSync(join(tmpdir(), 'ed-'))));

const harness = {};
for (const kind of ['node', 'rust']) {
  const to = `${root}/${kind}/harness`;
  const from = join(repo, 'harness');
  cpSync(from, to, { recursive: true, filter: (p) => !/^(test|e2e|node_modules|bin)([\\/]|$)/.test(relative(from, p)) });
  if (kind === 'rust') { mkdirSync(`${to}/bin`, { recursive: true }); copyFileSync(exe, `${to}/bin/terrarium-harness.exe`); }
  harness[kind] = to;
}

const FAKE_RUNNER = String.raw`
import { writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
for await (const c of process.stdin) void c;
await new Promise((r) => setTimeout(r, 1500));
const git = (...a) => execFileSync('git', a, { encoding: 'utf8' }).trim();
writeFileSync('feature.txt', 'x'); git('add', 'feature.txt'); git('commit', '-q', '-m', 'work');
writeFileSync('.harness/worker-result.md', [['이슈 번호', '7'], ['변경 요약', '기능'], ['테스트 명령과 결과', '통과'], ['커밋 해시', git('rev-parse', 'HEAD')]].map(([k, v]) => '## ' + k + '\n' + v + '\n').join('\n'));
`;
const FAKE_GH = "console.log(JSON.stringify({ body: '## 목표\\n기능\\n', comments: [] }));\n";
writeFileSync(`${root}/fake-runner.mjs`, FAKE_RUNNER);
writeFileSync(`${root}/fake-gh.mjs`, FAKE_GH);

const ID = ['-c', 'user.name=t', '-c', 'user.email=t@t'];
let made = 0;
function fixture(kind) {
  const base = `${root}/f${++made}`;
  const run = `${base}/run`;
  const target = `${base}/target`;
  mkdirSync(`${run}/handoffs/h1`, { recursive: true });
  mkdirSync(target, { recursive: true });
  const git = (...a) => execFileSync('git', ['-C', target, ...ID, ...a], { stdio: 'ignore' });
  git('init', '-q', '-b', 'main'); writeFileSync(`${target}/README.md`, 'hi'); git('add', '-A'); git('commit', '-q', '-m', 'init');
  writeFileSync(`${run}/harness.json`, JSON.stringify({ harnessDir: harness[kind], designatedRepo: 'o/r', issuesClone: `${base}/issues`, targetProject: target, worktrees: `${run}/worktrees` }));
  const env = {
    ...process.env, HARNESS_RUN_DIR: run, HARNESS_CLAUDE_BIN: `${root}/fake-runner.mjs`, HARNESS_GH_BIN: `${root}/fake-gh.mjs`,
    GIT_AUTHOR_NAME: 't', GIT_AUTHOR_EMAIL: 't@t', GIT_COMMITTER_NAME: 't', GIT_COMMITTER_EMAIL: 't@t',
  };
  return { base, run, env };
}

// 실행마다 다른 것(폴더, 대기 번호, 해시, 시각, pid)을 지운다
function scrub(text, f) {
  let t = String(text);
  for (const [from, to] of [[f?.base, '<F>'], [harness.node, '<H>'], [harness.rust, '<H>'], [root, '<ROOT>']]) {
    if (!from) continue;
    for (const v of [from, from.replace(/\//g, '\\'), from.replace(/\//g, '\\\\')]) t = t.split(v).join(to);
  }
  return t.replace(/\b[0-9a-f]{40}\b/g, '<HASH>').replace(/\b(?=[0-9a-f]*\d)[0-9a-f]{12}\b/g, '<TOKEN>').replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, '<T>');
}
const entry = (kind, command, args, env) => {
  const r = spawnSync(process.execPath, [`${harness[kind]}/operator/${command}.mjs`, ...args], { env, encoding: 'utf8', timeout: 120_000 });
  return { code: r.status, out: r.stdout, err: r.stderr };
};

let failed = 0;
let total = 0;
function compare(name, a, b) {
  total++;
  if (a === b) { console.log(`같음  ${name}: ${a.split('\n')[0].slice(0, 110)}`); return; }
  failed++;
  console.log(`다름  ${name}\n  Node ${a.slice(0, 600)}\n  Rust ${b.slice(0, 600)}`);
}

try {
  // 1. 인자 오류: 아홉 명령
  for (const command of ['run-worker', 'run-operator', 'run-research', 'run-reviewer', 'stop-operator', 'wait-operator', 'route-issue', 'result-draft', 'ask-advisor']) {
    for (const args of [[], ['--nope', 'x']]) {
      const got = {};
      for (const kind of ['node', 'rust']) { const f = fixture(kind); got[kind] = scrub(JSON.stringify(entry(kind, command, args, f.env)), f); }
      compare(`${command} ${args.join(' ') || '(인자 없음)'}`, got.node, got.rust);
    }
  }
  // 2. 워커: 앞에서 기다리는 실행과, 분리 실행 뒤 대기(띄운 쪽 × 기다리는 쪽)
  const argv = ['--handoff', 'h1', '--issue', '7', '--model', 'claude'];
  const done = (r) => ({ ...r, out: r.out.replace(/"liveQuestions":\d+/, '$&') });
  const front = {};
  for (const kind of ['node', 'rust']) { const f = fixture(kind); front[kind] = scrub(JSON.stringify(done(entry(kind, 'run-worker', argv, f.env))), f); }
  compare('run-worker 기다리는 실행', front.node, front.rust);
  const combos = {};
  for (const starter of ['node', 'rust']) {
    for (const waiter of ['node', 'rust']) {
      const f = fixture(starter);
      const started = entry(starter, 'run-worker', [...argv, '--detach', 'yes'], f.env);
      const token = /\b[0-9a-f]{12}\b/.exec(started.out)?.[0] ?? 'none';
      const waited = entry(waiter, 'wait-operator', ['--wait', token], f.env);
      combos[`${starter}→${waiter}`] = scrub(JSON.stringify({ started, waited }), f);
    }
  }
  for (const k of ['node→rust', 'rust→node', 'rust→rust']) compare(`분리 실행 ${k} (기준 node→node)`, combos['node→node'], combos[k]);
  if (!/"code":8/.test(combos['node→node']) || !/완료/.test(combos['node→node'])) { failed++; console.log(`기준 실행이 의도한 경로가 아닙니다: ${combos['node→node'].slice(0, 600)}`); }
} finally {
  try { rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 }); } catch { console.log(`임시 폴더를 지우지 못했습니다: ${root}`); }
}
console.log(`진입 파일 대조 ${total}건 중 다름 ${failed}`);
process.exit(failed === 0 ? 0 : 1);
