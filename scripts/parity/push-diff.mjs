// push-branch·run-train을 진입 파일(분리 실행 포함), 로컬 bare 원격, 가짜 Actions gh로 Node와 Rust에서 돌려 비교한다. 진짜 GitHub에 쓰지 않는다.
// 비교: 출력·종료 코드, gh 호출, 원격·로컬 브랜치의 커밋(트리·부모·메시지), 이슈 라벨·댓글, ci.jsonl·rebuilt.json·train.json·last-wait-*.
//   node scripts/parity/push-diff.mjs <terrarium-harness.exe>
import { spawnSync, execFileSync } from 'node:child_process';
import { cpSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync, existsSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const exe = process.argv[2];
const fwd = (p) => p.replace(/\\/g, '/');
const root = fwd(realpathSync.native(mkdtempSync(join(tmpdir(), 'pd-'))));
const FAKE = fwd(join(repo, 'harness/test/helpers/fake-gh-actions.mjs'));

const harness = {};
for (const kind of ['node', 'rust']) {
  const to = `${root}/${kind}/harness`;
  const from = join(repo, 'harness');
  cpSync(from, to, { recursive: true, filter: (p) => !/^(test|e2e|node_modules|bin)([\\/]|$)/.test(relative(from, p)) });
  if (kind === 'rust') { mkdirSync(`${to}/bin`, { recursive: true }); copyFileSync(exe, `${to}/bin/terrarium-harness.exe`); }
  harness[kind] = to;
}

const DATES = { GIT_AUTHOR_DATE: '2026-01-01T00:00:00Z', GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z' };
const git = (cwd, ...a) => execFileSync('git', ['-C', cwd, '-c', 'user.name=t', '-c', 'user.email=t@localhost', '-c', 'core.autocrlf=false', ...a], { encoding: 'utf8', stdio: 'pipe', env: { ...process.env, ...DATES } }).trim();

let cid = 0;
const rc = (n, body) => ({ id: ++cid, user: { login: 'rev' }, body, created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z', html_url: `https://github.com/o/r/issues/${n}#issuecomment-${cid}` });

function fixture(kind) {
  cid = 0;
  const base = `${root}/${kind}/f`;
  const run = `${base}/run`;
  const memo = `${run}/memo`;
  const remote = `${base}/remote.git`;
  mkdirSync(`${run}/issues/.drafts`, { recursive: true });
  mkdirSync(memo, { recursive: true });
  git(memo, 'init', '-q', '-b', 'main');
  writeFileSync(`${memo}/a.txt`, 'a\n');
  writeFileSync(`${memo}/ok.test.mjs`, "import { test } from 'node:test';\ntest('ok', () => {});\n");
  git(memo, 'add', '-A');
  git(memo, 'commit', '-q', '-m', 'init');
  const issues = {};
  const tips = {};
  for (const [h, numbers] of [['h1', [1, 2]], ['h2', [3]]]) {
    mkdirSync(`${run}/handoffs/${h}`, { recursive: true });
    for (const n of numbers) {
      git(memo, 'checkout', '-q', '-b', `${h}/issue-${n}`, 'main');
      writeFileSync(`${memo}/f${n}.txt`, `${n}\n`);
      git(memo, 'add', '-A');
      git(memo, 'commit', '-q', '-m', `이슈 #${n}`);
      tips[n] = git(memo, 'rev-parse', 'HEAD');
      issues[n] = { body: '## 목표\nx\n\n## 의존하는 이슈\n없음\n\n## 참고 자료 위치\ny\n', labels: ['리뷰대기'], comments: [rc(n, `## 결과 보고서 (이슈 #${n})\n\n커밋 해시: ${tips[n]}\n`), rc(n, `## 리뷰어 판정: 허용\n\n허용된 커밋: ${tips[n]}\n이유`)] };
    }
    git(memo, 'checkout', '-q', '-b', `integration/${h}`, 'main');
    for (const n of numbers) git(memo, 'merge', '-q', '--no-ff', `${h}/issue-${n}`, '-m', `통합: 이슈 #${n}`);
    git(memo, 'checkout', '-q', 'main');
  }
  git(base, 'clone', '-q', '--bare', memo, remote);
  for (const b of git(remote, 'for-each-ref', '--format=%(refname:lstrip=2)', 'refs/heads/').split('\n')) if (b && b !== 'main') git(remote, 'update-ref', '-d', `refs/heads/${b}`);
  writeFileSync(`${run}/harness.json`, JSON.stringify({ designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: memo, projectName: 'memo', worktrees: `${run}/worktrees`, harnessDir: harness[kind], runDir: run, targetRepo: 'owner/app', targetRemote: remote }));
  const stateFile = `${base}/gh-state.json`;
  writeFileSync(stateFile, JSON.stringify({ remote, designated: 'o/r', target: 'owner/app', issues, ci: {}, workflows: true, prs: [], runs: [], calls: [] }));
  const env = { ...process.env, HARNESS_RUN_DIR: run, HARNESS_GH_BIN: FAKE, FAKE_GH_STATE: stateFile, HARNESS_CI_WAIT_MS: '2500', HARNESS_CI_POLL_MS: '50', HARNESS_TRAIN_WAIT_MS: '20000' };
  delete env.HARNESS_FOREGROUND;
  const state = () => JSON.parse(readFileSync(stateFile, 'utf8'));
  const patch = (fn) => { const s = state(); fn(s); writeFileSync(stateFile, JSON.stringify(s)); };
  return { base, run, memo, remote, env, tips, state, patch };
}

function scenario(kind) {
  const f = fixture(kind);
  const steps = [];
  const names = new Map();
  const remember = () => {
    for (const cwd of [f.remote, f.memo]) for (const line of git(cwd, 'log', '--all', '--format=%H %T %s').split('\n')) { const [h, t, ...s] = line.split(' '); names.set(h, `<${t.slice(0, 8)}:${s.join(' ')}>`); }
  };
  remember();
  const call = (command, ...argv) => {
    const r = spawnSync(process.execPath, [`${harness[kind]}/operator/${command}.mjs`, ...argv], { env: f.env, encoding: 'utf8', timeout: 300_000 });
    const record = `${f.run}/handoffs/last-wait-${command === 'run-train' ? 'train' : 'push'}.json`;
    steps.push({ command: `${command} ${argv.join(' ')}`, code: r.status, out: r.stdout.trim().split('\n'), err: r.stderr.trim(), record: existsSync(record) ? JSON.parse(readFileSync(record, 'utf8')) : null });
    remember();
  };
  const push = (b) => call('push-branch', '--branch', b);
  push('h1/issue-1');
  f.patch((s) => { s.ci['h1/issue-2'] = 'pending'; });
  push('h1/issue-2');
  f.patch((s) => { s.ci['h1/issue-2'] = 'pass'; });
  push('integration/h1');
  // 2번을 반려로 바꾸면 통합 브랜치를 다시 만들어 예상 끝을 걸고 덮는다
  f.patch((s) => { s.issues[2].comments.push(rc(2, '## 리뷰어 판정: 거부\n\n이유: 완료 기준 2 미충족')); });
  push('integration/h1');
  call('run-train', '--handoffs', 'h2');
  call('run-train', '--handoffs', 'h1');
  f.patch((s) => { s.ci['h2/issue-3'] = 'fail'; });
  push('h2/issue-3');
  f.patch((s) => { s.ci['h2/issue-3'] = 'pass'; s.trainFail = ['h2']; });
  push('h2/issue-3');
  push('integration/h2');
  call('run-train', '--handoffs', 'h2');
  push('main');

  const read = (p) => (existsSync(p) ? readFileSync(p, 'utf8') : null);
  const history = (cwd) => {
    const refs = git(cwd, 'for-each-ref', '--format=%(refname)', 'refs/heads/').split('\n').sort();
    return Object.fromEntries(refs.map((ref) => [ref.replace(/train\/\d{8}-/, 'train/D-'), git(cwd, 'log', '--topo-order', '--format=%P|%T|%s', ref).split('\n')]));
  };
  const remote = history(f.remote);
  const local = history(f.memo);
  const records = {};
  for (const h of ['h1', 'h2']) for (const name of readdirSync(`${f.run}/handoffs/${h}`).sort()) records[`${h}/${name}`] = read(`${f.run}/handoffs/${h}/${name}`).split('\n');
  const s = f.state();
  const calls = s.calls.filter((c, i) => JSON.stringify(c) !== JSON.stringify(s.calls[i - 1]));
  let text = JSON.stringify({ steps, remote, local, records, issues: s.issues, prs: s.prs, deleted: s.deleted, calls }, null, 1);
  for (const [from, to] of [[f.base, '<F>'], [harness[kind], '<H>']]) for (const v of [from, from.replace(/\//g, '\\\\')]) text = text.split(v).join(to);
  for (const [h, name] of names) text = text.split(h).join(name).split(h.slice(0, 12)).join(name);
  return text
    .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z/g, '<T>')
    .replace(/request=[0-9a-f]{12}/g, 'request=<R>').replace(/\[[0-9a-f]{12}\]|(?<=harness-train )[0-9a-f]{12}/g, '<R>')
    .replace(/"token": "[0-9a-f]{12}"/g, '"token": "<K>"')
    .replace(/train\/\d{8}-/g, 'train/D-');
}

let failed = 0;
try {
  const node = scenario('node');
  const rust = scenario('rust');
  const got = JSON.parse(node);
  for (const s of got.steps) console.log(`${s.code} ${s.command} → ${(s.out.join(' ') + s.err).slice(0, 150)}`);
  const codes = got.steps.map((s) => s.code).join(',');
  const meant = got.steps[3].out.join('').includes('"pushed":"forced"') && got.steps[5].out.join('').includes('"ci":"pass"') && got.steps[1].code === 5;
  if (!meant) { failed++; console.log(`기준 실행이 의도한 경로가 아닙니다(종료 코드 ${codes})`); }
  if (node !== rust) {
    failed++;
    const a = node.split('\n');
    const b = rust.split('\n');
    let shown = 0;
    for (let i = 0; i < Math.max(a.length, b.length) && shown < 8; i++) if (a[i] !== b[i]) { shown++; console.log(`  줄 ${i + 1}\n    Node ${String(a[i]).slice(0, 300)}\n    Rust ${String(b[i]).slice(0, 300)}`); }
  }
} finally {
  try { rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 }); } catch { console.log(`임시 폴더를 지우지 못했습니다: ${root}`); }
}
console.log(failed ? `올리기·트레인 대조: 다름·문제 ${failed}` : '올리기·트레인 대조: 같음');
process.exit(failed ? 1 : 0);
