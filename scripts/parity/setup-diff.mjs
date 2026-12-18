// setup.mjs를 진입 파일로 Node와 Rust에서 같은 경로에 차례로 돌려, 출력·종료 코드·gh 호출·만든 폴더 전체를 비교한다.
// 가짜 gh와 로컬 bare 저장소만 쓴다. 끝에 서로가 만든 실행 폴더를 --refresh --check 한다(바뀌는 파일이 없어야 한다).
// 터미널 질문(워크플로를 넣을까요)은 입력이 터미널일 때만 떠서 여기서는 보지 않는다.
//   node scripts/parity/setup-diff.mjs <terrarium-harness.exe>
import { spawnSync, execFileSync } from 'node:child_process';
import { cpSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync, existsSync, readdirSync, statSync, renameSync, appendFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const exe = process.argv[2];
const fwd = (p) => p.replace(/\\/g, '/');
const root = fwd(realpathSync.native(mkdtempSync(join(tmpdir(), 'sd-'))));

const harness = `${root}/harness`;
cpSync(join(repo, 'harness'), harness, { recursive: true, filter: (p) => !/^(test|e2e|node_modules|bin)([\\/]|$)/.test(relative(join(repo, 'harness'), p)) });
mkdirSync(`${harness}/bin`);
copyFileSync(exe, `${harness}/bin/off.exe`);
let current = 'node';
const use = (kind) => {
  if (kind === current) return;
  const [on, off] = [`${harness}/bin/terrarium-harness.exe`, `${harness}/bin/off.exe`];
  if (kind === 'rust') renameSync(off, on); else renameSync(on, off);
  current = kind;
};

const FAKE_GH = String.raw`
import { readFileSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
const a = process.argv.slice(2);
const S = JSON.parse(readFileSync(process.env.FAKE_GH_STATE, 'utf8'));
S.calls.push(a);
const end = (out = '', code = 0, err = '') => { writeFileSync(process.env.FAKE_GH_STATE, JSON.stringify(S)); if (out) process.stdout.write(out); if (err) process.stderr.write(err); process.exit(code); };
const at = (f) => a[a.indexOf(f) + 1];
if (S.broken) end('', 1, 'error connecting to api.github.com\n');
if (a[0] === 'api' && a[1] === 'user') end(S.noLogin ? '' : 'someone\n', S.noLogin ? 1 : 0, S.noLogin ? 'not logged in\n' : '');
if (a[0] === 'repo' && a[1] === 'view') {
  const r = S.repos[a[2]];
  if (!r) end('', 1, "GraphQL: Could not resolve to a Repository with the name '" + a[2] + "'. (repository)\n");
  end(a.includes('-q') ? r.visibility + '\n' : JSON.stringify({ visibility: r.visibility, description: r.description }));
}
if (a[0] === 'repo' && a[1] === 'create') {
  if (S.noCreate) end('', 1, 'HTTP 403\n');
  S.repos[a[2]] = { visibility: 'PRIVATE', description: a.includes('--description') ? at('--description') : '' };
  end('');
}
if (a[0] === 'repo' && a[1] === 'clone') { execFileSync('git', ['init', '-q', '-b', 'main', a[3]], { stdio: 'pipe' }); execFileSync('git', ['-C', a[3], 'remote', 'add', 'origin', S.issuesRemote], { stdio: 'pipe' }); end(''); }
if (a[0] === 'label') end('');
if (a[0] === 'pr' && a[1] === 'create') end('Creating pull request\nhttps://github.com/owner/app/pull/1\n');
end('', 1, 'unknown call\n');
`;
writeFileSync(`${root}/fake-gh.mjs`, FAKE_GH);

const DATES = { GIT_AUTHOR_DATE: '2026-01-01T00:00:00Z', GIT_COMMITTER_DATE: '2026-01-01T00:00:00Z' };
const git = (cwd, ...a) => execFileSync('git', ['-C', cwd, '-c', 'user.name=t', '-c', 'user.email=t@localhost', ...a], { encoding: 'utf8', stdio: 'pipe', env: { ...process.env, ...DATES } }).trim();

const W = `${root}/w`;
function world() {
  rmSync(W, { recursive: true, force: true, maxRetries: 5 });
  mkdirSync(`${W}/x`, { recursive: true });
  for (const [dir, file] of [[`${W}/src/app`, 'a'], [`${W}/other/app`, 'b'], [`${W}/src/logs`, 'c'], [`${W}/src/has space`, 'd']]) {
    mkdirSync(dir, { recursive: true });
    git(dir, 'init', '-q', '-b', 'main');
    writeFileSync(`${dir}/${file}.txt`, `${file}\n`);
    git(dir, 'add', '-A');
    git(dir, 'commit', '-q', '-m', 'init');
  }
  git(`${W}/x`, 'init', '-q', '-b', 'other');
  git(W, 'clone', '-q', '--bare', `${W}/src/app`, `${W}/app.git`);
  git(W, 'init', '-q', '--bare', '-b', 'main', `${W}/issues.git`);
  writeFileSync(`${W}/gh.json`, JSON.stringify({ calls: [], issuesRemote: `${W}/issues.git`, repos: { 'o/r': { visibility: 'PRIVATE', description: '' }, 'o/public': { visibility: 'PUBLIC', description: '' } } }));
}
const patch = (fn) => { const s = JSON.parse(readFileSync(`${W}/gh.json`, 'utf8')); fn(s); writeFileSync(`${W}/gh.json`, JSON.stringify(s)); };

const env = { ...process.env, ...DATES, HARNESS_GH_BIN: `${root}/fake-gh.mjs`, FAKE_GH_STATE: `${W}/gh.json` };
for (const k of Object.keys(env)) if (/^HARNESS_(GUARD|JOB|RUN)/i.test(k)) delete env[k];
const setup = (args, extra = {}) => {
  const r = spawnSync(process.execPath, [`${harness}/setup.mjs`, ...args], { env: { ...env, ...extra }, encoding: 'utf8', input: '', cwd: W, timeout: 300_000 });
  // 원본이 잡지 않는 실패는 Node가 스택 추적을 낸다: 오류의 첫 줄만 견준다
  const err = r.stderr.split('\n').map((l) => l.replace(/\r$/, ''));
  const crash = err.find((l) => l.startsWith('Error: Command failed'));
  return { args: args.join(' '), code: r.status, out: r.stdout.split('\n'), err: crash ? [crash] : err };
};

function tree(dir, at = dir, out = {}) {
  if (!existsSync(at)) return out;
  for (const name of readdirSync(at).sort()) {
    const path = `${at}/${name}`;
    const rel = fwd(relative(dir, path)).replace(/\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d-\d+Z/, '<T>');
    if (name === '.git') {
      // 저장소 안은 커밋(트리·메시지·작성자)과 설정의 이름만 본다
      const log = spawnSync('git', ['-C', at, 'log', '--format=%T|%an|%ae|%s', '--all'], { encoding: 'utf8' }).stdout;
      const conf = spawnSync('git', ['-C', at, 'config', '--local', '--list'], { encoding: 'utf8' }).stdout.split('\n').filter((l) => /^(user|remote)\./.test(l));
      out[rel] = [log, conf];
    } else if (statSync(path).isDirectory()) { out[`${rel}/`] = ''; tree(dir, path, out); } else out[rel] = readFileSync(path, 'utf8');
  }
  return out;
}

function scenario(kind) {
  use(kind);
  world();
  const steps = [];
  const step = (args, extra) => steps.push(setup(args, extra));
  const R = (n) => `${W}/run${n}`;
  const T = ['--target-repo', 'owner/app', '--target-remote', `${W}/app.git`];
  // 사용법 오류: 아무것도 쓰지 않는다
  for (const args of [[], ['--run'], ['--run', ''], ['--run', R(0)].concat('--project'), ['--run', R(0), '--repo'], ['--run', R(0), '--repo', 'bad'], ['--run', R(0), '--repo', 'o/r.git'], ['--run', R(0), '--repo', 'o/r', '--check'], ['--run', R(0), '--repo', 'o/r', '--backup'],
    ['--run', R(0), '--repo', 'o/r', '--create-repo', '--no-clone'], ['--run', R(0), '--repo', 'o/r', '--create-repo', '--refresh'], ['--run', R(0), '--no-clone'], ['--run', R(0), '--repo', 'o/r', '--add-workflows', '--no-workflows'], ['--run', R(0), '--repo', 'o/r', '--target-repo', 'nope'],
    ['--run', R(0), '--repo', 'o/r', '--target-remote', 'x'], ['--run', R(0), '--repo', 'o/r', ...T.slice(0, 2), '--target-remote', '-x'], ['--run', R(0), '--repo', 'o/r', ...T.slice(0, 2), '--target-remote', 'a b'], ['--run', R(0), '--repo', 'o/r', '--test-command', "a'b"], ['--run', R(0), '--repo', 'o/r', '--test-command', ' '],
    ['--run', R(0), '--repo', 'o/r', '--test-command', 'x'.repeat(201)], ['--run', R(0), '--repo', 'o/r', '--ci-workflow', '../x.yml'], ['--run', `${W}/src`, '--repo', 'o/r', '--no-clone'], ['--run', R(0), '--repo', 'o/r', '--project', `${W}/nowhere`], ['--run', R(0), '--repo', 'o/r', '--project', `${W}/x`], ['--run', R(0), '--repo', 'o/r', '--project', `${W}/src/logs`], ['--run', R(0), '--repo', 'o/r', '--project', `${W}/src/has space`]]) step(args);
  // 시험용 메모 프로그램, 갱신
  step(['--run', R(1), '--repo', 'o/r', '--no-clone']);
  step(['--run', R(1), '--refresh', '--check']);
  appendFileSync(`${R(1)}/CLAUDE.md`, 'edited\n');
  writeFileSync(`${R(1)}/.claude/settings.json`, readFileSync(`${R(1)}/.claude/settings.json`, 'utf8').replace(/\n/g, '\r\n'));
  step(['--run', R(1), '--refresh', '--check']);
  step(['--run', R(1), '--refresh', '--backup']);
  step(['--run', R(1), '--refresh', '--repo', 'o/other']);
  step(['--run', R(1), '--refresh', '--project', `${W}/src/app`]);
  step(['--run', R(1), '--refresh', ...T]);
  step(['--run', R(1), '--refresh', '--target-repo', 'owner/else']);
  step(['--run', R(1), '--refresh', '--advisor-stub']);
  step(['--run', 'run1', '--refresh', '--check'], { HARNESS_GUARD_BIN: exe });
  // 대상 프로젝트를 지정하고 비공개 저장소에 연결
  step(['--run', R(2), '--repo', 'o/r', '--project', `${W}/src/app`, ...T, '--no-workflows']);
  // 지정 저장소 확인
  step(['--run', R(3), '--repo', 'o/missing']);
  step(['--run', R(3), '--repo', 'o/public']);
  patch((s) => { s.noCreate = true; });
  step(['--run', R(3), '--repo', 'o/missing', '--create-repo']);
  step(['--run', R(3), '--project', `${W}/src/app`]);
  patch((s) => { s.noCreate = false; s.broken = true; });
  step(['--run', R(3), '--repo', 'o/r']);
  step(['--run', R(3), '--project', `${W}/src/app`]);
  patch((s) => { s.broken = false; s.noLogin = true; });
  step(['--run', R(3)]);
  patch((s) => { s.noLogin = false; });
  step(['--run', R(3), '--repo', 'o/new', '--create-repo']);
  // 이름 짓기: 처음, 같은 폴더 다시, 이름만 같은 다른 폴더, 예시, 공개 저장소
  step(['--run', R(4), '--project', `${W}/src/app`]);
  step(['--run', R(5), '--project', `${W}/src/app`]);
  step(['--run', R(6), '--project', `${W}/other/app`]);
  step(['--run', R(7)]);
  patch((s) => { s.repos['someone/harness-issues-app'].visibility = 'PUBLIC'; });
  step(['--run', R(8), '--project', `${W}/src/app`]);
  // 워크플로 넣기
  step(['--run', R(9), '--repo', 'o/r', '--no-clone', ...T, '--add-workflows', '--test-command', 'pnpm test $& x']);
  step(['--run', R(9), '--refresh', '--add-workflows']);
  step(['--run', R(10), '--repo', 'o/r', '--no-clone', '--target-repo', 'owner/app', '--target-remote', `${W}/none.git`, '--add-workflows']);
  step(['--run', R(11), '--repo', 'o/r', '--no-clone', ...T]);
  step(['--run', R(12), '--repo', 'o/r', '--no-clone', '--add-workflows']);
  git(W, '-C', `${W}/app.git`, 'update-ref', '-d', 'refs/heads/harness/add-workflows');
  step(['--run', R(13), '--repo', 'o/r', '--no-clone', ...T, '--add-workflows', '--ci-workflow', 'ci.yml']);

  const result = { steps };
  for (let i = 0; i <= 13; i++) result[`run${i}`] = tree(R(i));
  result.remote = spawnSync('git', ['-C', `${W}/app.git`, 'log', '--all', '--format=%T|%an|%s'], { encoding: 'utf8' }).stdout;
  for (const name of ['harness-issue-pr.yml', 'harness-handoff-pr.yml', 'harness-train.yml', 'harness-ci.yml']) result[name] = spawnSync('git', ['-C', `${W}/app.git`, 'show', `refs/heads/harness/add-workflows:.github/workflows/${name}`], { encoding: 'utf8' }).stdout;
  result.issues = spawnSync('git', ['-C', `${W}/issues.git`, 'log', '--all', '--format=%T|%an|%s'], { encoding: 'utf8' }).stdout;
  result.gh = JSON.parse(readFileSync(`${W}/gh.json`, 'utf8'));
  return JSON.stringify(result, null, 1).replace(/harness-workflows-[A-Za-z0-9_-]+/g, 'harness-workflows-<R>').replace(/\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d-\d+Z/g, '<T>');
}

let failed = 0;
let checked = 0;
try {
  const node = scenario('node');
  const rust = scenario('rust');
  const got = JSON.parse(node);
  checked = got.steps.length;
  const codes = got.steps.reduce((m, s) => ({ ...m, [s.code]: (m[s.code] ?? 0) + 1 }), {});
  console.log(`setup ${checked}번(종료 코드별 ${JSON.stringify(codes)}), gh 호출 ${got.gh.calls.length}번`);
  // 의도한 경로를 지났는가
  for (const [what, ok] of [['워크플로 PR', node.includes('PR 하나를 만들었다')], ['있는 저장소', node.includes('있는 저장소를 씁니다')], ['둘째 이름', node.includes('harness-issues-app-2')], ['백업', node.includes('백업: ')], ['갱신 확인', node.includes('{\\"changed\\":[\\"CLAUDE.md\\"]}')], ['초기 문서 push', got.issues.includes('초기 문서')]]) {
    if (!ok) { failed++; console.log(`기준 실행이 ${what} 경로를 지나지 않았습니다`); }
  }
  if (node !== rust) {
    failed++;
    const a = node.split('\n');
    const b = rust.split('\n');
    let shown = 0;
    for (let i = 0; i < Math.max(a.length, b.length) && shown < 10; i++) if (a[i] !== b[i]) { shown++; console.log(`  줄 ${i + 1}\n    Node ${String(a[i]).slice(0, 300)}\n    Rust ${String(b[i]).slice(0, 300)}`); }
  }
  // 서로가 만든 폴더를 갱신 확인하면 바뀌는 파일이 없어야 한다
  for (const [maker, checker] of [['node', 'rust'], ['rust', 'node']]) {
    use(maker);
    world();
    setup(['--run', `${W}/cross`, '--repo', 'o/r', '--project', `${W}/src/app`, '--target-repo', 'owner/app', '--no-workflows']);
    use(checker);
    const r = setup(['--run', `${W}/cross`, '--refresh', '--check']);
    if (r.code !== 0 || r.out[0] !== '{"changed":[]}') { failed++; console.log(`${maker}가 만든 폴더를 ${checker}가 다르게 봅니다: ${r.code} ${r.out[0]} ${r.err.join(' ').slice(0, 200)}`); }
  }
} finally {
  try { rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 }); } catch { console.log(`임시 폴더를 지우지 못했습니다: ${root}`); }
}
console.log(failed ? `설치 대조: 다름·문제 ${failed}` : '설치 대조: 같음');
process.exit(failed ? 1 : 0);
