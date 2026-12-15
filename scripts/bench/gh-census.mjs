// 하달 한 번의 준비~마무리(run-operator)에서 gh·git이 몇 번 불리는지 센다. 모델·네트워크는 쓰지 않는다(가짜 gh, 세션은 바로 성공).
//   node scripts/bench/gh-census.mjs [--issues 7,8] [--json]
// 하네스를 바꾼 뒤에도 같은 방법으로 세어 호출 수를 비교한다. 가짜 gh는 scripts/bench/fake-gh.mjs.
// 임시 실행 폴더에서만 돌고 끝나면 지운다.
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { execFileSync } from 'node:child_process';
import { pathToFileURL, fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = join(here, '..', '..');
const argv = process.argv.slice(2);
const issuesArg = argv.includes('--issues') ? argv[argv.indexOf('--issues') + 1] : '7,8';
const { main } = await import(pathToFileURL(join(repoRoot, 'harness/operator/run-operator.mjs')).href);

const run = mkdtempSync(join(tmpdir(), 'census-run-')).replace(/\\/g, '/');
try {
  const memo = `${run}/memo`;
  mkdirSync(memo, { recursive: true });
  const git = (...a) => execFileSync('git', ['-C', memo, ...a], { stdio: 'ignore' });
  git('init', '-q', '-b', 'main'); git('config', 'user.name', 't'); git('config', 'user.email', 't@t');
  writeFileSync(`${memo}/a.txt`, 'a'); git('add', '-A'); git('commit', '-q', '-m', 'init');
  const config = { designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: memo, worktrees: `${run}/worktrees`, harnessDir: join(repoRoot, 'harness').replace(/\\/g, '/'), runDir: run };
  writeFileSync(`${run}/harness.json`, JSON.stringify(config));
  const ghLog = `${run}/gh.log`;
  const gitCalls = [];
  const realGit = (cwd, args) => { gitCalls.push(args[0]); return execFileSync('git', ['-C', cwd, '-c', 'core.fsmonitor=false', ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim(); };
  const lines = [];
  const env = { ...process.env, HARNESS_RUN_DIR: run, HARNESS_GH_BIN: join(here, 'fake-gh.mjs'), FAKE_GH_LOG: ghLog };
  process.env.FAKE_GH_LOG = ghLog; // run-operator의 gh 실행은 부모 환경을 그대로 물려준다
  const t = process.hrtime.bigint();
  const code = await main(['--issues', issuesArg], env, {
    write: (l) => lines.push(l), git: realGit,
    launchSession: async () => ({ code: 0, timedOut: false }),
    removeHandoffWorktrees: () => {}, cleanupHandoff: () => {},
  });
  const ms = Number(process.hrtime.bigint() - t) / 1e6;
  const calls = existsSync(ghLog) ? readFileSync(ghLog, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : [];
  const ghByKind = {};
  for (const c of calls) { const k = c.replace(/ --json.*/, '').replace(/\d+/g, 'N').split(' ').slice(0, 2).join(' '); ghByKind[k] = (ghByKind[k] ?? 0) + 1; }
  const out = { issues: issuesArg, exit: code, ghCalls: calls.length, ghByKind, gitCalls: gitCalls.length, inProcessMs: Math.round(ms) };
  process.stdout.write(argv.includes('--json') ? JSON.stringify(out) + '\n' : `이슈 ${issuesArg}: 종료 ${out.exit}, gh ${out.ghCalls}번 ${JSON.stringify(out.ghByKind)}, git ${out.gitCalls}번, 가짜 gh 프로세스 포함 ${out.inProcessMs}ms\n`);
  if (code !== 0) { process.stderr.write(`하달이 실패했다: ${lines.join(' / ')}\n`); process.exitCode = 1; }
} finally {
  rmSync(run, { recursive: true, force: true });
}
