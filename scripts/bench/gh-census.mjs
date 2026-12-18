// 하달 한 번의 준비~마무리(run-operator)에서 gh·git이 몇 번 불리는지 센다. 모델·네트워크는 쓰지 않는다(가짜 gh, 세션은 바로 성공).
//   node scripts/bench/gh-census.mjs [--issues 7,8] [--new-issues] [--json]
// --new-issues는 상태 라벨이 없는 처음 하달(진행중을 붙이는 호출이 더 든다), 없으면 리뷰대기 라벨이 있는 다시 하달이다.
// 같은 임시 실행 폴더에서 두 번 돌린다: 1회째는 라벨이 없는 저장소(처음), 2회째는 라벨이 이미 있는 저장소(평소). 끝나면 지운다.
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { execFileSync } from 'node:child_process';
import { pathToFileURL, fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = join(here, '..', '..');
const argv = process.argv.slice(2);
const issuesArg = argv.includes('--issues') ? argv[argv.indexOf('--issues') + 1] : '7,8';
const { main } = await import(pathToFileURL(join(repoRoot, 'scripts/parity/oracle/operator/run-operator.mjs')).href);

const run = mkdtempSync(join(tmpdir(), 'census-run-')).replace(/\\/g, '/');
try {
  const memo = `${run}/memo`;
  mkdirSync(memo, { recursive: true });
  const git = (...a) => execFileSync('git', ['-C', memo, ...a], { stdio: 'ignore' });
  git('init', '-q', '-b', 'main'); git('config', 'user.name', 't'); git('config', 'user.email', 't@t');
  writeFileSync(`${memo}/a.txt`, 'a'); git('add', '-A'); git('commit', '-q', '-m', 'init');
  const config = { designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: memo, worktrees: `${run}/worktrees`, harnessDir: join(repoRoot, 'harness').replace(/\\/g, '/'), runDir: run };
  writeFileSync(`${run}/harness.json`, JSON.stringify(config));
  const results = [];
  for (const round of ['처음(라벨 없음)', '평소(라벨 있음)']) {
    const ghLog = `${run}/gh-${results.length}.log`;
    const gitCalls = [];
    const realGit = (cwd, args) => { gitCalls.push(args[0]); return execFileSync('git', ['-C', cwd, '-c', 'core.fsmonitor=false', ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim(); };
    const lines = [];
    // 라벨 기억 파일을 두 번 사이에 이어 쓰려고 로그 이름과 별개로 고정한다.
    const labelState = `${run}/gh-labels`;
    const env = { ...process.env, HARNESS_RUN_DIR: run, HARNESS_GH_BIN: join(here, 'fake-gh.mjs'), FAKE_GH_LOG: labelState };
    process.env.FAKE_GH_LOG = labelState; // run-operator의 gh 실행은 부모 환경을 그대로 물려준다
    process.env.FAKE_GH_NEW_ISSUES = argv.includes('--new-issues') ? '1' : '';
    const before = existsSync(labelState) ? readFileSync(labelState, 'utf8').split('\n').filter(Boolean).length : 0;
    const t = process.hrtime.bigint();
    const code = await main(['--issues', issuesArg], env, {
      write: (l) => lines.push(l), git: realGit,
      launchSession: async () => ({ code: 0, timedOut: false }),
      removeHandoffWorktrees: () => {}, cleanupHandoff: () => {},
    });
    const ms = Number(process.hrtime.bigint() - t) / 1e6;
    const all = existsSync(labelState) ? readFileSync(labelState, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)) : [];
    const calls = all.slice(before);
    const ghByKind = {};
    for (const c of calls) { const k = c.replace(/ --json.*/, '').replace(/\d+/g, 'N').split(' ').slice(0, 2).join(' '); ghByKind[k] = (ghByKind[k] ?? 0) + 1; }
    results.push({ round, issues: issuesArg, exit: code, ghCalls: calls.length, ghByKind, gitCalls: gitCalls.length, inProcessMs: Math.round(ms) });
    if (code !== 0) { process.stderr.write(`하달이 실패했다: ${lines.join(' / ')}\n`); process.exitCode = 1; }
  }
  for (const r of results) process.stdout.write(argv.includes('--json') ? JSON.stringify(r) + '\n' : `${r.round} 이슈 ${r.issues}: 종료 ${r.exit}, gh ${r.ghCalls}번 ${JSON.stringify(r.ghByKind)}, git ${r.gitCalls}번, 가짜 gh 프로세스 포함 ${r.inProcessMs}ms\n`);
} finally {
  rmSync(run, { recursive: true, force: true });
}
