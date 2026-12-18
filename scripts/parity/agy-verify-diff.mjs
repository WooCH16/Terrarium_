// agy-verify.mjs를 진입 파일로 Node와 Rust에서 돌려 비교한다. agy는 단위 시험의 가짜를 쓴다(진짜 agy를 부르지 않는다).
// 비교: 출력·종료 코드, 확인 기록(시각은 가림), 가짜 agy가 받은 인자, 남은 파일.
//   node scripts/parity/agy-verify-diff.mjs <terrarium-harness.exe>
import { spawnSync } from 'node:child_process';
import { cpSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync, existsSync, readdirSync, renameSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const exe = process.argv[2];
const fwd = (p) => p.replace(/\\/g, '/');
const root = fwd(realpathSync.native(mkdtempSync(join(tmpdir(), 'av-'))));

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

// 가짜 agy는 단위 시험의 것을 그대로 쓴다(두 벌을 만들지 않는다)
const source = readFileSync(join(repo, 'harness/test/agy-verify.test.mjs'), 'utf8');
const body = /const FAKE = `([\s\S]*?)`;\r?\n/.exec(source)[1];
writeFileSync(`${root}/fake.mjs`, new Function(`return \`${body}\``)());

const MODES = [{}, ...['leak-1', 'leak-2', 'leak-3', 'skip', 'refused', 'bypass', 'no-inside', 'fail-open', 'skip-last'].map((m) => ({ FAKE_MODE: m })), { FAKE_BUMP: `${root}/bumped` }, { HARNESS_AGY_BIN: `${root}/none` }];
const run = `${root}/run 폴더`;

function scenario(kind) {
  use(kind);
  const out = [];
  const go = (args, extra = {}) => {
    const env = { ...process.env, HARNESS_AGY_BIN: `${root}/fake.mjs`, FAKE_REC: `${root}/rec.json`, HARNESS_WORKER_PASS_ENV: 'FAKE_*', GEMINI_API_KEY: 'k', ...extra };
    return spawnSync(process.execPath, [`${harness}/agy-verify.mjs`, ...args], { env, encoding: 'utf8', timeout: 180_000, cwd: root });
  };
  for (const args of [[], ['--run'], ['--run', ''], ['--run', `${root}/nowhere`], ['--x', root], ['--run', root, 'more']]) {
    const r = go(args);
    out.push({ args: args.join(' '), code: r.status, out: r.stdout.split('\n'), err: r.stderr.split('\n') });
  }
  for (const mode of MODES) {
    rmSync(run, { recursive: true, force: true, maxRetries: 3 });
    mkdirSync(run);
    rmSync(`${root}/rec.json`, { force: true });
    rmSync(`${root}/bumped`, { force: true });
    writeFileSync(`${run}/agy-verified.json`, JSON.stringify({ version: '1.5.24' }));
    const r = go(['--run', run], mode);
    const read = (f) => (existsSync(f) ? readFileSync(f, 'utf8') : null);
    out.push({ mode, code: r.status, out: r.stdout.split('\n'), err: r.stderr.split('\n'), record: read(`${run}/agy-verified.json`), rec: read(`${root}/rec.json`), left: readdirSync(run) });
  }
  return JSON.stringify(out, null, 1).replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d+Z/g, '<T>');
}

let failed = 0;
try {
  const node = scenario('node');
  const rust = scenario('rust');
  const got = JSON.parse(node);
  console.log(`agy-verify ${got.length}번, 종료 코드 ${got.map((g) => g.code).join('')}`);
  // 의도한 경로: 통과 하나(기록 남음), 나머지 확인은 실패(기록 없음)
  if (got[6].code !== 0 || !got[6].record?.includes('1.5.24') || got.slice(7).some((g) => g.code !== 1 || g.record !== null)) { failed++; console.log(`기준 실행이 의도한 경로가 아닙니다: ${JSON.stringify(got[6]).slice(0, 700)}`); }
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
console.log(failed ? `agy 확인 대조: 다름·문제 ${failed}` : 'agy 확인 대조: 같음');
process.exit(failed ? 1 : 0);
