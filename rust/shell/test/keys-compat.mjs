// 저장한 API 키의 호환: Electron safeStorage 모양으로 적은 keys.json을 Rust가 읽고, Rust가 적은 것을 그 모양으로 읽는가.
// 0.3.x에서 올라온 사용자의 키가 그대로 읽히고, 0.3.x로 되돌아가도 읽히는지 본다.
//   node rust/shell/test/keys-compat.mjs <Terrarium.exe>
// 모양(Chromium OSCrypt, rust/shell/src/win.rs): Local State의 os_crypt.encrypted_key = base64("DPAPI" + DPAPI(열쇠 32바이트)),
// 값 = "v10" + nonce 12바이트 + AES-256-GCM(암호문 + 태그). 열쇠가 이 Windows 사용자에 묶여 있어 파일로 얼려 둘 수 없다:
// 같은 모양을 여기서 만들고 읽는다. electron 패키지가 있는 동안에는 진짜 safeStorage와 서로 읽히는지도 함께 본다.
// 가짜 값과 임시 앱 데이터 폴더만 쓴다. 진짜 %APPDATA%\Terrarium은 읽지도 쓰지도 않는다.
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { spawn, spawnSync, execFileSync } from 'node:child_process';
import { createCipheriv, createDecipheriv, randomBytes } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import assert from 'node:assert/strict';

// Terrarium.exe는 `cargo build --features testhooks`로 만든 것이어야 한다(배포 빌드에는 시험용 통로가 없다).
const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const exe = resolve(process.argv[2] ?? '');
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const port = 9800 + (process.pid % 150);

// ---- Electron 모양을 직접 만들고 읽는다 ----
const dpapi = (bytes, protect) => Buffer.from(execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command',
  `Add-Type -AssemblyName System.Security; [Convert]::ToBase64String([Security.Cryptography.ProtectedData]::${protect ? 'Protect' : 'Unprotect'}([Convert]::FromBase64String($env:TERRARIUM_DPAPI), $null, 'CurrentUser'))`],
  { encoding: 'utf8', env: { ...process.env, TERRARIUM_DPAPI: bytes.toString('base64') } }).trim(), 'base64');
const readJson = (file) => (existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : {});
function storageKey(dir, create) {
  const file = join(dir, 'Local State');
  const state = readJson(file);
  const stored = state.os_crypt?.encrypted_key;
  if (stored) {
    const wrapped = Buffer.from(stored, 'base64');
    assert.equal(wrapped.subarray(0, 5).toString(), 'DPAPI', 'Local State의 열쇠 모양');
    return dpapi(wrapped.subarray(5), false);
  }
  assert.ok(create, '열쇠가 없습니다');
  const key = randomBytes(32);
  writeFileSync(file, JSON.stringify({ ...state, os_crypt: { ...state.os_crypt, encrypted_key: Buffer.concat([Buffer.from('DPAPI'), dpapi(key, true)]).toString('base64') } }));
  return key;
}
const format = {
  name: '저장 모양',
  write(dir) {
    const nonce = randomBytes(12);
    const cipher = createCipheriv('aes-256-gcm', storageKey(dir, true), nonce);
    const sealed = Buffer.concat([cipher.update('dummy-from-electron', 'utf8'), cipher.final(), cipher.getAuthTag()]);
    writeFileSync(join(dir, 'keys.json'), JSON.stringify({ ...readJson(join(dir, 'keys.json')), TYPESAFE_API_KEY: Buffer.concat([Buffer.from('v10'), nonce, sealed]).toString('base64') }));
  },
  read(dir) {
    const key = storageKey(dir, false);
    return Object.fromEntries(Object.entries(readJson(join(dir, 'keys.json'))).map(([name, value]) => {
      const bytes = Buffer.from(value, 'base64');
      assert.equal(bytes.subarray(0, 3).toString(), 'v10', `${name}의 모양`);
      const decipher = createDecipheriv('aes-256-gcm', key, bytes.subarray(3, 15));
      decipher.setAuthTag(bytes.subarray(-16));
      return [name, Buffer.concat([decipher.update(bytes.subarray(15, -16)), decipher.final()]).toString('utf8')];
    }));
  },
};

// ---- 진짜 safeStorage(electron 패키지가 있을 때) ----
let electron = null;
try { electron = createRequire(join(root, 'app', 'package.json'))('electron'); } catch { /* Electron 판을 지움 */ }
const inElectron = (dir, mode) => {
  const r = spawnSync(electron, [join(here, 'keys-compat.cjs'), dir, mode], { encoding: 'utf8', timeout: 60000 });
  assert.equal(r.status, 0, r.stderr);
  const line = (r.stdout ?? '').split('\n').find((l) => l.startsWith('KEYS '));
  return line ? JSON.parse(line.slice(5)) : null;
};
const real = { name: 'Electron', write: (dir) => inElectron(dir, 'write'), read: (dir) => inElectron(dir, 'read') };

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
const report = async (label, fn) => {
  try { await fn(); console.log(`PASS ${label}`); } catch (e) { failed = true; console.log(`FAIL ${label}: ${String(e.message ?? e).slice(0, 600)}`); }
};
const inTemp = async (fn) => {
  const dir = mkdtempSync(join(tmpdir(), 'terrarium-keys-'));
  try { await fn(dir); } finally { try { rmSync(dir, { recursive: true, force: true, maxRetries: 5 }); } catch { /* 웹뷰가 아직 잡고 있음 */ } }
};

for (const other of electron ? [format, real] : [format]) {
  for (const first of ['other', 'rust']) {
    await report(`먼저 만든 쪽 ${first === 'other' ? other.name : 'Rust'}, 상대 ${other.name}: 서로의 키를 읽는다`, () => inTemp(async (dir) => {
      if (first === 'other') other.write(dir);
      const shell = await inShell(dir, setAndRead);
      const want = { GEMINI_API_KEY: 'dummy-from-rust', ...(first === 'other' ? { TYPESAFE_API_KEY: 'dummy-from-electron' } : {}) };
      assert.deepEqual(shell.set, { ok: true });
      assert.deepEqual(shell.env, want, 'Rust가 읽은 값');
      assert.deepEqual(other.read(dir), want, `${other.name} 쪽이 읽은 값`);
    }));
  }
}
// 여기서 만든 모양이 진짜 safeStorage와 같은지(electron이 있을 때만 볼 수 있다)
if (electron) {
  await report('직접 만든 모양을 Electron이 읽고, Electron이 적은 것을 직접 읽는다', () => inTemp(async (dir) => {
    // Electron이 먼저 열쇠를 만든 폴더
    real.write(dir);
    assert.deepEqual(format.read(dir), { TYPESAFE_API_KEY: 'dummy-from-electron' });
    await inTemp(async (other) => {
      format.write(other);
      assert.deepEqual(real.read(other), { TYPESAFE_API_KEY: 'dummy-from-electron' });
    });
  }));
}
process.exit(failed ? 1 : 0);
