// merge-adapter-enqueue → run-reflect를 진짜 git 저장소, 진짜 node --test, 가짜 gh로 Node와 Rust 진입 파일에서 돌려 비교한다.
// 비교: 출력·종료 코드, gh 호출, main·통합 브랜치의 커밋(트리·부모·작성자·메시지), 시험 자식이 받은 환경 변수 이름, 남은 프로세스.
//   node scripts/parity/merge-diff.mjs <terrarium-harness.exe>
import { spawnSync, execFileSync } from 'node:child_process';
import { cpSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const exe = process.argv[2];
const fwd = (p) => p.replace(/\\/g, '/');
const root = fwd(realpathSync.native(mkdtempSync(join(tmpdir(), 'md-'))));

const harness = {};
for (const kind of ['node', 'rust']) {
  const to = `${root}/${kind}/harness`;
  const from = join(repo, 'harness');
  cpSync(from, to, { recursive: true, filter: (p) => !/^(test|e2e|node_modules|bin)([\\/]|$)/.test(relative(from, p)) });
  if (kind === 'rust') { mkdirSync(`${to}/bin`, { recursive: true }); copyFileSync(exe, `${to}/bin/terrarium-harness.exe`); }
  harness[kind] = to;
}

const FAKE_GH = String.raw`
import { readFileSync, writeFileSync, appendFileSync } from 'node:fs';
const a = process.argv.slice(2);
const file = process.env.FAKE_ISSUES;
const issues = JSON.parse(readFileSync(file, 'utf8'));
const at = (flag) => a[a.indexOf(flag) + 1];
appendFileSync(process.env.FAKE_GH_LOG, JSON.stringify(a) + '\n');
if (a[0] === 'api') {
  const n = /issues\/(\d+)\/comments/.exec(a[1])[1];
  console.log(JSON.stringify(issues[n].comments));
} else if (a[0] === 'issue' && a[1] === 'view') {
  const i = issues[a[2]];
  const want = at('--json').split(',');
  console.log(JSON.stringify(Object.fromEntries(want.map((k) => [k, i[k]]))));
} else if (a[0] === 'issue' && a[1] === 'edit') {
  const i = issues[a[2]];
  let labels = i.labels.map((l) => l.name);
  for (let k = 0; k < a.length; k++) {
    if (a[k] === '--add-label') labels.push(a[k + 1]);
    if (a[k] === '--remove-label') labels = labels.filter((x) => x !== a[k + 1]);
  }
  i.labels = [...new Set(labels)].map((name) => ({ name }));
  writeFileSync(file, JSON.stringify(issues));
}
`;
writeFileSync(`${root}/fake-gh.mjs`, FAKE_GH);

const ID = ['-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'core.autocrlf=false'];
function fixture(kind) {
  const base = `${root}/${kind}/f`;
  const run = `${base}/run`;
  const target = `${base}/target`;
  mkdirSync(`${run}/handoffs/h1`, { recursive: true });
  mkdirSync(target, { recursive: true });
  const git = (...a) => execFileSync('git', ['-C', target, ...ID, ...a], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, GIT_AUTHOR_DATE: '2026-01-01T00:00:00Z', GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z' } }).trim();
  const commit = (files, message) => {
    for (const [name, body] of Object.entries(files)) writeFileSync(`${target}/${name}`, body);
    git('add', '-A'); git('commit', '-q', '-m', message);
    return git('rev-parse', 'HEAD');
  };
  const pass = (n) => `import { test } from 'node:test';\ntest('t${n}', () => {});\n`;
  git('init', '-q', '-b', 'main');
  commit({ 'README.md': 'hi\n', 'base.test.mjs': pass(0) }, 'init');
  const sha = {};
  const branch = (n, files) => { git('checkout', '-q', '-b', `h1/issue-${n}`, 'main'); sha[n] = commit(files, `work ${n}`); git('checkout', '-q', 'main'); };
  // 7: 통과하고 시험 자식의 환경 이름을 남긴다. 8: 시험 실패. 9: 7과 충돌. 10: 분리한 자손을 남긴다
  branch(7, { 'feature.txt': 'seven\n', 'seen.test.mjs': `import { test } from 'node:test';\nimport { writeFileSync } from 'node:fs';\ntest('env', () => { writeFileSync("../../../../env-names.json", JSON.stringify(Object.keys(process.env).map((k) => k.toUpperCase()).filter((k) => !k.startsWith('NODE_')).sort())); });\n` });
  branch(8, { 'bad.test.mjs': "import { test } from 'node:test';\ntest('bad', () => { throw new Error('x'); });\n" });
  branch(9, { 'feature.txt': 'nine\n' });
  branch(10, { 'ten.txt': 'ten\n', 'orphan.test.mjs': `import { test } from 'node:test';\nimport { spawn } from 'node:child_process';\nimport { appendFileSync } from 'node:fs';\ntest('orphan', () => { const c = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 90000)'], { detached: true, stdio: 'ignore' }); c.unref(); appendFileSync("../../../../orphans", c.pid + '\\n'); });\n` });
  const issues = {};
  for (const n of [7, 8, 9, 10]) {
    issues[n] = { number: n, title: `t${n}`, state: 'OPEN', url: `https://github.com/o/r/issues/${n}`, labels: [{ name: '진행중' }], body: n === 10 ? '## 의존하는 이슈\n#7\n' : '## 의존하는 이슈\n없음\n', comments: [] };
  }
  writeFileSync(`${base}/issues.json`, JSON.stringify(issues));
  writeFileSync(`${run}/harness.json`, JSON.stringify({ harnessDir: harness[kind], designatedRepo: 'o/r', issuesClone: `${base}/issues`, targetProject: target, worktrees: `${run}/worktrees` }));
  const env = {
    ...process.env, HARNESS_RUN_DIR: run, HARNESS_GH_BIN: `${root}/fake-gh.mjs`, FAKE_ISSUES: `${base}/issues.json`, FAKE_GH_LOG: `${base}/gh.log`,
    HARNESS_PROBE_SECRET: 'x', GH_TOKEN: 'x',
  };
  return { base, run, target, env, git, sha };
}

const alive = (pid) => { try { process.kill(pid, 0); return true; } catch (e) { return e.code === 'EPERM'; } };

function scenario(kind) {
  const f = fixture(kind);
  const entry = (command) => {
    const r = spawnSync(process.execPath, [`${harness[kind]}/operator/${command}.mjs`, '--handoff', 'h1'], { env: f.env, encoding: 'utf8', timeout: 300_000 });
    return { code: r.status, out: r.stdout, err: r.stderr };
  };
  const history = (ref) => {
    let out;
    try { out = f.git('log', '--topo-order', '--format=%H%x00%P%x00%T%x00%an%x00%ae%x00%cn%x00%ce%x00%B%x01', ref); } catch { return null; }
    const commits = out.split('\x01').map((c) => c.replace(/^\n/, '')).filter(Boolean).map((c) => c.split('\x00'));
    const name = new Map(commits.map((c) => [c[0], `${c[2].slice(0, 10)}:${c[7].split('\n')[0]}`]));
    return commits.map((c) => ({ parents: c[1].split(' ').filter(Boolean).map((p) => name.get(p)), tree: c[2], who: c.slice(3, 7), message: c[7] }));
  };
  const enqueue = entry('merge-adapter-enqueue');
  const integration = history('integration/h1');
  // 통합에 들어간 이슈에 결과 보고서와 허용 판정을 단다
  const issues = JSON.parse(readFileSync(`${f.base}/issues.json`, 'utf8'));
  let id = 1;
  for (const n of [7, 8, 9, 10]) {
    const body = [`## 결과 보고서\n\n커밋 해시: ${f.sha[n]}\n`, `## 리뷰어 판정: 허용\n\n허용된 커밋: ${f.sha[n]}\n`];
    issues[n].comments = body.map((b) => { const c = id++; return { id: c, user: { login: 'bot' }, body: b, html_url: `https://github.com/o/r/issues/${n}#issuecomment-${c}`, created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z' }; });
  }
  writeFileSync(`${f.base}/issues.json`, JSON.stringify(issues));
  const reflect = entry('run-reflect');
  const result = {
    enqueue, integration, reflect, main: history('main'),
    branches: f.git('branch', '--list', '--format=%(refname:short)'),
    labels: Object.values(JSON.parse(readFileSync(`${f.base}/issues.json`, 'utf8'))).map((i) => [i.number, i.labels.map((l) => l.name)]),
    gh: readFileSync(`${f.base}/gh.log`, 'utf8').trim().split('\n'),
    envNames: existsSync(`${f.base}/env-names.json`) ? JSON.parse(readFileSync(`${f.base}/env-names.json`, 'utf8')) : null,
    orphans: existsSync(`${f.base}/orphans`) ? readFileSync(`${f.base}/orphans`, 'utf8').trim().split('\n').map((p) => (alive(Number(p)) ? '남음' : '정리됨')) : null,
    locked: existsSync(`${f.run}/handoffs/h1/merge.lock`),
  };
  let text = JSON.stringify(result, null, 1);
  for (const [from, to] of [[f.base, '<F>'], [harness[kind], '<H>']]) for (const v of [from, from.replace(/\//g, '\\\\')]) text = text.split(v).join(to);
  return text;
}

let failed = 0;
try {
  const node = scenario('node');
  const rust = scenario('rust');
  const got = JSON.parse(node);
  console.log(`enqueue ${got.enqueue.code}: ${got.enqueue.out.trim().replace(/ \| https\S+/g, '').replace(/\n/g, ' / ')}`);
  console.log(`reflect ${got.reflect.code}: ${got.reflect.out.trim().replace(/ \| https\S+/g, '').replace(/\n/g, ' / ')}`);
  console.log(`main 커밋 ${got.main.length}개, 시험 자식 환경 이름 ${got.envNames?.length ?? '없음'}개, 남긴 자손 ${JSON.stringify(got.orphans)}`);
  if (got.envNames?.some((k) => /^(HARNESS_|GH_|GITHUB_)/.test(k))) { failed++; console.log('시험 자식에게 하네스·GitHub 환경 변수가 갔습니다'); }
  if (!got.orphans?.length || got.orphans.includes('남음') || got.main.length < 4) { failed++; console.log('기준 실행이 의도한 경로가 아닙니다(병합·시험·정리)'); }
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
console.log(failed ? `합치기 대조: 다름·문제 ${failed}` : '합치기 대조: 같음');
process.exit(failed ? 1 : 0);
