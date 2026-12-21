// 설치·업데이트 연습: 진짜 설치 파일로 켜 둔 Electron 판 → Rust 판 → 앱 안 [업데이트]로 다음 Rust 판 → 도는 앱 위에 다시 설치.
// 모두 TerrariumRehearsal이라는 다른 appId·이름이라 설치해 둔 Terrarium은 건드리지 않고(끝에 대조한다), 끝나면 제거한다.
// 업데이트 배포처는 이 PC 안의 임시 서버다. app/에서 npm ci를 먼저 해 둔다.
// Electron 판은 v0.3.15 태그의 app/·harness/를 작업 폴더에 풀어 그 자리에서 npm ci로 만든다(사용자가 올라오는 바로 그 판, 내려받기가 필요하다).
//   node rust/shell/test/upgrade.mjs <작업 폴더>     (없는 폴더. 릴리스 전에 돌린다. 창이 뜨고 몇 분 걸린다)
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { copyFileSync, createReadStream, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const NAME = 'TerrariumRehearsal';
if (!process.argv[2] || existsSync(process.argv[2])) { console.error('사용법: node upgrade.mjs <없는 작업 폴더>'); process.exit(2); }
const work = resolve(process.argv[2]);
const inst = join(work, 'inst');
const exe = join(inst, `${NAME}.exe`);
const harnessExe = join(inst, 'resources', 'harness', 'bin', 'terrarium-harness.exe');
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (fn, ms) => { const end = Date.now() + ms; let v; while (Date.now() < end) { v = await fn(); if (v) return v; await wait(500); } return v; };
const ps = (script) => execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', `[Console]::OutputEncoding=[Text.Encoding]::UTF8; ${script}`], { encoding: 'utf8' }).trim();
const quote = (s) => `'${s.replace(/'/g, "''")}'`;
const installed = () => JSON.parse(ps(`ConvertTo-Json -InputObject @(Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*' | ? DisplayName -like '${NAME}*' | % DisplayVersion)`) || '[]');
const pids = (path) => ps(`Get-CimInstance Win32_Process | ? { $_.ExecutablePath -eq ${quote(path)} } | % ProcessId`).split(/\s+/).filter(Boolean).map(Number);
const stop = (path) => { for (const id of pids(path)) try { process.kill(id); } catch { /* 이미 끝남 */ } };
// 설치해 둔 진짜 Terrarium의 모습(등록 정보, 설치 폴더의 파일, 바로 가기)
const real = () => ps(`$p=Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*' | ? { $_.DisplayName -like 'Terrarium *' }; foreach($x in $p){ $x.DisplayVersion; $x.UninstallString; $d=Split-Path ($x.UninstallString -replace '^"([^"]+)".*','$1'); @(Get-ChildItem $d -Recurse -File).Count; (Get-FileHash (Join-Path $d 'Terrarium.exe')).Hash }; Get-ChildItem ([Environment]::GetFolderPath('Desktop')), (Join-Path $env:APPDATA 'Microsoft\\Windows\\Start Menu\\Programs') -Filter 'Terrarium.lnk' -ErrorAction SilentlyContinue | % { "$($_.FullName) $((Get-FileHash $_.FullName).Hash)" }`);

const failed = [];
const check = (name, ok, detail) => { console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail === undefined ? '' : `  ${JSON.stringify(detail)}`}`); if (!ok) failed.push(name); };

const appData = join(process.env.APPDATA, NAME);
const cache = join(process.env.LOCALAPPDATA, 'terrarium-rehearsal-updater');
if (installed().length || existsSync(appData) || pids(exe).length) { console.error(`이전 연습(${NAME})이 남아 있습니다. 제거한 뒤 다시 돌리세요.`); process.exit(2); }
const before = real();
mkdirSync(work, { recursive: true });

// ---- 설치 파일 셋 만들기 ----
console.log('설치 파일을 만듭니다(Electron 판, Rust 0.0.1, Rust 0.0.2)');
const OLD = 'v0.3.15';
const oldSource = join(work, 'electron-src');
// Windows의 tar는 한글 파일 이름을 풀지 못해 git이 직접 쓰게 한다(임시 index, 저장소는 그대로)
const gitEnv = { ...process.env, GIT_INDEX_FILE: join(work, 'old.index') };
execFileSync('git', ['-C', repo, 'read-tree', OLD], { env: gitEnv });
execFileSync('git', ['-C', repo, 'checkout-index', '--all', '--force', `--prefix=${oldSource.replace(/\\/g, '/')}/`], { env: gitEnv });
const oldApp = join(oldSource, 'app');
execFileSync(process.env.ComSpec, ['/d', '/s', '/c', 'npm ci --no-audit --no-fund'], { cwd: oldApp, stdio: 'inherit' });
const builder = createRequire(join(oldApp, 'package.json'))('electron-builder');
// publish: null — 연습판이 실제 릴리스를 확인하지 않게 app-update.yml을 만들지 않는다
await builder.build({ projectDir: oldApp, targets: builder.Platform.WINDOWS.createTarget(['nsis']), publish: 'never', config: { appId: 'dev.terrarium.desktop.rehearsal', productName: NAME, publish: null, directories: { output: join(work, 'electron') }, extraMetadata: { productName: NAME, version: '0.0.0', name: 'terrarium-rehearsal' } } });
const release = (out, ...args) => execFileSync(process.execPath, [join(repo, 'scripts', 'build-release.mjs'), '--rehearsal', '--out', join(work, out), ...args], { stdio: 'inherit' });
release('v1', '--version', '0.0.1', '--testhooks');
release('v2', '--version', '0.0.2');
const setup = (dir, v) => join(work, dir, `${NAME} Setup ${v}.exe`);
// /D=는 NSIS 규칙대로 맨 끝에 따옴표 없이 적는다
const run = (file, args) => new Promise((done) => spawn(file, args, { stdio: 'ignore', windowsVerbatimArguments: true }).on('exit', done));
// 설치 폴더의 guard 진입 파일(node <설치>/resources/harness/guard.mjs)이 설치된 실행 파일로 판정하는지(결정 8-77: 실행 파일이 없으면 닫히므로 설치 파일에 들어 있어야 한다).
// 허용할 읽기는 통과(0), 대상 프로젝트 밖의 쓰기는 거부(2, Rust 판정의 사유 문구)여야 한다.
function installedGuard() {
  const harness = join(inst, 'resources', 'harness');
  const run = join(work, 'guard-run');
  mkdirSync(run, { recursive: true });
  const config = join(run, 'harness.json');
  writeFileSync(config, JSON.stringify({ designatedRepo: 'owner/harness-issues', issuesClone: join(run, 'issues'), targetProject: join(run, 'memo'), harnessDir: harness, runDir: run }));
  const ask = (input) => spawnSync(process.execPath, [join(harness, 'guard.mjs'), '--config', config, '--visibility-stub', 'PRIVATE'], { input: JSON.stringify(input), encoding: 'utf8', timeout: 60000 });
  const allowed = ask({ tool_name: 'Read', tool_input: { file_path: join(run, 'memo', 'cli.mjs') } });
  const denied = ask({ tool_name: 'Write', tool_input: { file_path: join(work, 'outside.txt'), content: 'x' } });
  return { allowed: allowed.status, denied: denied.status, deniedReason: /지정 저장소 클론 밖에는 쓰지 않는다/.test(denied.stderr) };
}

let child = null;
let job = null;
let server = null;
try {
  // ---- 1. Electron 판 위에 Rust 판 (0.3.15의 업데이터가 넘기는 인자) ----
  check('Electron 판 설치', await run(setup('electron', '0.0.0'), ['/S', `/D=${inst}`]) === 0 && existsSync(join(inst, 'resources', 'app.asar')));
  check('Electron 연습판은 실제 릴리스를 보지 않는다', !existsSync(join(inst, 'resources', 'app-update.yml')));
  // 실제 사용자처럼 켜 둔 채로 올린다. 다시 켜는 앱은 탐색기의 환경을 받으므로 데이터 폴더를 바꾸지 않고 연습판의 진짜 자리를 쓴다
  mkdirSync(appData, { recursive: true });
  const seeded = { 'prefs.json': JSON.stringify({ marker: 'upgrade-rehearsal' }), 'keys.json': '{"marker":"가짜 키 파일"}' };
  for (const [name, body] of Object.entries(seeded)) writeFileSync(join(appData, name), body);
  spawn(exe, [], { stdio: 'ignore', detached: true }).unref();
  const electron = await until(() => { const ids = pids(exe); return ids.length >= 2 && ids; }, 30000);
  check('Electron 판이 떠 있다', electron, electron);
  await wait(5000);
  const code = await run(setup('v1', '0.0.1'), ['--updated', '/S', '--force-run']);
  check('Electron 판 위에 Rust 판이 깔린다', code === 0 && existsSync(exe) && !existsSync(join(inst, 'resources', 'app.asar')) && existsSync(harnessExe), { code, versions: installed() });
  check('등록된 버전이 바뀐다', JSON.stringify(installed()) === '["0.0.1"]', installed());
  const guard1 = installedGuard();
  check('설치된 guard 진입 파일이 설치된 실행 파일로 판정한다(허용 0, 거부 2)', guard1.allowed === 0 && guard1.denied === 2 && guard1.deniedReason, guard1);
  const relaunchedFirst = await until(() => { const ids = pids(exe).filter((id) => !electron.includes(id)); return ids.length && ids; }, 30000);
  check('Electron 프로세스는 남지 않고 Rust 판이 다시 켜진다', relaunchedFirst && !pids(exe).some((id) => electron.includes(id)), { electron, relaunched: relaunchedFirst });
  await wait(5000);
  check('앱 데이터는 그대로다', Object.entries(seeded).every(([name, body]) => existsSync(join(appData, name)) && readFileSync(join(appData, name), 'utf8') === body) && existsSync(join(appData, 'webview2')), seeded && ['prefs.json', 'keys.json', 'webview2'].map((n) => existsSync(join(appData, n))));
  stop(exe);
  await wait(1500);

  // ---- 2. 앱 안 [업데이트]. 설치 폴더에서 도는 작업(하네스 실행 파일 자리)은 살아야 한다 ----
  copyFileSync(join(process.env.SystemRoot, 'System32', 'PING.EXE'), harnessExe);
  job = spawn(harnessExe, ['-n', '900', '127.0.0.1'], { stdio: 'ignore' });
  const next = setup('v2', '0.0.2');
  const file = `${NAME}-Setup-0.0.2.exe`;
  const asked = [];
  server = createServer((req, res) => {
    asked.push(req.url);
    if (req.url === '/releases/latest') return res.end(JSON.stringify({ tag_name: 'v0.0.2' }));
    if (req.url === '/releases/download/v0.0.2/latest.yml') return res.end(readFileSync(join(work, 'v2', 'latest.yml')));
    if (req.url === `/releases/download/v0.0.2/${file}`) { res.setHeader('content-length', statSync(next).size); return createReadStream(next).pipe(res); }
    res.statusCode = 404;
    res.end();
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const port = 9800 + (process.pid % 150);
  child = spawn(exe, [], { stdio: 'ignore', env: { ...process.env, APPDATA: join(work, 'appdata'), TERRARIUM_UPDATE_URL: `http://127.0.0.1:${server.address().port}`, TERRARIUM_CDP_PORT: String(port) } });
  const target = await until(async () => { try { return (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === 'page' && /tower\/index\.html/.test(t.url)); } catch { return null; } }, 30000);
  if (!target) throw new Error('화면을 찾지 못함');
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = () => no(new Error('CDP 연결 실패')); });
  let seq = 0;
  const pending = new Map();
  ws.onmessage = (m) => { const d = JSON.parse(m.data); pending.get(d.id)?.(d.result); pending.delete(d.id); };
  const send = (method, params = {}) => new Promise((ok) => { const id = ++seq; pending.set(id, ok); ws.send(JSON.stringify({ id, method, params })); });
  const js = async (expression) => (await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true }))?.result?.value;
  const banner = await until(async () => { const t = await js('document.body.innerText'); return /새 버전\(0\.0\.2\)/.test(t ?? '') && t; }, 40000);
  check('관제탑이 새 버전을 알린다', banner, asked);
  check('누르기 전에는 받지 않는다', !asked.some((u) => u.endsWith('.exe')), asked);
  writeFileSync(join(work, 'banner.png'), Buffer.from((await send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  const old = child.pid;
  await js("[...document.querySelectorAll('button, [role=button], div')].filter((e) => e.textContent.trim() === '업데이트').at(-1).click()");
  check('업데이트를 누르면 0.0.2가 깔린다', await until(() => installed()[0] === '0.0.2', 90000), installed());
  check('받은 파일은 latest.yml의 것이다', asked.some((u) => u.endsWith(file)), asked);
  const relaunched = await until(() => pids(exe).find((id) => id !== old), 30000);
  check('옛 앱은 닫히고 새 앱이 다시 켜진다', relaunched && !pids(exe).includes(old), { old, relaunched });
  check('도는 작업은 업데이트 뒤에도 살아 있다', job.exitCode === null);
  check('하네스 실행 파일이 새것으로 바뀐다', existsSync(harnessExe) && statSync(harnessExe).size > 500000, existsSync(harnessExe) && statSync(harnessExe).size);
  const guard2 = installedGuard();
  check('업데이트 뒤에도 설치된 guard 진입 파일이 판정한다(허용 0, 거부 2)', guard2.allowed === 0 && guard2.denied === 2 && guard2.deniedReason, guard2);

  // ---- 3. 도는 앱 위에 손으로 다시 설치 ----
  const running = pids(exe);
  check('다시 설치: 앱만 끝낸다', await run(next, ['/S']) === 0 && running.length > 0 && !pids(exe).some((id) => running.includes(id)) && job.exitCode === null, { running });
} catch (e) {
  check('연습이 끝까지 간다', false, String(e?.stack ?? e));
} finally {
  // ---- 치우기 ----
  stop(exe);
  job?.kill();
  child?.kill();
  server?.closeAllConnections();
  server?.close();
  await wait(1500);
  const uninstall = join(inst, `Uninstall ${NAME}.exe`);
  if (existsSync(uninstall)) await run(uninstall, ['/S']);
  await until(() => installed().length === 0 && !existsSync(exe), 60000);
  check('연습판이 제거된다', installed().length === 0 && !existsSync(exe), installed());
  for (const dir of [appData, cache]) try { rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 }); } catch (e) { console.log(`남음: ${dir} (${e.code})`); }
  check('설치해 둔 Terrarium은 그대로다', real() === before);
}
console.log(failed.length ? `\n실패: ${failed.join(', ')}` : '\n설치·업데이트 연습 모두 통과');
process.exit(failed.length ? 1 : 0);
