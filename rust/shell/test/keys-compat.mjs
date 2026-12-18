// 저장한 API 키의 호환: Electron safeStorage로 적은 keys.json을 Rust가 읽고, Rust가 적은 것을 Electron이 읽는가.
//   node rust/shell/test/keys-compat.mjs <Terrarium.exe>
// 가짜 값과 임시 앱 데이터 폴더만 쓴다. 진짜 %APPDATA%\Terrarium은 읽지도 쓰지도 않는다.
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import assert from 'node:assert/strict';

// Terrarium.exe는 `cargo build --features testhooks`로 만든 것이어야 한다(배포 빌드에는 시험용 통로가 없다).
const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const exe = resolve(process.argv[2] ?? '');
const electron = createRequire(join(root, 'app', 'package.json'))('electron');
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const port = 9800 + (process.pid % 150);

const inElectron = (dir, mode) => {
  const r = spawnSync(electron, [join(here, 'keys-compat.cjs'), dir, mode], { encoding: 'utf8', timeout: 60000 });
  assert.equal(r.status, 0, r.stderr);
  const line = (r.stdout ?? '').split('\n').find((l) => l.startsWith('KEYS '));
  return line ? JSON.parse(line.slice(5)) : null;
};

/** Rust 앱을 띄워 관제탑 화면에서 expression을 돌리고 끝낸다. */
async function inShell(dir, expression) {
  const child = spawn(exe, [], { cwd: root, stdio: 'ignore', env: { ...process.env, TERRARIUM_APP_DIR: join(root, 'app'), TERRARIUM_USER_DATA: dir, TERRARIUM_SMOKE: dir, TERRARIUM_CDP_PORT: String(port) } });
  try {
    let target;
    for (let i = 0; i < 100 && !target; i++) {
      await wait(200);
      try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => /tower\/index\.html/.test(t.url)); } catch { /* 아직 */ }
    }
    assert.ok(target, '관제탑 화면이 뜨지 않음');
    const ws = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
    await wait(500);
    const value = await new Promise((ok, no) => {
      const timer = setTimeout(() => no(new Error('답 없음')), 20000);
      ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id === 1) { clearTimeout(timer); d.result.exceptionDetails ? no(new Error(d.result.exceptionDetails.text)) : ok(d.result.result.value); } };
      ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true } }));
    });
    ws.close();
    return value;
  } finally {
    spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
    await wait(1500);
  }
}
const setAndRead = `(async () => { const set = await window.terrarium.setKey('GEMINI_API_KEY', 'dummy-from-rust'); return { set, env: await window.__terrariumBridge.invoke('test:keys') }; })()`;

let failed = false;
for (const first of ['electron', 'rust']) {
  const dir = mkdtempSync(join(tmpdir(), 'terrarium-keys-'));
  try {
    if (first === 'electron') inElectron(dir, 'write');
    const shell = await inShell(dir, setAndRead);
    const back = inElectron(dir, 'read');
    const want = { GEMINI_API_KEY: 'dummy-from-rust', ...(first === 'electron' ? { TYPESAFE_API_KEY: 'dummy-from-electron' } : {}) };
    assert.deepEqual(shell.set, { ok: true });
    assert.deepEqual(shell.env, want, 'Rust가 읽은 값');
    assert.deepEqual(back, want, 'Electron이 읽은 값');
    console.log(`PASS ${first}가 먼저 만든 폴더: 서로의 키를 읽는다`);
  } catch (e) {
    failed = true;
    console.log(`FAIL ${first}가 먼저: ${String(e.message ?? e).slice(0, 600)}`);
  } finally {
    try { rmSync(dir, { recursive: true, force: true, maxRetries: 5 }); } catch { /* 웹뷰가 아직 잡고 있음 */ }
  }
}
process.exit(failed ? 1 : 0);
