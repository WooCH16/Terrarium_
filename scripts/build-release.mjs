// Rust 판의 설치 파일(NSIS)·blockmap·latest.yml을 만든다. 설치 정보(appId, 제거 정보, 바로 가기, 배포처)는 Electron 판과 같은
// app/package.json의 build를 그대로 써서, 설치돼 있는 Electron 판이 업데이트로 받는다. 올리지는 않는다.
//   node scripts/build-release.mjs [--out <폴더>]           기본 폴더: rust/shell/dist/release
//   --prepare <폴더>       설치 파일은 만들지 않고 앱 폴더만 만든다(코드 서명: 그 안의 실행 파일을 서명한 뒤 --from으로 이어 간다)
//   --from <폴더>          다시 빌드하지 않고 그 앱 폴더로 설치 파일을 만든다
//   --rehearsal            설치·업데이트 연습용. 다른 appId와 이름(TerrariumRehearsal)이라 설치해 둔 Terrarium을 건드리지 않는다
//   --version <x.y.z>      연습용 버전 번호(--rehearsal과 함께)
//   --testhooks            시험용 통로가 든 빌드(--rehearsal과 함께). 배포하지 않는다
// app/에서 npm ci를 먼저 해 둔다(electron-builder). electron 패키지는 없어도 된다. cargo가 PATH에 없으면 %LOCALAPPDATA%\terrarium-rust를 쓴다.
import { execFileSync, spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { delimiter, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const flag = (name) => args.includes(name);
const value = (name) => (flag(name) ? args[args.indexOf(name) + 1] : undefined);
const rehearsal = flag('--rehearsal');
if (!rehearsal && (flag('--testhooks') || flag('--version'))) throw new Error('--testhooks와 --version은 --rehearsal에서만 씁니다');
if (flag('--prepare') && flag('--from')) throw new Error('--prepare와 --from은 함께 쓰지 않습니다');
const out = resolve(value('--out') ?? join(repo, 'rust', 'shell', 'dist', 'release'));

const env = { ...process.env };
if (spawnSync('cargo', ['--version'], { env }).error) {
  const root = join(env.LOCALAPPDATA ?? '', 'terrarium-rust');
  if (!existsSync(join(root, 'cargo', 'bin', 'cargo.exe'))) throw new Error('cargo를 찾지 못했습니다');
  const key = Object.keys(env).find((k) => k.toUpperCase() === 'PATH') ?? 'PATH';
  Object.assign(env, { RUSTUP_HOME: join(root, 'rustup'), CARGO_HOME: join(root, 'cargo'), [key]: [join(root, 'cargo', 'bin'), join(root, 'mingw', 'bin'), env[key]].join(delimiter) });
}

const work = mkdtempSync(join(tmpdir(), 'terrarium-release-'));
const stage = flag('--prepare') ? resolve(value('--prepare')) : join(work, 'app');
if (flag('--from')) cpSync(resolve(value('--from')), stage, { recursive: true });
else execFileSync(process.execPath, [join(repo, 'scripts', 'build-shell.mjs'), '--out', stage, ...(flag('--testhooks') ? ['--testhooks'] : [])], { stdio: 'inherit', env });

if (flag('--prepare')) {
  rmSync(work, { recursive: true, force: true });
  process.exit(0);
}

const pkg = JSON.parse(readFileSync(join(repo, 'app', 'package.json'), 'utf8'));
const version = value('--version') ?? pkg.version;
const productName = rehearsal ? 'TerrariumRehearsal' : pkg.productName;
const config = {
  directories: { output: out },
  // Electron은 싣지 않지만(prepackaged), electron 패키지가 없으면 electron-builder가 버전을 알아내지 못해 멈춘다(문제 기록 64).
  electronVersion: '45.2.2',
  nsis: { ...pkg.build.nsis, include: join(repo, 'rust', 'shell', 'installer.nsh') },
  ...(rehearsal ? { appId: 'dev.terrarium.desktop.rehearsal', productName, extraMetadata: { productName, version, name: 'terrarium-rehearsal' } } : {}),
};
if (rehearsal) {
  renameSync(join(stage, 'Terrarium.exe'), join(stage, `${productName}.exe`));
  const file = join(stage, 'resources', 'app', 'package.json');
  // 배포처를 빼서 연습판이 실제 릴리스를 알리거나 받지 않게 한다(업데이트 연습은 TERRARIUM_UPDATE_URL로만)
  const { build, ...manifest } = JSON.parse(readFileSync(file, 'utf8'));
  writeFileSync(file, JSON.stringify({ ...manifest, name: 'terrarium-rehearsal', productName, version }, null, 2));
}

const builder = createRequire(join(repo, 'app', 'package.json'))('electron-builder');
await builder.build({ projectDir: join(repo, 'app'), prepackaged: stage, targets: builder.Platform.WINDOWS.createTarget(['nsis']), publish: 'never', config });
rmSync(work, { recursive: true, force: true });
console.log(`만들었습니다(${productName} ${version}): ${out}`);
