// 원본(Electron)과 Rust 껍데기를 같은 실행 폴더·같은 창 크기로 띄워 창 전체를 찍는다. 창 단추와 설정 화면처럼
// 화면 캡처(CDP)에 안 들어가는 곳까지 맞댄다. app/은 고치지 않고 원격 디버깅 포트로만 움직인다.
//   node rust/shell/test/pair.mjs <testhooks Terrarium.exe> <그림 폴더>
//   뒤에: compare.ps1 <그림 폴더>/electron <그림 폴더>/rust <그림 폴더>/diff
// 임시 앱 데이터 폴더와 임시 실행 폴더만 쓴다. 원본 쪽은 스모크가 아닌 보통 실행이라 gh로 사용량·계정을 읽는다(읽기만).
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const appDir = join(root, 'app');
const exe = resolve(process.argv[2] ?? '');
const out = resolve(process.argv[3] ?? join(appDir, 'out', 'pair'));
const electron = createRequire(join(appDir, 'package.json'))('electron');
const SIZE = process.env.PAIR_SIZE ?? '1816x1028';
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const tmp = mkdtempSync(join(tmpdir(), 'terrarium-pair-'));
const run = join(tmp, 'pair-run').replace(/\\/g, '/');
mkdirSync(`${run}/handoffs`, { recursive: true });
writeFileSync(`${run}/harness.json`, JSON.stringify({ harnessDir: join(root, 'harness').replace(/\\/g, '/'), designatedRepo: 'owner/pair-issues', projectName: 'memo', runDir: run }, null, 2));
const { version } = JSON.parse(readFileSync(join(appDir, 'package.json'), 'utf8'));
const env = (data) => {
  mkdirSync(data, { recursive: true });
  writeFileSync(join(data, 'prefs.json'), JSON.stringify({ currentRun: run, extraRuns: [run], preflightOk: true, preflightApp: version }));
  return { ...process.env, TERRARIUM_USER_DATA: data, TERRARIUM_FAKE_CLAUDE: join(appDir, 'test', 'fake-coordinator.mjs'), HARNESS_AGY_BIN: join(appDir, 'test', 'fake-agy.mjs') };
};

async function attach(port, match) {
  let target;
  for (let i = 0; i < 100 && !target; i++) {
    await wait(200);
    try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === 'page' && match.test(t.url)); } catch { /* 아직 */ }
  }
  if (!target) throw new Error(`화면을 찾지 못함: ${match}`);
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
  let seq = 0;
  const pending = new Map();
  ws.onmessage = (m) => { const d = JSON.parse(m.data); pending.get(d.id)?.(d.result?.result?.value); };
  return (expression) => new Promise((ok) => { const id = ++seq; pending.set(id, ok); ws.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true, userGesture: true } })); });
}

async function shoot(name, child, port) {
  const dir = join(out, name);
  mkdirSync(dir, { recursive: true });
  const capture = (file) => {
    const head = join(dir, file);
    const r = spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', join(here, 'capture.ps1'), '-ProcessId', String(child.pid), '-Out', head, '-Size', SIZE, '-Screen'], { encoding: 'utf8' });
    console.log(`${name}: ${r.stdout.trim() || r.stderr.trim()}`);
  };
  try {
    const js = await attach(port, /tower\/index\.html/);
    await wait(5000);
    capture('1-tower');
    const usage = `document.querySelector('button[aria-label="사용량·한도"]').click()`;
    await js(usage);
    await wait(2500);
    capture('2-limits');
    await js(usage);
    await js("window.terrarium.terminal.openSettings('accounts')");
    const settings = await attach(port, /renderer\/index\.html/);
    await wait(6000);
    capture('3-settings');
    await settings("document.getElementById('gm-box').scrollIntoView({ block: 'end' })");
    await wait(800);
    capture('4-settings-bottom');
    for (const [file, label] of [['5-install', '설치'], ['6-progress', '진행']]) {
      await settings(`[...document.querySelectorAll('button, [role="tab"], a')].find((e) => e.textContent.trim() === ${JSON.stringify(label)})?.click()`);
      await wait(3000);
      capture(file);
    }
  } finally {
    // 내가 띄운 것만 끝낸다
    spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
    await wait(2000);
  }
}

const base = 9600 + (process.pid % 80);
try {
  await shoot('electron', spawn(electron, [`--remote-debugging-port=${base}`, '.'], { cwd: appDir, stdio: 'ignore', env: env(join(tmp, 'electron')) }), base);
  await shoot('rust', spawn(exe, [], { cwd: root, stdio: 'ignore', env: { ...env(join(tmp, 'rust')), TERRARIUM_APP_DIR: appDir, TERRARIUM_SMOKE: join(tmp, 'smoke'), TERRARIUM_CDP_PORT: String(base + 1) } }), base + 1);
} finally {
  try { rmSync(tmp, { recursive: true, force: true, maxRetries: 5 }); } catch { /* 웹뷰가 아직 잡고 있음 */ }
}
