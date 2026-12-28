// Rust 껍데기의 시험을 한 번에 돌린다. cargo와 MinGW dlltool이 PATH에 있어야 하고 app/node_modules가 있어야 한다.
//   node rust/shell/test/run.mjs
// 앱 창이 화면에 뜬다. 임시 앱 데이터만 쓴다.
import { copyFileSync, mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const shell = resolve(here, '..');
const root = resolve(shell, '..', '..');
const release = join(shell, 'target', 'release');
const exe = join(release, 'Terrarium.exe');
const failed = [];
const step = (name, command, args, cwd = root) => {
  console.log(`\n== ${name}`);
  const r = spawnSync(command, args, { cwd, stdio: 'inherit', timeout: 600000 });
  if (r.status !== 0) failed.push(name);
  return r.status === 0;
};
const node = (name, file, ...args) => step(name, process.execPath, [join(here, file), ...args]);

if (!step('빌드(testhooks)', 'cargo', ['build', '--release', '--features', 'testhooks'], shell)) process.exit(1);
const loader = readdirSync(join(release, 'build'), { recursive: true }).find((p) => p.includes('webview2-com-sys') && p.endsWith(join('out', 'x64', 'WebView2Loader.dll')));
copyFileSync(join(release, 'build', loader), join(release, 'WebView2Loader.dll'));
step('단위 시험', 'cargo', ['test', '--release', '--features', 'testhooks'], shell);
step('업데이트 판정 시험', 'cargo', ['test', '--release', '--lib', 'updater'], resolve(shell, '..'));
step('window.terrarium 계약', process.execPath, ['--test', join(here, 'bridge.test.mjs')]);
step('창 시험의 사본에 API 키가 없음', process.execPath, ['--test', join(here, 'isolated.test.mjs')]);
node('스모크', 'smoke.mjs', exe);
node('모든 프로젝트 화면', 'projects.mjs', exe);
node('키 호환', 'keys-compat.mjs', exe);
node('statusline', 'statusline.mjs', exe);
// 배포 빌드가 같은 자리의 실행 파일을 덮어쓰므로 시험용을 옆으로 옮겨 둔다
const hooks = mkdtempSync(join(tmpdir(), 'terrarium-hooks-'));
for (const file of ['Terrarium.exe', 'WebView2Loader.dll']) copyFileSync(join(release, file), join(hooks, file));
if (step('배포 폴더 만들기', process.execPath, [join(root, 'scripts', 'build-shell.mjs')])) {
  node('창·대화상자·배포 폴더', 'window.mjs', join(hooks, 'Terrarium.exe'), join(root, 'app', 'out', 'window'), join(shell, 'dist', 'Terrarium', 'Terrarium.exe'));
}
try { rmSync(hooks, { recursive: true, force: true, maxRetries: 5 }); } catch { /* 잠긴 파일은 두고 간다 */ }
console.log(failed.length ? `\n실패: ${failed.join(', ')}` : '\n모두 통과');
process.exit(failed.length ? 1 : 0);
