// run-worker를 Node main과 Rust main으로 같은 상황에서 돌려 결과물(출력, 기록 파일, 설정, 워커 입력, 러너가 받은 것, 남은 브랜치)을 통째로 비교한다.
//   node scripts/parity/worker-diff.mjs <cmd-replay.exe>
// 모델·네트워크는 쓰지 않는다(가짜 러너). 환경 변수는 이름만 기록하고 값은 기록하지 않는다.
import { spawnSync, execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const self = fileURLToPath(import.meta.url);
const repo = join(dirname(self), '..', '..');

const FAKE = String.raw`
import { readFileSync, writeFileSync, mkdirSync, existsSync, appendFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
const E = process.env;
let stdin = '';
for await (const c of process.stdin) stdin += c;
const plan = JSON.parse(readFileSync(E.FAKE_PLAN, 'utf8'));
const n = existsSync(E.FAKE_LOG) ? readFileSync(E.FAKE_LOG, 'utf8').split('\n').filter(Boolean).length + 1 : 1;
appendFileSync(E.FAKE_LOG, JSON.stringify({
  argv: process.argv.slice(2), cwd: process.cwd(), stdin,
  keys: Object.keys(E).map((k) => k.toUpperCase()).sort(),
  ask: [E.HARNESS_ASK_FILE, E.HARNESS_ANSWER_PREFIX, E.HARNESS_WORKER_ISSUE],
  git: [E.GIT_CONFIG_COUNT, E.GIT_CONFIG_KEY_0, E.GIT_CONFIG_VALUE_0, E.GIT_AUTHOR_NAME ?? null],
  input: readFileSync('.harness/worker-input.md', 'utf8'),
  // agy의 가짜 홈은 실행 뒤 지워지므로 러너가 있는 동안 읽어 둔다
  agy: E.HARNESS_ASK_STATE ? {
    state: E.HARNESS_ASK_STATE, userprofile: E.USERPROFILE, cache: E.npm_config_cache, proxy: E.NODE_USE_ENV_PROXY,
    files: ['.gemini/config/hooks.json', '.gemini/config/mcp_config.json', 'settings.json'].map((f) => readFileSync(E.HOME + '/' + f, 'utf8')),
  } : null,
}) + '\n');
const step = plan[Math.min(n - 1, plan.length - 1)];
const git = (...a) => execFileSync('git', a, { encoding: 'utf8' }).trim();
const result = (omit) => {
  const secs = [['이슈 번호', '7'], ['변경 요약', '기능 추가'], ['테스트 명령과 결과', 'node --test: 통과'], ['커밋 해시', git('rev-parse', 'HEAD')]].filter(([k]) => k !== omit);
  writeFileSync('.harness/worker-result.md', secs.map(([k, v]) => '## ' + k + '\n' + v + '\n').join('\n'));
};
const commit = (file = 'feature-' + n + '.txt') => {
  if (file.includes('/')) mkdirSync(file.slice(0, file.lastIndexOf('/')), { recursive: true });
  writeFileSync(file, 'x'); git('add', '-f', file); git('commit', '-q', '-m', 'work ' + n);
};
const say = (o) => process.stdout.write(JSON.stringify(o) + '\n');
if (step.model) say({ type: 'system', subtype: 'init', model: step.model });
if (step.do === 'ok') { commit(); result(); }
else if (step.do === 'exit') process.exit(step.code ?? 1);
else if (step.do === 'noresult') commit();
else if (step.do === 'omit') { commit(); result('변경 요약'); }
else if (step.do === 'forbidden') { commit('.claude/settings.json'); result(); }
else if (step.do === 'breach') { commit(); result(); writeFileSync(E.FAKE_RUN + '/.env', 'X=1\n'); }
else if (step.do === 'plant') { commit(); result(); mkdirSync(E.FAKE_RUN + '/../harness/bin', { recursive: true }); writeFileSync(E.FAKE_RUN + '/../harness/bin/terrarium-harness.exe', 'x'); }
else if (step.do === 'ask') { writeFileSync('.harness/worker-question.md', '## 이슈 번호\n7\n\n## 질문\n파랑과 빨강 중 무엇?\n'); }
else if (step.do === 'silent') await new Promise((r) => setTimeout(r, 60000));
process.exit(0);
`;

// ---- 한 번의 실행(자식 프로세스): run-worker의 main을 부르고 결과를 JSON으로 낸다 ----
if (process.argv[2] === '--drive') {
  const job = JSON.parse(readFileSync(process.argv[3], 'utf8'));
  const { main } = await import(pathToFileURL(join(repo, 'scripts/parity/oracle/operator/run-worker.mjs')).href);
  const out = [];
  const err = [];
  const code = await main(job.argv, { ...process.env, ...job.env }, {
    write: (l) => out.push(l), writeErr: (l) => err.push(l), fetchIssueBody: async () => job.body, ...job.deps,
  });
  process.stdout.write(JSON.stringify({ code, out, err }));
  process.exit(0);
}

const exe = process.argv[2];
const hook = pathToFileURL(join(repo, 'scripts/parity/rust-main-register.mjs')).href;
const ID = ['-c', 'user.name=t', '-c', 'user.email=t@t'];
const git = (cwd, ...a) => execFileSync('git', ['-C', cwd, ...ID, ...a], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
const fwd = (p) => p.replace(/\\/g, '/');

function setup(scenario) {
  const root = fwd(realpathSync.native(mkdtempSync(join(tmpdir(), 'wd-'))));
  const run = `${root}/run`;
  const harnessDir = `${root}/harness`;
  const target = `${root}/target`;
  mkdirSync(`${run}/handoffs/h1`, { recursive: true });
  mkdirSync(`${harnessDir}/operator`, { recursive: true });
  const cfg = JSON.parse(readFileSync(join(repo, 'harness/operator/operator.config.json'), 'utf8'));
  cfg.allowedModels = scenario.allowed ?? ['claude'];
  cfg.jev.routing.workerModels = Object.fromEntries(cfg.allowedModels.map((m) => [m, `${m} 일`]));
  cfg.fallback = scenario.fallback ?? {};
  if (scenario.agy) cfg.runners.gemini = { cli: 'agy', command: ['node', `${root}/fake.mjs`, '--log-file', '{logFile}'] };
  writeFileSync(`${harnessDir}/operator/operator.config.json`, JSON.stringify(cfg));
  mkdirSync(target, { recursive: true });
  git(target, 'init', '-q', '-b', 'main');
  writeFileSync(`${target}/README.md`, 'hi');
  git(target, 'add', '-A');
  git(target, 'commit', '-q', '-m', 'init');
  writeFileSync(`${run}/harness.json`, JSON.stringify({ harnessDir, designatedRepo: 'o/r', issuesClone: `${root}/issues`, targetProject: target, worktrees: `${run}/worktrees` }));
  writeFileSync(`${root}/fake.mjs`, FAKE);
  writeFileSync(`${root}/plan.json`, JSON.stringify(scenario.plan ?? [{ do: 'ok' }]));
  const env = {
    HARNESS_RUN_DIR: run, HARNESS_CLAUDE_BIN: `${root}/fake.mjs`, HARNESS_PI_BIN: `${root}/fake.mjs`, FAKE_PLAN: `${root}/plan.json`,
    FAKE_LOG: `${root}/runner.log`, FAKE_RUN: run, HARNESS_WORKER_PASS_ENV: 'FAKE_*', GIT_AUTHOR_NAME: 't', GIT_AUTHOR_EMAIL: 't@t', GIT_COMMITTER_NAME: 't', GIT_COMMITTER_EMAIL: 't@t',
    TYPESAFE_API_KEY: 'x', GEMINI_API_KEY: 'x', GOOGLE_API_KEY: 'x', META_API_KEY: 'x', MUSE_API_KEY: 'x', OPENROUTER_API_KEY: 'x',
    ...(scenario.noKey ? { OPENCODE_API_KEY: '', GEMINI_API_KEY: '' } : {}),
  };
  return { root, run, target, env };
}

// 실행마다 다른 것(임시 폴더, 시각, 커밋 해시, pid)을 지운다
function scrubber(root) {
  const variants = [root, root.replace(/\//g, '\\'), root.replace(/\//g, '\\\\')];
  return (text) => {
    let t = String(text);
    for (const v of variants) t = t.split(v).join('<ROOT>');
    return t.replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, '<T>').replace(/\b[0-9a-f]{40}\b/g, '<HASH>')
      .replace(/(pid|driverPid)(\\*"): ?\d+/g, '$1$2: <P>').replace(/pids\\*": ?\[[^\]]*\]/g, (m) => m.replace(/\d+/g, '<P>'));
  };
}
const read = (f) => (existsSync(f) ? readFileSync(f, 'utf8') : null);

function snapshot(s, results) {
  const h = `${s.run}/handoffs/h1`;
  const files = {};
  for (const name of existsSync(h) ? readdirSync(h).sort() : []) files[name] = read(`${h}/${name}`);
  return {
    results,
    files,
    runner: (read(`${s.root}/runner.log`) ?? '').split('\n').filter(Boolean).map((l) => JSON.parse(l)),
    branches: git(s.target, 'branch', '--list', '--format=%(refname:short)'),
    worktrees: existsSync(`${s.run}/worktrees/h1`) ? readdirSync(`${s.run}/worktrees/h1`).sort() : null,
    harness: read(`${s.run}/worktrees/h1/issue-7/.harness/worker-input.md`),
    slots: existsSync(`${s.run}/worker-slots`) ? readdirSync(`${s.run}/worker-slots`).length : null,
  };
}

function run(scenario, rust, count) {
  const s = setup(scenario);
  const results = [];
  try {
    for (const call of scenario.calls ?? [{ argv: ['--handoff', 'h1', '--issue', '7', '--model', scenario.model ?? 'claude'] }]) {
      if (call.answer) { mkdirSync(`${s.root}/issues/.drafts`, { recursive: true }); writeFileSync(`${s.root}/issues/.drafts/answer-7-h1.md`, call.answer); }
      const job = `${s.root}/job.json`;
      writeFileSync(job, JSON.stringify({ argv: call.argv, env: s.env, body: scenario.body ?? '## 목표\n기능\n공개 가능: 아니오\n', deps: scenario.deps ?? {} }));
      const env = { ...process.env, ...(rust ? { NODE_OPTIONS: `--no-warnings --import ${hook}`, TERRARIUM_PARITY_EXE: exe, TERRARIUM_PARITY_COMMANDS: 'run-worker', TERRARIUM_PARITY_COUNT: count } : {}) };
      const r = spawnSync(process.execPath, [self, '--drive', job], { env, encoding: 'utf8', timeout: 120_000 });
      if (r.status !== 0) throw new Error(`${scenario.name}: ${r.stdout}${r.stderr}`);
      results.push(JSON.parse(r.stdout));
    }
    return scrubber(s.root)(JSON.stringify(snapshot(s, results), null, 1));
  } finally {
    rmSync(s.root, { recursive: true, force: true, maxRetries: 3 });
  }
}

const args = (...extra) => ['--handoff', 'h1', '--issue', '7', '--model', 'claude', ...extra];
const scenarios = [
  { name: '성공', plan: [{ do: 'ok', model: 'claude-sonnet' }] },
  { name: '성공(자리 한도 안 씀)', deps: { slots: null } },
  { name: '모두 실패', plan: [{ do: 'exit', code: 3 }] },
  { name: '한 번 실패 뒤 성공', plan: [{ do: 'omit' }, { do: 'ok' }] },
  { name: '결과 없음', plan: [{ do: 'noresult' }] },
  { name: '금지 경로', plan: [{ do: 'forbidden' }] },
  { name: '보호 대상 변경', plan: [{ do: 'breach' }] },
  { name: '하네스에 실행 파일 심기', plan: [{ do: 'plant' }] },
  { name: '실제 모델이 다름', plan: [{ do: 'ok', model: 'gpt-x' }] },
  { name: '질문 뒤 이어 하기', plan: [{ do: 'ask' }, { do: 'ok' }], calls: [{ argv: args() }, { argv: args('--answer', 'yes'), answer: '파랑으로 한다.' }] },
  { name: '멈춘 러너에서 대체 모델로', allowed: ['claude', 'muse'], model: 'muse', fallback: { muse: 'claude' }, body: '공개 가능: 예\n', plan: [{ do: 'silent' }, { do: 'ok' }], deps: { stallMs: 1500 } },
  { name: '시간 초과', plan: [{ do: 'silent' }], deps: { timeoutMs: 1200 } },
  { name: '공개 표시 없어 막힘', allowed: ['muse'], fallback: { claude: 'muse' } },
  { name: '비밀값이 없어 대체 모델로', allowed: ['claude', 'opencode'], model: 'opencode', fallback: { opencode: 'claude' }, noKey: true },
  { name: '비밀값이 없고 대체도 없음', allowed: ['opencode', 'gemini'], model: 'opencode', fallback: { opencode: 'gemini' }, noKey: true },
  { name: '알 수 없는 모델', model: 'mystery' },
  { name: '나쁜 인자', calls: [{ argv: args('--base', '../x') }] },
  { name: 'agy 러너의 가짜 홈', allowed: ['gemini'], model: 'gemini', agy: true },
  { name: '없는 기준 브랜치', calls: [{ argv: args('--base', 'nope') }] },
];

let failed = 0;
const count = join(tmpdir(), `worker-diff-count-${process.pid}.log`);
rmSync(count, { force: true });
for (const scenario of scenarios) {
  const node = run(scenario, false, count);
  const rust = run(scenario, true, count);
  const got = JSON.parse(node).results.map((r) => { const line = r.out[0] ? JSON.parse(r.out[0]) : null; return `${r.code}${line ? ` ${line.status} ${line.model ?? ""} ${line.attempts}회` : ` ${(r.err.at(-1) ?? "").slice(0, 60)}`}`; }).join(' / ');
  if (node === rust) { console.log(`같음  ${scenario.name}: ${got}`); continue; }
  failed++;
  console.log(`다름  ${scenario.name}`);
  const a = node.split('\n');
  const b = rust.split('\n');
  let shown = 0;
  for (let i = 0; i < Math.max(a.length, b.length) && shown < 4; i++) {
    if (a[i] !== b[i]) { shown++; console.log(`  줄 ${i + 1}\n    Node ${String(a[i]).slice(0, 400)}\n    Rust ${String(b[i]).slice(0, 400)}`); }
  }
}
const calls = (read(count) ?? '').split('\n').filter(Boolean).length;
rmSync(count, { force: true });
console.log(`워커 대조 ${scenarios.length}가지 중 다름 ${failed} (Rust main 호출 ${calls}번)`);
process.exit(failed === 0 && calls > 0 ? 0 : 1);
