// 바뀐 파일을 보고 이 컴퓨터에서 돌릴 검증을 골라 차례로 돌린다. 이 저장소 개발용이며 앱에는 넣지 않는다. 의존성 없이 node만 쓴다.
//   node .claude/skills/verify-change/verify.mjs [--base <기준>] [--plan] [--no-window]
// --base       이 커밋이나 브랜치와 갈라진 뒤 바뀐 것(커밋 전 변경과 새 파일 포함)을 본다. 기본값 origin/WooCH16/beta.
//              이미 통과한 뒤에 더 고쳤으면 통과한 커밋을 준다: 그 뒤에 바뀐 것에 닿는 검증만 돈다.
// --plan       고른 것만 보이고 돌리지 않는다.
// --no-window  앱 창이 뜨는 시험을 뺀다.
// 무엇을 언제 돌릴지는 아래 STEPS에만 적는다. 느린 하네스 시험과 Node 판과의 대조(scripts/parity)는 CI가 돌리므로 넣지 않는다.
// 종료 코드: 0 모두 통과(또는 바뀐 것 없음), 1 실패 있음, 2 인자나 기준이 틀림.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { changedFiles } from '../../../scripts/changed-tests.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const CARGO = /^rust\/(Cargo\.(toml|lock)|build\.rs)$/;
const APP = /^rust\/src\/app\//;
const isHarnessRust = (p) => CARGO.test(p) || (/^rust\/src\//.test(p) && !APP.test(p)); // harness/bin의 실행 파일이 되는 코드

// 차례대로 돈다. when: 바뀐 파일 하나가 이 검증에 닿는가
const STEPS = [
  { id: 'check', title: '문법·링크·문서 목록', when: () => true, args: () => ['scripts/check.js'] },
  { id: 'native', title: '하네스 실행 파일 만들기', cargo: true, when: isHarnessRust, args: () => ['scripts/build-native.mjs'] },
  { id: 'cargo', title: 'Rust 단위 시험과 골든', cargo: true, command: 'cargo', when: (p) => CARGO.test(p) || /^rust\/(src|tests)\//.test(p), args: () => ['test', '--release', '--manifest-path', 'rust/Cargo.toml'] },
  { id: 'licenses', title: '라이선스 고지 다시 만들기(바뀌었으면 함께 커밋)', cargo: true, when: (p) => /^rust\/(shell\/)?Cargo\.lock$/.test(p), args: () => ['scripts/rust-licenses.mjs'] },
  // Rust가 바뀌면 어느 시험에 닿는지 가릴 수 없어 빠른 시험을 모두 돌린다
  { id: 'harness', title: '하네스와 화면 JS 시험(빠른 것)', needs: 'native', when: (p) => isHarnessRust(p) || !(p.startsWith('rust/') || /^[^/]+\.md$/.test(p)), args: (changed, base) => ['scripts/test.mjs', ...(changed.some(isHarnessRust) ? [] : ['--changed', base]), '--fast'] },
  { id: 'window', title: '창 시험(앱 창이 화면에 뜬다. CI는 돌리지 않는다)', cargo: true, window: true, when: (p) => CARGO.test(p) || APP.test(p) || /^(rust\/shell|app\/(tower|renderer))\//.test(p) || p === 'app/package.json', args: () => ['rust/shell/test/run.mjs'] },
];

export function planFor(changed, { base, hasExe = true, window = true }) {
  const steps = [];
  const skipped = [];
  const picked = STEPS.filter((s) => changed.some(s.when));
  if (!hasExe && picked.some((s) => s.needs === 'native') && !picked.some((s) => s.id === 'native')) picked.splice(1, 0, STEPS.find((s) => s.id === 'native'));
  for (const s of picked) {
    if (s.window && !window) { skipped.push(`${s.title}: --no-window`); continue; }
    steps.push({ id: s.id, title: s.title, needs: s.needs, cargo: Boolean(s.cargo), command: s.command ?? process.execPath, args: s.args(changed, base) });
  }
  return { steps, skipped };
}

// 하나가 실패해도 나머지를 돌려 한 번에 다 본다. 기대는 단계가 실패했으면 돌리지 않는다.
export function runPlan({ steps, skipped }, { exec, log, now }) {
  const rows = [];
  const failed = new Set();
  for (const s of steps) {
    if (failed.has(s.needs)) { failed.add(s.id); rows.push(`돌리지 않음 | ${s.title} | 앞 단계(${s.needs}) 실패`); continue; }
    log(`== ${s.title}`);
    const from = now();
    const r = exec(s);
    const seconds = Math.round((now() - from) / 1000);
    if (r.status !== 0) { failed.add(s.id); log(r.tail); }
    rows.push(`${r.status === 0 ? '통과' : `실패(${r.status})`} | ${s.title} | ${seconds}초 | ${r.log}`);
  }
  log(['', '== 결과', ...rows, ...skipped.map((s) => `돌리지 않음 | ${s}`), '느린 하네스 시험과 Node 판과의 대조는 푸시한 뒤 CI가 돌린다.'].join('\n'));
  return failed.size ? 1 : 0;
}

export function parse(argv) {
  const o = { base: 'origin/WooCH16/beta', plan: false, window: true };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--plan') o.plan = true;
    else if (argv[i] === '--no-window') o.window = false;
    else if (argv[i] === '--base' && argv[i + 1] && !argv[i + 1].startsWith('-')) o.base = argv[++i];
    else return null;
  }
  return o;
}

// cargo가 PATH에 없으면 %LOCALAPPDATA%\\terrarium-rust를 쓴다. Windows에서는 Git의 bash를 앞에 둔다(WSL의 bash가 잡히면 bash를 부르는 시험이 실패한다).
function environment() {
  const env = { ...process.env };
  const key = Object.keys(env).find((k) => k.toUpperCase() === 'PATH') ?? 'PATH';
  const front = [];
  if (process.platform === 'win32') {
    const git = spawnSync('git', ['--exec-path'], { encoding: 'utf8' }).stdout?.trim();
    const bin = git ? resolve(git, '..', '..', '..', 'bin') : '';
    if (existsSync(join(bin, 'bash.exe'))) front.push(bin);
  }
  if (spawnSync('cargo', ['--version'], { env }).error) {
    const rust = join(env.LOCALAPPDATA ?? '', 'terrarium-rust');
    if (existsSync(join(rust, 'cargo', 'bin'))) {
      Object.assign(env, { RUSTUP_HOME: join(rust, 'rustup'), CARGO_HOME: join(rust, 'cargo') });
      front.push(join(rust, 'cargo', 'bin'), join(rust, 'mingw', 'bin'));
    }
  }
  env[key] = [...front, env[key]].join(delimiter);
  return env;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const o = parse(process.argv.slice(2));
  if (!o) { console.error('usage: node .claude/skills/verify-change/verify.mjs [--base <기준>] [--plan] [--no-window]'); process.exit(2); }
  process.chdir(root);
  const changed = changedFiles(o.base);
  if (!changed) { console.error(`기준을 찾지 못했습니다: ${o.base}`); process.exit(2); }
  if (!changed.length) { console.log(`${o.base}와 갈라진 뒤 바뀐 파일이 없습니다.`); process.exit(0); }
  const plan = planFor(changed, { base: o.base, window: o.window, hasExe: existsSync('harness/bin/terrarium-harness.exe') });
  console.log(`기준 ${o.base}, 바뀐 파일 ${changed.length}개\n${plan.steps.map((s, i) => `${i + 1}. ${s.title}: ${s.command === process.execPath ? 'node' : s.command} ${s.args.join(' ')}`).join('\n')}${plan.skipped.map((s) => `\n-  돌리지 않음: ${s}`).join('')}`);
  if (o.plan) process.exit(0);
  const env = environment();
  const logs = mkdtempSync(join(tmpdir(), 'terrarium-verify-'));
  const exec = (s) => {
    const r = spawnSync(s.command, s.args, { env, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
    const text = `${r.stdout ?? ''}${r.stderr ?? ''}${r.error ? `\n${r.error.message}` : ''}`;
    const log = join(logs, `${s.id}.log`);
    writeFileSync(log, text);
    return { status: r.status ?? 1, log, tail: text.trimEnd().split('\n').slice(-40).join('\n') };
  };
  process.exit(runPlan(plan, { exec, log: (line) => console.log(line), now: () => Date.now() }));
}
