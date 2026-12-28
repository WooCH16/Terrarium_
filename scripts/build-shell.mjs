// Rust 껍데기 앱을 만들어 그대로 실행되는 폴더(rust/shell/dist/Terrarium/)로 모은다. cargo와 MinGW dlltool이 PATH에 있어야 한다.
//   node scripts/build-shell.mjs [--out <폴더>] [--testhooks]
// 설치 프로그램은 scripts/build-release.mjs가 이 폴더로 만든다. 화면(app/tower, app/renderer)은 그대로 복사한다.
import { execFileSync } from 'node:child_process';
import { cpSync, copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..');
const shell = join(repo, 'rust', 'shell');
const args = process.argv.slice(2);
const out = resolve(args.includes('--out') ? args[args.indexOf('--out') + 1] : join(shell, 'dist', 'Terrarium'));
const hooks = args.includes('--testhooks');

// 컴파일러는 소스의 전체 경로를 실행 파일에 남긴다. 빌드한 컴퓨터의 폴더 이름이 배포 파일에 들어가지 않게 바꿔 적는다(문제 기록 104).
// 오류 기록이 읽는 뒷부분(/rust/src/, /registry/src/)은 그대로 둔다.
const cargoHome = resolve(process.env.CARGO_HOME ?? join(homedir(), '.cargo'));
const env = { ...process.env };
env.CARGO_ENCODED_RUSTFLAGS = [
  ...(env.CARGO_ENCODED_RUSTFLAGS?.split('\x1f') ?? env.RUSTFLAGS?.split(' ') ?? []).filter(Boolean),
  `--remap-path-prefix=${cargoHome}=/cargo`,
  `--remap-path-prefix=${repo}=/terrarium`,
].join('\x1f');

// 배포 폴더의 앱에는 시험용 통로가 컴파일되지 않는다(--testhooks는 설치 연습에서만)
execFileSync('cargo', ['build', '--release', ...(hooks ? ['--features', 'testhooks'] : [])], { cwd: shell, stdio: 'inherit', env });
// 하네스 실행 파일은 모은 폴더에만 넣는다(저장소의 harness/bin에 두면 뒤의 시험이 조용히 Rust로 돈다)
execFileSync('cargo', ['build', '--release', '--bin', 'terrarium-harness'], { cwd: join(repo, 'rust'), stdio: 'inherit', env });

const release = join(shell, 'target', 'release');
// GNU 타깃은 WebView2Loader.dll을 묶지 못해 실행 파일 옆에 둔다
const loader = readdirSync(join(release, 'build'), { recursive: true }).find((p) => p.includes('webview2-com-sys') && p.endsWith(join('out', 'x64', 'WebView2Loader.dll')));
if (!loader) throw new Error('WebView2Loader.dll을 찾지 못했습니다');
copyFileSync(join(release, 'build', loader), join(release, 'WebView2Loader.dll'));

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
for (const file of ['Terrarium.exe', 'WebView2Loader.dll']) copyFileSync(join(release, file), join(out, file));

const app = join(out, 'resources', 'app');
for (const part of ['package.json', 'tower', 'renderer', 'node_modules/react', 'node_modules/react-dom', 'node_modules/@fontsource', 'node_modules/@xterm']) {
  const from = join(repo, 'app', part);
  if (!existsSync(from)) throw new Error(`없음: app/${part} (app/에서 npm ci를 먼저 돌리세요)`);
  cpSync(from, join(app, part), { recursive: true, dereference: true });
}

// 시험과 개발 도구는 싣지 않는다. bin/은 여기서 거르고 방금 만든 실행 파일만 넣는다(진입 파일은 실행 파일이 없으면 닫힌다: 결정 8-77).
const harness = join(repo, 'harness');
const skipped = (path) => {
  const parts = relative(harness, path).split(sep);
  const name = parts.at(-1);
  return parts[0] === 'test' || parts[0] === 'bin' || parts[0] === 'e2e' || (parts[0] === 'stubs' && name.endsWith('.mjs')) || parts.includes('node_modules') || name === '.env' || name.startsWith('.env.') || name.endsWith('.log');
};
cpSync(harness, join(out, 'resources', 'harness'), { recursive: true, filter: (from) => !skipped(from) });
mkdirSync(join(out, 'resources', 'harness', 'bin'), { recursive: true });
copyFileSync(join(repo, 'rust', 'target', 'release', 'terrarium-harness.exe'), join(out, 'resources', 'harness', 'bin', 'terrarium-harness.exe'));
copyFileSync(join(repo, 'THIRD_PARTY_NOTICES.md'), join(out, 'resources', 'THIRD_PARTY_NOTICES.md'));
copyFileSync(join(repo, 'rust', 'THIRD_PARTY_LICENSES.txt'), join(out, 'resources', 'THIRD_PARTY_LICENSES.txt'));
for (const file of ['Terrarium.exe', join('resources', 'harness', 'bin', 'terrarium-harness.exe')]) {
  const text = readFileSync(join(out, file), 'latin1').replaceAll('\\', '/').toLowerCase();
  for (const dir of [homedir(), repo, cargoHome]) {
    if (text.includes(Buffer.from(dir.replaceAll('\\', '/')).toString('latin1').toLowerCase())) throw new Error(`${file}에 이 컴퓨터의 폴더 경로가 들어 있습니다. 배포하지 않습니다.`);
  }
}
console.log(`만들었습니다: ${out}`);
