// 화면 캡처(CDP)에 안 들어가는 것을 창째로 확인한다: 창 단추, 겹친 설정 화면, 진짜 동의 대화상자(닫으면 "아니오"), 모은 폴더의 실행.
//   node rust/shell/test/window.mjs <Terrarium.exe> <그림 폴더> [<모은 폴더의 Terrarium.exe>]
// 임시 앱 데이터 폴더만 쓴다. 그림은 사람이 눈으로 본다.
import { mkdtempSync, mkdirSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { isolatedApp } from './isolated.mjs';
import assert from 'node:assert/strict';

// Terrarium.exe는 `cargo build --features testhooks`로 만든 것이어야 한다(배포 빌드에는 시험용 통로가 없다).
const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const [exeArg, outArg, packaged] = process.argv.slice(2);
const exe = resolve(exeArg);
const out = resolve(outArg);
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const port = 9700 + (process.pid % 90);
const capture = (pid, head, close = false) => {
  const r = spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', join(here, 'capture.ps1'), '-ProcessId', String(pid), '-Out', join(out, head), ...(close ? ['-CloseDialog'] : [])], { encoding: 'utf8' });
  console.log(r.stdout.trim() || r.stderr.trim());
  return r.stdout;
};
const stop = async (child) => { spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' }); await wait(1500); };
const clean = (dir) => { try { rmSync(dir, { recursive: true, force: true, maxRetries: 5 }); } catch { /* 웹뷰가 아직 잡고 있음 */ } };

const dir = mkdtempSync(join(tmpdir(), 'terrarium-window-'));
const { appDir, env: baseEnv } = isolatedApp(root, join(dir, 'repo'));
const child = spawn(exe, [], { cwd: root, stdio: 'ignore', env: { ...baseEnv, TERRARIUM_APP_DIR: appDir, TERRARIUM_USER_DATA: dir, TERRARIUM_SMOKE: dir, TERRARIUM_CDP_PORT: String(port) } });
try {
  let target;
  for (let i = 0; i < 100 && !target; i++) {
    await wait(200);
    try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => /tower\/index\.html/.test(t.url)); } catch { /* 아직 */ }
  }
  assert.ok(target, '관제탑 화면이 뜨지 않음');
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
  let seq = 0;
  const pending = new Map();
  ws.onmessage = (m) => { const d = JSON.parse(m.data); pending.get(d.id)?.(d.result?.result?.value); };
  const js = (expression) => new Promise((ok) => { const id = ++seq; pending.set(id, ok); ws.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true } })); });
  await wait(3000);
  capture(child.pid, '1-tower');
  await js("window.__terrariumBridge.invoke('test:openSettings', 'accounts')");
  await wait(2500);
  capture(child.pid, '2-settings');
  await js('window.terrarium.closeSettings()');
  // 진짜 대화상자: 동의를 묻는 모양 그대로 띄우고, 고르지 않고 닫는다 → 취소 단추(1)여야 한다
  const answer = js(`window.__terrariumBridge.invoke('test:dialog', { type: 'question', buttons: ['비공개로 만들기', '취소'], defaultId: 1, cancelId: 1, message: '지정 저장소 owner/sample가 없습니다. 만들까요?', detail: '시험용 대화상자입니다. 아무 일도 하지 않습니다.' })`);
  await wait(2000);
  const seen = capture(child.pid, '3', true);
  assert.match(seen, /dialog /, '대화상자 창이 없음');
  assert.equal(await Promise.race([answer, wait(10000).then(() => '답 없음')]), 1, '닫으면 취소여야 한다');
  console.log('PASS 동의 대화상자를 닫으면 취소 단추로 답한다');
  ws.close();
} finally {
  await stop(child);
  clean(dir);
}

if (packaged) {
  // 모은 폴더: 시험 환경 변수를 주어도 무시해야 한다(디버깅 포트가 열리지 않고, 앱 데이터는 APPDATA 아래에 생긴다).
  // APPDATA를 임시 폴더로 바꿔 진짜 %APPDATA%\Terrarium을 건드리지 않는다.
  const appdata = mkdtempSync(join(tmpdir(), 'terrarium-packaged-'));
  const decoy = join(appdata, 'decoy');
  const env = { ...baseEnv, APPDATA: appdata, TERRARIUM_SMOKE: appdata, TERRARIUM_USER_DATA: decoy, TERRARIUM_CDP_PORT: String(port + 1) };
  const app = spawn(resolve(packaged), [], { cwd: appdata, stdio: 'ignore', env });
  try {
    await wait(6000);
    assert.equal(app.exitCode, null, '모은 폴더의 앱이 끝나 버림');
    capture(app.pid, '4-packaged');
    const open = await fetch(`http://127.0.0.1:${port + 1}/json/list`).then(() => true, () => false);
    assert.equal(open, false, '배포본에서 디버깅 포트가 열림');
    assert.ok(existsSync(join(appdata, 'Terrarium', 'webview2')), '앱 데이터가 APPDATA 아래에 없음');
    assert.ok(!existsSync(decoy), '배포본이 TERRARIUM_USER_DATA를 따름');
    console.log('PASS 배포 폴더의 앱이 뜨고 시험용 환경 변수를 무시한다');
  } finally {
    await stop(app);
    clean(appdata);
  }
}
