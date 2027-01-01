// Rust 껍데기의 스모크 시험. 화면은 개발자 도구 규약(CDP)으로 움직인다.
//   node rust/shell/test/smoke.mjs <Terrarium.exe> [--out <폴더>] [--size <폭>x<높이>]   (size: 원본과 화면을 대조할 때 안쪽 크기 맞추기)
// 임시 앱 데이터 폴더와 임시 실행 폴더만 쓴다(사용자의 %APPDATA%\Terrarium은 건드리지 않는다). 코디네이터는 가짜다.
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';
import { isolatedApp } from './isolated.mjs';
import { explain, trail } from './trail.mjs';

// Terrarium.exe는 `cargo build --features testhooks`로 만든 것이어야 한다(배포 빌드에는 시험용 통로가 없다).
const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const exe = resolve(process.argv[2] ?? '');
if (!process.argv[2] || !existsSync(exe)) { console.error('사용법: node smoke.mjs <Terrarium.exe> [--out <폴더>]'); process.exit(2); }
const outArg = process.argv.indexOf('--out');
const sizeArg = process.argv.indexOf('--size');
const out = resolve(outArg > 0 ? process.argv[outArg + 1] : join(root, 'app', 'out', 'smoke-rust'));
mkdirSync(out, { recursive: true });
rmSync(join(out, 'results.json'), { force: true });

const tmp = mkdtempSync(join(tmpdir(), 'terrarium-smoke-'));
const { appDir, harnessDir, env: baseEnv } = isolatedApp(root, join(tmp, 'repo'));
const userData = join(tmp, 'userdata');
const run = join(tmp, 'smoke-run').replace(/\\/g, '/');
mkdirSync(userData, { recursive: true });
mkdirSync(`${run}/handoffs`, { recursive: true });
writeFileSync(`${run}/harness.json`, JSON.stringify({ harnessDir, designatedRepo: 'owner/smoke-issues', projectName: 'memo', runDir: run }, null, 2));
const { version } = JSON.parse(readFileSync(join(appDir, 'package.json'), 'utf8'));
writeFileSync(join(userData, 'prefs.json'), JSON.stringify({ currentRun: run, extraRuns: [run], preflightOk: true, preflightApp: version }));
const fakeSsh = join(userData, 'fake-ssh.mjs');
writeFileSync(fakeSsh, "console.error('ssh: connect to host x port 22: Connection timed out'); process.exit(255);");
const fakeGh = join(userData, 'fake-gh.mjs');
writeFileSync(fakeGh, "const a = process.argv.slice(2).join(' '); console.log(a === '--version' ? 'gh version 2.99.0' : a.startsWith('repo view') ? 'PRIVATE' : a.startsWith('api') ? '{}' : 'ok');");
const readPrefs = () => JSON.parse(readFileSync(join(userData, 'prefs.json'), 'utf8'));

// 가짜 Sentry: 받은 것을 모으기만 한다
const reported = [];
const sentry = createServer((req, res) => { let body = ''; req.on('data', (d) => { body += d; }); req.on('end', () => { reported.push({ url: req.url, auth: req.headers['x-sentry-auth'], body }); res.end('{}'); }); });
await new Promise((ok) => sentry.listen(0, '127.0.0.1', ok));

const port = 9300 + (process.pid % 500);
const child = spawn(exe, [], {
  cwd: root,
  stdio: ['ignore', 'inherit', 'inherit'],
  env: {
    ...baseEnv,
    TERRARIUM_APP_DIR: appDir,
    TERRARIUM_USER_DATA: userData,
    TERRARIUM_SMOKE: out,
    TERRARIUM_CDP_PORT: String(port),
    TERRARIUM_FAKE_CLAUDE: join(appDir, 'test', 'fake-coordinator.mjs'),
    HARNESS_AGY_BIN: join(appDir, 'test', 'fake-agy.mjs'),
    HARNESS_CLAUDE_BIN: join(appDir, 'test', 'fake-models.mjs'), // 설정의 모델 탭이 묻는 곳. 코디네이터는 위의 가짜로 뜬다
    HARNESS_PI_BIN: join(appDir, 'test', 'fake-models.mjs'),
    FAKE_SIGNED_OUT: join(userData, 'signed-out'),
    HARNESS_GH_BIN: fakeGh, // 사전 점검이 진짜 GitHub에 묻지 않는다
    HARNESS_SSH_BIN: fakeSsh, // 진짜 컴퓨터에 접속하지 않는다
    TERRARIUM_FLOW_QUIET_MS: '3000',
    TERRARIUM_FLOW_LINGER_MS: '2000',
    TERRARIUM_TESTGO_MS: '15000',
    TERRARIUM_SENTRY_DSN: `http://smoke@127.0.0.1:${sentry.address().port}/7`,
    TERRARIUM_REPORT_MS: '700',
  },
});

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [], explained = [];
let where = null; // 실패하면 누른 자리와 직전의 일을 찍는다(trail.mjs)
const check = (name, ok, detail) => {
  results.push({ name, ok: Boolean(ok), detail });
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail !== undefined ? `  ${JSON.stringify(detail)}` : ''}`);
  if (!ok) explained.push(explain(where, results.at(-1)));
};
const errors = [];
const until = async (fn, ms) => { const end = Date.now() + ms; let v; while (Date.now() < end) { v = await fn(); if (v) return v; await wait(200); } return v; };

/** 화면 하나(CDP target)에 붙는다. */
async function attach(match) {
  const target = await until(async () => {
    try { return (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === 'page' && match.test(t.url)); } catch { return null; }
  }, 30000);
  if (!target) throw new Error(`화면을 찾지 못함: ${match}`);
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = () => no(new Error('CDP 연결 실패')); });
  let seq = 0;
  const pending = new Map();
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    if (d.id) { const p = pending.get(d.id); pending.delete(d.id); if (p) d.error ? p.no(new Error(d.error.message)) : p.ok(d.result); return; }
    if (d.method === 'Runtime.exceptionThrown') errors.push(String(d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text).slice(0, 160));
    if (d.method === 'Runtime.consoleAPICalled' && d.params.type === 'error') errors.push(String(d.params.args.map((a) => a.value ?? a.description).join(' ')).slice(0, 160));
    if (d.method === 'Log.entryAdded' && d.params.entry.level === 'error') errors.push(`${d.params.entry.text} ${d.params.entry.url ?? ''}`.slice(0, 160));
  };
  const send = (method, params = {}) => new Promise((ok, no) => {
    const id = ++seq;
    const timer = setTimeout(() => { pending.delete(id); no(new Error(`${method} 답 없음`)); }, 30000);
    pending.set(id, { ok: (v) => { clearTimeout(timer); ok(v); }, no: (e) => { clearTimeout(timer); no(e); } });
    ws.send(JSON.stringify({ id, method, params }));
  });
  await send('Runtime.enable');
  await send('Log.enable');
  await send('Page.enable');
  const js = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  return { send, js, close: () => ws.close() };
}

async function smoke() {
  const page = await attach(/tower\/index\.html/);
  const { js, send } = page;
  where = await trail(send, js);
  const test = (channel, arg) => js(`window.__terrariumBridge.invoke(${JSON.stringify(`test:${channel}`)}, ${JSON.stringify(arg ?? null)})`);
  const state = () => test('state');
  const flowLog = () => test('flowLog');
  const debug = () => js('window.__terrariumDebug ? window.__terrariumDebug() : null');
  const shot = async (name) => writeFileSync(join(out, `${name}.png`), Buffer.from((await send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  const rectOf = (sel) => js(`(() => { const el = document.querySelector(${JSON.stringify(sel)}); if (!el) return null; const r = el.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height }; })()`);
  const mouse = (type, x, y, extra = {}) => (type === 'mouseDown' && where.press(x, y), send('Input.dispatchMouseEvent', {
    type: { mouseDown: 'mousePressed', mouseUp: 'mouseReleased', mouseMove: 'mouseMoved' }[type],
    x: Math.round(x), y: Math.round(y), button: type === 'mouseMove' && !extra.down ? 'none' : 'left',
    buttons: type === 'mouseDown' || extra.down ? 1 : 0, clickCount: type === 'mouseMove' ? 0 : 1,
  }));
  const click = async (x, y) => { await mouse('mouseDown', x, y); await wait(30); await mouse('mouseUp', x, y); await wait(80); };
  const typeInTerminal = async (text) => {
    await js("document.querySelector('#term .xterm-helper-textarea').focus()");
    for (const ch of text) { await send('Input.dispatchKeyEvent', { type: 'char', text: ch }); await wait(15); }
    await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
  };

  if (sizeArg > 0) { await test('resize', process.argv[sizeArg + 1].split('x').map(Number)); await wait(600); }

  // ---- 첫 화면 ----
  let d = await until(async () => { const x = await debug(); return x && x.term === 'running' ? x : null; }, 15000);
  check('코디네이터 터미널이 코디네이터 창 안에서 뜬다', d && d.term === 'running', d && d.term);
  d = await debug();
  check('처음에는 하위 세션이 없다', d && d.sessions.length === 0, d && d.sessions.length);
  const text = await js('document.body.innerText');
  check('가짜 데이터와 거짓 장식이 없다(YOLO, bypass, 예시 계정·폴더)', !/YOLO|bypass permissions|Kai|Votelanding|예시 데이터/.test(text));
  const inline = await js('[...document.querySelectorAll("#root *")].filter((el) => [...el.attributes].some((a) => a.name.startsWith("on"))).length');
  check('인라인 이벤트 속성이 없다(CSP)', inline === 0, inline);
  const termScale = () => js("(() => { const s = document.querySelector('#term .xterm-screen'); if (!s) return null; return +(s.getBoundingClientRect().width / s.offsetWidth).toFixed(3); })()");
  check('터미널은 화면 배율과 상관없이 1배로 그린다(배율 1)', Math.abs((await termScale()) - 1) < 0.01, await termScale());
  await shot('01-start');

  // ---- 배경·창 다루기 ----
  const size = await js('({ w: innerWidth, h: innerHeight })');
  const bg = { x: 60, y: size.h - 120 };
  await click(bg.x, bg.y);
  d = await debug();
  check('배경 클릭은 화면을 움직이지 않는다', d.cam.x === 0 && d.cam.y === 0 && !d.panning, d.cam);
  await mouse('mouseDown', bg.x, bg.y);
  for (let i = 1; i <= 6; i++) { await mouse('mouseMove', bg.x + i * 30, bg.y - i * 10, { down: true }); await wait(16); }
  await mouse('mouseUp', bg.x + 180, bg.y - 60);
  await wait(150);
  d = await debug();
  check('배경 끌기로 화면이 움직인다', d.cam.x === 180 && d.cam.y === -60, d.cam);
  await js('document.querySelector("canvas").dispatchEvent(new MouseEvent("dblclick", { bubbles: true }))');
  await wait(100);
  const bar = await rectOf('[aria-label="코디네이터 터미널"] > div');
  const before = (await debug()).win;
  await mouse('mouseDown', bar.x - 120, bar.y);
  for (let i = 1; i <= 5; i++) { await mouse('mouseMove', bar.x - 120 + i * 10, bar.y + i * 6, { down: true }); await wait(16); }
  await mouse('mouseUp', bar.x - 70, bar.y + 30);
  await wait(150);
  d = await debug();
  check('코디네이터 창을 머리줄로 끌어 옮긴다', d.win.dx - before.dx > 30 && !d.dragging, d.win);
  await send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 40, y: 200, deltaX: 0, deltaY: 240 });
  await wait(400);
  d = await debug();
  const zoomed = await termScale();
  check('축소한 화면에서도 터미널은 1배로 그린다', d.cam.z < 0.95 && Math.abs(zoomed - 1) < 0.01, { z: d.cam.z, scale: zoomed });
  await js('document.querySelector("canvas").dispatchEvent(new MouseEvent("dblclick", { bubbles: true }))');
  await wait(300);

  // ---- 위쪽 칸 ----
  const folderBtn = await rectOf('nav button[aria-haspopup="dialog"]');
  await click(folderBtn.x, folderBtn.y);
  await wait(150);
  const folders = await js(`[...document.querySelectorAll('[role="dialog"][aria-label="실행 폴더"] button')].map((b) => b.textContent)`);
  check('실행 폴더 목록에 실제 실행 폴더가 있다', folders.some((t) => t.includes('smoke-run')), folders);
  await click(folderBtn.x, folderBtn.y);
  // 새 프로젝트 창: 만들지는 않는다(gh와 네트워크를 쓴다)
  const plus = await rectOf('button[aria-label="새 프로젝트 만들기"]');
  await click(plus.x, plus.y);
  await wait(400);
  const np = await js(`(() => { const d = document.querySelector('dialog.np'); return d && { open: d.open, text: d.innerText, inputs: [...d.querySelectorAll('input')].map((i) => i.name), focused: d.contains(document.activeElement), create: [...d.querySelectorAll('button')].find((b) => b.textContent.startsWith('생성')).disabled }; })()`);
  check('[+]를 누르면 새 프로젝트 창(프로젝트·저장소·이름·코디네이터 모델)이 뜨고, 이름이 비면 만들 수 없다', np && np.open && np.focused && np.create === true && np.inputs.join() === 'repo,name' && ['프로젝트', '이름', '코디네이터', '고급'].every((t) => np.text.includes(t)), np);
  await shot('01b-new-project');
  for (const type of ['keyDown', 'keyUp']) await send('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await wait(200);
  check('Esc를 누르면 새 프로젝트 창이 닫힌다', !(await js(`Boolean(document.querySelector('dialog.np'))`)));
  const gear = await rectOf('button[aria-label="Settings"]');
  await click(gear.x, gear.y);
  await wait(200);
  const sum = await js(`(document.querySelector('[role="dialog"][aria-label="설정"]') || {}).innerText || ''`);
  check('설정 요약에 실제 값(지정 저장소, 사전 점검, 사용량 출처)이 보인다', /owner\/smoke-issues/.test(sum) && /통과/.test(sum) && /코디네이터가 한 번 답한 뒤|statusline/.test(sum), sum.slice(0, 200));
  await shot('02-settings-popup');
  await js(`[...document.querySelectorAll('[role="dialog"][aria-label="설정"] button')].find((b) => b.textContent.includes('설정 열기')).click()`);
  await wait(900);
  check('[설정 열기]가 본창 안에 설정 화면(계정·설치·진행)을 띄운다', (await state()).settingsShown);
  await js('window.terrarium.closeSettings()');
  await wait(200);
  check('프로필 단추는 없다', !(await rectOf('button[aria-label="Profile"]')));
  const usageBtn = await rectOf('button[aria-label="사용량·한도"]');
  await click(usageBtn.x, usageBtn.y);
  await wait(600);
  const lim = await js(`(() => { const d = document.querySelector('[role="dialog"][aria-label="한도"]'); return d ? { text: d.innerText, bars: d.querySelectorAll('[style*="background: #2a2926"]').length } : null; })()`);
  check('사용량 단추를 누르면 계정별 한도 창(Claude·GitHub·Antigravity·Jev)이 열리고, 못 읽은 계정은 막대 없이 이유만', Boolean(lim) && ['Claude', 'GitHub', 'Antigravity', 'Jev(TypeSafe)'].every((n) => lim.text.includes(n)) && !lim.text.includes('Pi ·') && lim.bars === 0 && /첫 답/.test(lim.text), lim);
  await shot('02b-limits');
  const pressJs = (sel) => js(`(() => { const e = document.querySelector(${JSON.stringify(sel)}); if (e) e.click(); return Boolean(e); })()`);
  const dlgText = () => js(`(document.querySelector('[role="dialog"][aria-label="한도"]') || { innerText: '' }).innerText`);
  const briefOnly = !/첫 답을 하면/.test(lim?.text ?? '');
  await pressJs('button[role="tab"][aria-label="상세"]');
  await wait(250);
  const detailText = await dlgText();
  await pressJs('button[role="tab"][aria-label="간략"]');
  await pressJs('button[aria-label="Claude 자세히"]');
  await wait(250);
  const openedText = await dlgText();
  await pressJs('button[aria-label="Claude 자세히"]');
  const pillText = await js(`document.querySelector('button[aria-label="사용량·한도"]').parentElement.innerText`);
  const verText = await js(`(document.querySelector('[aria-label="앱 버전"]') || { innerText: '' }).innerText`);
  check('타워 화면 가운데 아래에 현재 앱 버전만 보인다(옛 안내 문구는 없다)', verText === 'v' + version && !/코디네이터 창에 지시 입력/.test(await js('document.body.innerText')), { verText });
  check('한도 창은 간략 탭이 기본이고, 상세 탭이나 줄 펼치기로 계정별 이유가 보인다. 위쪽 단추는 한 줄 요약', briefOnly && /첫 답을 하면/.test(detailText) && /첫 답을 하면/.test(openedText) && /사용/.test(pillText ?? ''), { briefOnly, detail: detailText?.slice(0, 80), opened: openedText?.slice(0, 80), pill: pillText });
  await click(usageBtn.x, usageBtn.y);
  await wait(200);
  await js(`window.__confirms = 0; window.confirm = () => { window.__confirms += 1; return false; }; window.__terrariumTerm.write('\\r\\n\\x1b]8;;http://127.0.0.1:3000\\x07LINKTEST\\x1b]8;;\\x07\\r\\n')`);
  await wait(300);
  const at = await js(`(() => { const t = window.__terrariumTerm; const b = t.buffer.active; for (let y = 0; y < b.length; y++) { const s = b.getLine(y).translateToString(true); const x = s.indexOf('LINKTEST'); if (x >= 0) { const r = t.element.querySelector('.xterm-screen').getBoundingClientRect(); const cw = r.width / t.cols, ch = r.height / t.rows; return { x: r.left + (x + 2) * cw, y: r.top + (y - b.viewportY + 0.5) * ch }; } } return null; })()`);
  if (at) { await mouse('mouseMove', at.x, at.y); await wait(150); await click(at.x, at.y); await wait(400); }
  const confirms = await js('window.__confirms');
  const opened = (await state()).opened;
  check('터미널 링크를 누르면 경고 창 없이 기본 브라우저로 넘긴다(http://127.0.0.1:3000)', Boolean(at) && confirms === 0 && opened[0] === 'http://127.0.0.1:3000/', { at, confirms, opened });
  const [cw0, ch0] = await test('size');
  await test('resize', [740, 540]);
  await wait(500);
  const inView = await js(`(() => { const W = window.innerWidth, H = window.innerHeight; return ['nav[aria-label="Workspace"]', '[role="toolbar"][aria-label="Status"]'].map((q) => { const r = document.querySelector(q).getBoundingClientRect(); return { q, l: Math.round(r.left), r: Math.round(r.right), t: Math.round(r.top), W, H, ok: r.left >= 0 && r.right <= W && r.top >= 0 && r.top < H - 40 }; }); })()`);
  await shot('02c-small-window');
  check('창을 740×540으로 줄여도 실행 폴더 칸과 사용량·톱니 칸이 창 안에 보인다', inView.every((x) => x.ok), inView);
  await test('resize', [cw0, ch0]);
  await wait(400);
  await test('emit', { channel: 'update:status', payload: { state: 'available', version: '9.9.9' } });
  await wait(200);
  const updText = await js(`(document.querySelector('[role="status"][aria-label="업데이트"]') || {}).innerText || ''`);
  await js(`[...document.querySelectorAll('[role="status"][aria-label="업데이트"] button')].find((b) => b.textContent.includes('나중에')).click()`);
  await wait(200);
  const updGone = !(await rectOf('[role="status"][aria-label="업데이트"]'));
  check('업데이트 알림: 찾은 새 버전을 [업데이트]와 함께 알리고 [나중에]로 숨긴다', /9\.9\.9/.test(updText) && /업데이트/.test(updText) && !/지금 재시작/.test(updText) && updGone, { updText, updGone });

  // ---- 규칙 갱신 알림 ----
  const rulesBar = () => js(`(document.querySelector('[role="status"][aria-label="규칙 갱신"]') || {}).innerText || ''`);
  const rulesRun = readPrefs().currentRun;
  const shown = await until(async () => { const x = await rulesBar(); return /지금 앱 버전과 다릅니다/.test(x) ? x : null; }, 15000);
  await shot('02d-rules');
  await js(`[...document.querySelectorAll('[role="status"][aria-label="규칙 갱신"] button')].find((b) => b.textContent.trim() === '적용')?.click()`);
  const applied = await until(async () => { const x = await rulesBar(); return /규칙을 갱신했습니다/.test(x) ? x : null; }, 30000);
  const back = await until(async () => { const x = await debug(); return x && x.term === 'running' && (await state()).term ? x : null; }, 15000);
  check('규칙이 옛 것이면 알리고, [적용]하면 갱신한 뒤 코디네이터를 다시 띄운다', Boolean(shown) && Boolean(applied) && existsSync(`${rulesRun}/CLAUDE.md`) && Boolean(back), { shown, applied, running: Boolean(back) });
  await js(`[...document.querySelectorAll('[role="status"][aria-label="규칙 갱신"] button')].find((b) => b.textContent.trim() === '닫기')?.click()`);
  await wait(1500);
  check('[닫기]를 누르면 알림이 사라진다', (await rulesBar()) === '');

  // ---- 하달 ----
  const jevSeen = { adv: false, ops: false };
  const jevPoll = setInterval(() => { debug().then((x) => { if (x?.jev?.adv) jevSeen.adv = true; if (x?.jev?.ops) jevSeen.ops = true; }).catch(() => {}); }, 150);
  const logFrom = (await flowLog()).length;
  const hold = `${run}/.smoke-hold`; // 있는 동안 가짜 하달이 끝나지 않는다: 누르는 사이에 창이 움직이지 않게(문제 기록 88)
  writeFileSync(hold, '');
  await typeInTerminal('정렬 기능 하달해줘');
  d = await until(async () => { const x = await debug(); return x && x.sessions.filter((s) => s.role === 'wk' && s.st === 'WORKING').length === 2 ? x : null; }, 12000);
  check('하달하면 워커가 일하는 중으로 뜬다', Boolean(d), d && d.sessions.map((s) => `${s.id}:${s.st}`));
  // 어드바이저 창이 사라지면 오퍼레이터 창이 옮겨 간다. 사라지고 멈춘 뒤에 누른다
  const opHead = () => rectOf('[aria-label="개발 Operator"] > div');
  const op1 = await until(async () => {
    const a = await opHead(); await wait(500); const b = await opHead(); const now = await debug();
    return a && now && !now.sessions.some((s) => s.role === 'adv') && JSON.stringify(a) === JSON.stringify(b) ? b : null;
  }, 12000);
  if (op1) {
    await click(op1.x, op1.y); await click(op1.x, op1.y);
    await wait(300);
    const rows = await js(`document.querySelectorAll('[role="dialog"][aria-label$="workers"] [title="모델은 하네스 라우팅(Jev)이 정합니다"]').length`);
    check('오퍼레이터를 두 번 누르면 그 하달의 워커 2명이 보인다(모델은 읽기 전용)', rows === 2, rows);
    await shot('03-running');
  } else check('오퍼레이터를 두 번 누르면 그 하달의 워커 2명이 보인다(모델은 읽기 전용)', false, '오퍼레이터 창 없음');
  // 도는 동안 창 닫기·폴더 바꾸기: 대화상자 답을 [돌아가기]로 정해 둔다
  const askedBefore = (await state()).asked.length;
  await test('answers', [1, 1]);
  await test('close');
  await wait(300);
  const folderBefore = readPrefs().currentRun;
  const switchedAway = await test('selectRun', `${folderBefore}-other`);
  let st = await state();
  const asked = st.asked.slice(askedBefore);
  check('세션이 도는 동안 실행 폴더를 바꾸면 묻고, 돌아가기면 폴더와 코디네이터가 그대로다', switchedAway === false && asked.length === 2 && readPrefs().currentRun === folderBefore && st.term, { asked: asked.length, switchedAway });
  check('세션이 도는 동안 창을 닫으면 "진행중인 세션이 있습니다." 경고와 [확인]·[돌아가기]가 뜨고, 돌아가기면 창이 남는다', asked[0]?.message === '진행중인 세션이 있습니다.' && JSON.stringify(asked[0].buttons) === '["확인","돌아가기"]' && !st.closing && child.exitCode === null, asked.map((o) => o.message));
  rmSync(hold);
  d = await until(async () => { const x = await debug(); return x && x.coordSt === 'DONE' ? x : null; }, 25000);
  d = d ?? await debug();
  const runEvents = (await flowLog()).slice(logFrom);
  const infos = runEvents.filter((e) => e.type === 'session.spawned').map((e) => e.session);
  const ids = infos.map((s) => s.id).sort();
  const want = ['adv-1', 'op-h1', 'op-h2', 'wk-h1-11', 'wk-h1-12'];
  check('딱 필요한 세션만 뜬다: 어드바이저 1, 하달한 팀의 오퍼레이터 2(개발·테스터), 하달 이슈의 워커 2', JSON.stringify(ids) === JSON.stringify(want), ids);
  const by = Object.fromEntries(infos.map((s) => [s.id, s]));
  check('워커는 자기 하달의 오퍼레이터 아래에 붙는다', by['wk-h1-11']?.parentId === 'op-h1' && by['wk-h1-12']?.parentId === 'op-h1', infos.map((s) => `${s.id}<${s.parentId}`));
  check('오퍼레이터 이름은 맡은 팀이다(개발 Operator, 테스터 Operator). 하달하지 않은 팀(디자인·기획·보안)은 없다', by['op-h1']?.label === '개발 Operator' && by['op-h2']?.label === '테스터 Operator' && !infos.some((s) => /디자인|기획|보안/.test(s.label)), infos.map((s) => s.label));
  check('워커 모델은 하네스가 정한 값이다(claude, gemini)', by['wk-h1-11']?.model === 'claude' && by['wk-h1-12']?.model === 'gemini');
  await wait(800);
  d = await debug();
  const removed = (await flowLog()).slice(logFrom).filter((e) => e.type === 'session.removed').map((e) => e.id).sort();
  check('일이 끝난 세션(조언 통과한 어드바이저, 끝난 워커·오퍼레이터)은 화면에서 사라진다', d.sessions.length === 0 && JSON.stringify(removed) === JSON.stringify(want) && d.coordSt === 'DONE', { left: d.sessions.map((s) => s.id), removed, coord: d.coordSt });
  const live = await js(`(document.querySelector('[role="toolbar"][aria-label="Status"]').textContent.match(/(\\d+) live/) || [])[1]`);
  check('live 수가 0으로 돌아온다', live === '0', live);
  const allLog = await flowLog();
  const flowText = allLog.filter((e) => e.type === 'coordinator.log').map((e) => e.text);
  const order = [/Advisor 호출/, /Jev 조언 판정: 허용/, /개발 Operator · h1 하달/, /Worker #11 호출/, /테스터 Operator · h2 하달/, /Jev 리뷰어 판정 · 이슈 #11/, /모든 하위 세션 완료/].map((re) => flowText.findIndex((t) => re.test(t)));
  check('화면 기록에 흐름이 순서대로 남는다(어드바이저 → Jev 조언 판정 → 하달 → 워커 → 둘째 하달 → 리뷰어 → 완료)', order.every((i, k) => i >= 0 && (k === 0 || i > order[k - 1])), { order, flowText });
  const jevEv = runEvents.filter((e) => e.type === 'jev.active' || (e.type === 'coordinator.log' && /Jev 리뷰어 판정/.test(e.text)));
  const reviewAt = jevEv.findIndex((e) => e.type === 'coordinator.log');
  check('Jev 판정 때 Jev 불빛이 켜진다(조언 판정 → 어드바이저 쪽, 리뷰어 판정 → 오퍼레이터 쪽)', jevSeen.adv && jevSeen.ops && jevEv.some((e) => e.side === 'adv' && e.on) && jevEv.slice(reviewAt).some((e) => e.side === 'ops' && e.on && !e.ms), { jevSeen, jevEv: jevEv.map((e) => e.type === 'jev.active' ? `${e.side}:${e.on}${e.ms ? ':' + e.ms : ''}` : 'review') });
  await shot('04-done');

  // ---- 하위 세션 없는 차례 ----
  const startsBefore = (await flowLog()).filter((e) => e.type === 'run.started').length;
  await typeInTerminal('지금 상태 알려줘');
  await wait(1500);
  const after = await flowLog();
  check('새 지시는 화면을 처음부터 다시 그리지 않는다(새 실행 없이 이어 감)', after.filter((e) => e.type === 'run.started').length === startsBefore && after.some((e) => e.type === 'coordinator.log' && e.text === '❯ 지금 상태 알려줘'));
  d = await debug();
  check('하위 세션 없이 답한 차례에는 세션이 뜨지 않는다', d.sessions.length === 0, d.sessions.map((s) => s.id));
  d = await until(async () => { const x = await debug(); return x && x.coordSt === 'READY' ? x : null; }, 10000);
  check('코디네이터가 잠잠해지면 READY로 돌아간다', d && d.coordSt === 'READY', d && d.coordSt);
  st = await state();
  check('도는 세션이 없으면 창을 닫을 때 묻지 않는다(진행 중 세션 0)', st.busy === 0, st.busy);
  await shot('06-answer-only');

  // ---- /testgo ----
  const tgFrom = (await flowLog()).length;
  jevSeen.adv = false; jevSeen.ops = false;
  await typeInTerminal('/tpreview');
  const previewBar = () => js(`(document.querySelector('[role="status"][aria-label="화면 미리보기"]') || {}).innerText || ''`);
  const barShown = await until(async () => { const x = await previewBar(); return /실제 작업이 아닙니다/.test(x) ? x : null; }, 5000);
  const counts = [];
  const tgEnd = Date.now() + 25000;
  while (Date.now() < tgEnd && !(await flowLog()).slice(tgFrom).some((e) => e.type === 'test.end')) {
    const x = await debug();
    if (x) counts.push({ adv: x.sessions.filter((s) => s.role === 'adv').length, op: x.sessions.filter((s) => s.role === 'op').length, wk: x.sessions.filter((s) => s.role === 'wk').length, labels: x.sessions.filter((s) => s.role === 'op').map((s) => s.label) });
    if (counts.length === 40) await shot('07-testgo');
    await wait(250);
  }
  const maxOf = (k) => Math.max(0, ...counts.map((c) => c[k]));
  const wkSeq = counts.map((c) => c.wk);
  check('/tpreview: 어드바이저 3명과 다섯 팀 오퍼레이터가 모두 뜬다', maxOf('adv') === 3 && maxOf('op') === 5 && JSON.stringify(counts.find((c) => c.op === 5)?.labels) === JSON.stringify(['개발 Operator', '디자인 Operator', '테스터 Operator', '기획 Operator', '보안 Operator']), { adv: maxOf('adv'), op: maxOf('op'), labels: counts.find((c) => c.op === 5)?.labels });
  check('/tpreview: 워커는 한 명씩 늘어 15명이 된다(줄지 않음)', maxOf('wk') === 15 && wkSeq.every((n, i) => i === 0 || n >= wkSeq[i - 1]) && new Set(wkSeq).size >= 8, wkSeq.join(','));
  check('/tpreview: 미리보기라는 설명 띠가 뜨고, 끝나면 사라진다', Boolean(barShown) && (await until(async () => ((await previewBar()) === '' ? true : null), 20000)) === true, barShown);
  check('/tpreview: Jev가 번갈아 켜진다', jevSeen.adv && jevSeen.ops, jevSeen);
  check('/tpreview: 코디네이터에는 보내지 않는다', !(await flowLog()).slice(tgFrom).some((e) => e.type === 'coordinator.log' && e.text === '❯ /tpreview'));
  await wait(600);
  d = await debug();
  check('/tpreview: 정해진 시간이 지나면 시험 전 화면으로 돌아간다(세션 0, READY)', (await flowLog()).slice(tgFrom).some((e) => e.type === 'test.end') && d.sessions.length === 0 && d.coordSt === 'READY', { sessions: d.sessions.length, coord: d.coordSt });
  clearInterval(jevPoll);

  // ---- 설정 화면 ----
  const attached = async () => (await state()).settingsShown;
  await test('openSettings', 'accounts');
  const settings = await attach(/renderer\/index\.html/);
  await wait(900);
  const sjs = settings.js;
  await sjs("document.getElementById('pf-repo').value = 'owner/smoke-issues'; document.getElementById('pf-repo').dispatchEvent(new Event('input'))");
  await sjs("document.getElementById('save').click()");
  await wait(300);
  const confirm = await sjs("({ open: document.getElementById('confirm').open, msg: document.getElementById('confirm-msg').textContent })");
  await sjs("document.getElementById('confirm-yes').click()");
  await wait(800);
  check('설정 [저장] → "저장하시겠습니까?" → 저장하기 → 관제탑으로 돌아온다', confirm.open && !(await attached()) && readPrefs().designatedRepo === 'owner/smoke-issues', confirm);

  // ---- 설정 화면: 계정 상태 ----
  writeFileSync(join(userData, 'signed-out'), '');
  await test('openSettings', 'accounts');
  const acc = () => sjs("Object.fromEntries([...document.querySelectorAll('[data-account]')].map((r) => [r.dataset.account, { state: r.querySelector('.state').textContent, button: r.querySelector('button').hidden ? '' : r.querySelector('button').textContent }]))");
  const accOut = await until(async () => { const x = await acc(); return x.claude.state === '로그인 안 됨' && x.pi.state === '설치됨' ? x : null; }, 15000);
  check('계정: 로그인하지 않은 것과 설치된 프로그램이 보인다', accOut && accOut.claude.button === '로그인' && accOut.pi.button === '', accOut ?? await acc());
  const accAgy = await until(async () => { const x = await acc(); return x.agy?.state.startsWith('연결됨') ? x.agy : null; }, 15000);
  await sjs("document.querySelector('[data-account=agy] button').click()");
  check('계정: Antigravity 줄에 계정이 보이고, 단추가 그 로그인을 연다', accAgy?.state === '연결됨 · fake@example.com' && accAgy.button === '다시 로그인' && await until(async () => (await state()).opened.includes('login:agy'), 15000), accAgy ?? await acc());
  rmSync(join(userData, 'signed-out'));
  await sjs("document.querySelector('[data-account=claude] button').click()");
  const accIn = await until(async () => { const x = await acc(); return x.claude.state.startsWith('연결됨') ? x : null; }, 15000);
  check('계정: 로그인 창이 닫히면 새로 고치지 않아도 연결됨으로 바뀐다', accIn && accIn.claude.state === '연결됨 · fake@example.com' && accIn.claude.button === '다시 로그인' && (await state()).opened.includes('login:claude'), accIn ?? await acc());
  const spin = await sjs("(() => { const b = document.getElementById('ac-refresh'); b.click(); const a = b.querySelector('.ico').getAnimations(); const t = a[0]?.effect.getTiming(); return { count: a.length, turns: t?.iterations, ms: t?.duration, to: a[0]?.effect.getKeyframes().at(-1).transform, state: document.querySelector('[data-account=claude] .state').textContent, still: matchMedia('(prefers-reduced-motion: reduce)').matches }; })()");
  check('계정: [새로 고침]을 누르면 화살표가 한 바퀴 돌고 다시 읽는다', (spin.still || (spin.count === 1 && spin.turns === 1 && spin.to === 'rotate(360deg)')) && spin.state === '확인 중…', spin);
  await until(async () => (await acc()).claude.state.startsWith('연결됨'), 15000);
  writeFileSync(join(out, '09-settings-accounts.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));

  // ---- 설정 화면: 사전 점검이 실행 폴더의 저장소를 스스로 찾는다 ----
  const beforePreflight = readPrefs(), runConfig = readFileSync(`${run}/harness.json`, 'utf8');
  writeFileSync(`${run}/harness.json`, JSON.stringify({ ...JSON.parse(runConfig), targetRepo: 'owner/smoke-app', targetRemote: 'https://github.com/owner/smoke-app.git' }));
  const preflight = async () => {
    await sjs("document.getElementById('pf-run').click()");
    return until(async () => { const x = await sjs("({ seen: document.querySelector('#pf-result .recognized')?.textContent ?? '', rows: [...document.querySelectorAll('#pf-result .checks li')].map((li) => li.textContent) })"); return x.seen ? x : null; }, 60000);
  };
  await sjs("document.getElementById('pf-repo').value = ''");
  const linked = await preflight();
  check('사전 점검: 입력란을 비워도 실행 폴더의 두 저장소를 찾아 점검하고, 무엇으로 인식했는지 보인다', linked && ['smoke-run', 'owner/smoke-issues', 'owner/smoke-app'].every((t) => linked.seen.includes(t)) && linked.rows.some((r) => /^통과 지정 저장소 owner\/smoke-issues 비공개/.test(r)) && linked.rows.some((r) => /^통과 대상 저장소 owner\/smoke-app/.test(r)), linked);
  await sjs("document.getElementById('pf-result').scrollIntoView()");
  writeFileSync(join(out, '09-settings-preflight.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  writeFileSync(`${run}/harness.json`, runConfig);
  const alone = await preflight();
  check('사전 점검: GitHub에 없는 프로젝트는 실패가 아니라 경고이고, 터미널 명령을 시키지 않는다', alone && alone.seen.includes('GitHub에 연결 안 됨') && alone.rows.some((r) => /^경고 대상 저장소/.test(r) && r.includes('그대로 써도 됩니다') && !r.includes('setup.mjs')), alone);
  writeFileSync(join(userData, 'prefs.json'), JSON.stringify(beforePreflight)); // 이 시험에는 Jev 키가 없어 점검이 실패로 적힌다

  await test('openSettings', 'accounts');
  await wait(900);
  const gm = () => sjs("({ off: document.getElementById('gm-box').disabled, cli: document.querySelector('[name=gm-cli]:checked').value, state: document.getElementById('gm-state').textContent, verify: document.getElementById('gm-verify').disabled, scope: document.getElementById('gm-scope').textContent })");
  const first = await until(async () => { const x = await gm(); return x.state.startsWith('상태: 꺼짐') ? x : null; }, 15000);
  check('설정 화면의 Antigravity 워커: 기본은 Pi, 고른 실행 폴더에만 적용', first && !first.off && !first.verify && first.cli === 'pi' && first.scope.includes('smoke-run'), first ?? await gm());
  const wl = () => sjs("({ off: document.getElementById('wl-select').disabled, value: document.getElementById('wl-select').value, state: document.getElementById('wl-state').textContent, scope: document.getElementById('wl-scope').textContent })");
  const wl0 = await until(async () => { const x = await wl(); return x.state.startsWith('자동: ') ? x : null; }, 15000);
  await sjs("(() => { const s = document.getElementById('wl-select'); s.value = '3'; s.dispatchEvent(new Event('change')); })()");
  const wl3 = await until(async () => { const x = await wl(); return x.state.startsWith('직접 정함: 3개') ? x : null; }, 15000);
  await sjs("(() => { const s = document.getElementById('wl-select'); s.value = 'auto'; s.dispatchEvent(new Event('change')); })()");
  const wl1 = await until(async () => { const x = await wl(); return x.state.startsWith('자동: ') && !x.off ? x : null; }, 15000);
  check('설정 화면의 동시 워커 수: 기본은 자동(학습 중 안내), 3개로 바꾸면 바로 저장되고, 자동으로 되돌릴 수 있다', Boolean(wl0) && wl0.value === 'auto' && /학습 중/.test(wl0.state) && wl0.scope.includes('smoke-run') && Boolean(wl3) && wl3.value === '3' && Boolean(wl1) && wl1.value === 'auto', { wl0, wl3, wl1 });
  await sjs("document.querySelector('[name=gm-cli][value=agy]').click(); document.getElementById('save').click()");
  await wait(300);
  const detail = await sjs("document.getElementById('confirm-detail').textContent");
  await sjs("document.getElementById('confirm-yes').click()");
  await until(async () => ((await attached()) ? null : true), 8000);
  const rowsRun = readPrefs().currentRun;
  const local = (() => { try { return JSON.parse(readFileSync(`${rowsRun}/operator.local.json`, 'utf8')); } catch { return {}; } })();
  check('agy로 바꾸고 [저장]하면 그 실행 폴더의 operator.local.json에 적힌다', /Antigravity/.test(detail) && local.runners?.gemini?.cli === 'agy', { detail });
  await test('openSettings', 'accounts');
  await wait(900);
  const saved = await until(async () => { const x = await gm(); return x.cli === 'agy' && x.state.includes('켜짐') ? x : null; }, 15000);
  check('다시 열면 agy가 골라져 있고 "확인 필요"로 보인다', saved && saved.state === '상태: 켜짐 · 확인 필요', saved ?? await gm());
  await sjs("document.querySelector('[data-tab=agents]').click()");
  const agents = await until(async () => { const x = await sjs("({ count: document.getElementById('ag-count').textContent, states: [...document.querySelectorAll('#tab-agents .agent .state')].map((e) => e.textContent), tools: document.querySelectorAll('#ag-tools code').length, icons: [...document.images].length, broken: [...document.images].filter((i) => !i.complete || !i.naturalWidth).map((i) => i.getAttribute('src')) })"); return /감지됨/.test(x.count) && !x.broken.length ? x : null; }, 15000);
  check('설정의 에이전트 화면: 세 에이전트의 감지 상태, 허용 도구, 회사 아이콘이 보인다', agents && agents.states.length === 3 && agents.states.filter((s) => s === '감지됨').length === Number(agents.count.split('개')[0]) && agents.tools > 5 && agents.icons > 5, agents);
  await wait(400); // 탭을 바꾼 뒤 다시 그려질 때까지
  writeFileSync(join(out, '10-settings-agents.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  const found = await sjs("(() => { const s = document.getElementById('nav-search'); s.value = 'Jev 키'; s.dispatchEvent(new Event('input')); const shown = [...document.querySelectorAll('[data-tab]')].filter((b) => !b.hidden).map((b) => b.dataset.tab); s.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); const crumb = document.getElementById('crumb').textContent; s.value = ''; s.dispatchEvent(new Event('input')); return { shown, crumb, after: [...document.querySelectorAll('[data-tab]')].filter((b) => !b.hidden).length }; })()");
  check('설정 검색: "Jev 키"를 치면 계정만 남고 Enter로 열리며, 지우면 메뉴가 돌아온다', JSON.stringify(found.shown) === '["accounts"]' && found.crumb === '계정' && found.after === 9, found);
  // ---- 설정 화면: 오류 기록 ----
  await sjs("document.querySelector('[data-tab=errors]').click()");
  const er = () => sjs("({ on: document.getElementById('er-send').checked, can: !document.getElementById('er-send').disabled, none: document.getElementById('er-none').hidden, rows: [...document.querySelectorAll('.report')].map((r) => r.textContent) })");
  const erFirst = await until(async () => { const x = await er(); return x.can ? x : null; }, 10000);
  check('오류 기록 탭: 보내기는 처음에 꺼져 있다', erFirst && !erFirst.on && erFirst.none, erFirst ?? await er());
  const SECRET = '시험용 화면 오류 비밀값';
  const throwInPage = () => sjs(`setTimeout(() => { throw new Error(${JSON.stringify(SECRET)}); }, 0); Promise.reject(new Error(${JSON.stringify(SECRET)})); 0`);
  await throwInPage();
  const broken = await sjs("window.__terrariumBridge.invoke('test:panic').then(() => '답함', (e) => e.message)");
  const brokenTold = await until(async () => (await state()).asked.find((a) => /오류가 나 끝내지 못했습니다/.test(a.message)), 5000);
  check('뒤에서 돌던 일이 죽으면 화면이 기다리지 않고 실패를 받고, 사용자에게 알린다', /오류가 나 끝내지 못했습니다/.test(broken) && Boolean(brokenTold), { broken, brokenTold });
  const erRows = await until(async () => { await sjs("document.getElementById('er-refresh').click()"); await wait(200); const x = await er(); return x.rows.length >= 2 ? x.rows : null; }, 5000);
  check('화면 오류와 panic이 기록에 남고 난 자리가 보인다', erRows?.some((t) => t.includes('화면 오류') && t.includes(SECRET)) && erRows.some((t) => /하던 일이 끊김.*rust\/shell\/src\/handlers\.rs:\d+/.test(t)), erRows);
  await wait(1500);
  check('꺼져 있으면 아무것도 보내지 않는다', reported.length === 0, reported.length);
  await sjs("document.getElementById('er-send').click()");
  await until(async () => (readPrefs().sendErrors === true ? true : null), 5000);
  await wait(1500);
  check('켜기 전의 기록은 보내지 않는다', reported.length === 0, reported.length);
  await throwInPage();
  await until(async () => (reported.length ? true : null), 8000);
  const sentEvent = reported[0] && JSON.parse(reported[0].body.split('\n')[2]);
  check('켠 뒤에 난 오류는 메시지 없이 보낸다', reported.length === 1 && reported[0].url === '/api/7/envelope/' && /sentry_key=smoke/.test(reported[0].auth) && sentEvent.tags.kind === 'screen' && !reported[0].body.includes('비밀값'), reported);
  await sjs("document.querySelector('#tab-errors details').open = true; document.querySelector('main').scrollTop = 0");
  await wait(300);
  writeFileSync(join(out, '18-settings-errors.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  await sjs("document.getElementById('er-send').click()");
  await until(async () => (readPrefs().sendErrors === false ? true : null), 5000);
  await sjs("document.getElementById('er-clear').click()");
  const erEmpty = await until(async () => { const x = await er(); return x.rows.length === 0 && !x.on ? x : null; }, 5000);
  check('끄고 [모두 지우기]를 누르면 기록이 없어진다', Boolean(erEmpty), erEmpty ?? await er());
  // 일부러 낸 오류는 아래의 "화면 오류 없음" 검사에서 뺀다
  for (let i = errors.length - 1; i >= 0; i--) if (errors[i].includes(SECRET)) errors.splice(i, 1);
  await sjs("document.querySelector('[data-tab=agents]').click()");
  await sjs("document.getElementById('ag-claude').open = false; document.getElementById('ag-agy').open = true; document.getElementById('gm-box').scrollIntoView({ block: 'center' })");
  await wait(300);
  writeFileSync(join(out, '08-gemini-settings.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  await sjs("document.getElementById('gm-verify').click()");
  const verified = await until(async () => { const x = await sjs("({ text: document.getElementById('gm-result').textContent, verify: document.getElementById('gm-verify').disabled })"); return /실패: agy를 쓰지 않습니다/.test(x.text) && !x.verify ? x : null; }, 60000);
  check('[agy 확인하기]는 확인 명령을 돌려 결과를 화면에 보이고 단추를 다시 켠다', Boolean(verified), verified ?? await sjs("document.getElementById('gm-result').textContent"));
  // ---- 설정 화면: 역할마다 모델 고르기 ----
  const saveModels = async () => { await sjs("document.getElementById('save').click()"); await wait(300); const text = await sjs("document.getElementById('confirm-detail').textContent"); await sjs("document.getElementById('confirm-yes').click()"); return text; };
  const modelFile = () => { try { return JSON.parse(readFileSync(`${rowsRun}/models.local.json`, 'utf8')); } catch { return null; } };
  const moRows = (tab) => sjs(`[...document.querySelectorAll('#tab-${tab} .mo-list > .agent')].map((r) => ({ id: r.dataset.company, name: r.querySelector('b').textContent, open: r.tagName === 'DETAILS', text: r.textContent }))`);
  const moPick = (tab, id) => sjs(`document.querySelector('#tab-${tab} [data-key="${tab}/${id}"]').click()`);
  await test('openSettings', 'worker');
  const workerRows = await until(async () => { const x = await moRows('worker'); return x.length === 4 ? x : null; }, 20000);
  check('워커 탭: 회사 넷이 모두 펼쳐지고, 연결 안 된 회사는 "비활성화"와 이유가 뜬다', workerRows && workerRows.map((r) => r.name).join() === 'Claude,Antigravity,Meta,OpenCode' && workerRows.every((r) => r.open) && /비활성화 · agy 확인 필요/.test(workerRows[1].text) && /Gemini Neon/.test(workerRows[1].text) && /비활성화 · API 키 없음/.test(workerRows[3].text) && !/비활성화/.test(workerRows[0].text + workerRows[2].text), workerRows);
  await sjs("document.querySelectorAll('#tab-worker details').forEach((d) => { d.open = true; })");
  await wait(200);
  await moPick('worker', 'claude-haiku-5-5');
  await moPick('worker', 'claude-opus-5-6');
  await moPick('worker', 'meta/muse-spark-1.3-contributor');
  const third = await sjs("document.querySelector('#tab-worker [data-key=\"worker/claude-fable-5-2\"]').disabled");
  writeFileSync(join(out, '15-settings-worker.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  await sjs('window.__alert = undefined; window.alert = (m) => { window.__alert = m; };');
  await saveModels();
  const refused = await until(() => sjs('window.__alert ?? null'), 20000);
  check('권한이 없는 모델은 저장하지 않고 이유를 보인다. 회사마다 둘까지만 체크된다', third === true && /muse-spark-1\.3-contributor/.test(refused ?? '') && modelFile() === null && (await attached()), { third, refused });
  await moPick('worker', 'meta/muse-spark-1.3-contributor');
  const workerText = await saveModels();
  await until(async () => ((await attached()) ? null : true), 20000);
  check('고른 워커 모델이 그 실행 폴더의 models.local.json에 적힌다', modelFile()?.workers?.claude?.쉬움 === 'claude-sonnet-5-5' && modelFile().workers.claude.어려움 === 'claude-opus-5-6' && modelFile().workers.muse?.모두 === 'meta/muse-spark-1.3' && !modelFile().workers.opencode && !modelFile().workers.gemini && /쓰지 않음: Antigravity, OpenCode/.test(workerText), { workerText, file: modelFile() });
  // OpenCode: 검색해서 고르고, 연결하기 전에도 저장된다
  const openLines = () => sjs("({ shown: [...document.querySelectorAll('#tab-worker [data-company=opencode] .mo-model')].filter((l) => !l.hidden).map((l) => l.querySelector('span').textContent), count: document.querySelector('#tab-worker .mo-search span')?.textContent })");
  const search = (q) => sjs(`{ const i = document.querySelector('#tab-worker [data-key="worker/opencode/search"]'); i.value = ${JSON.stringify(q)}; i.dispatchEvent(new Event('input')); }`);
  // 앞에서 그린 목록에 표시를 해 두고, 다시 읽어 새로 그린 목록이 나올 때까지 기다린다(옛 목록을 보고 넘어가면 다시 그리는 틈에 걸린다)
  await sjs("document.querySelector('#tab-worker [data-company=opencode]').dataset.before = '1'");
  await test('openSettings', 'worker');
  await until(() => sjs("(() => { const c = document.querySelector('#tab-worker [data-company=opencode]'); return Boolean(c) && !c.dataset.before && c.querySelectorAll('.mo-model').length === 4 && document.getElementById('dirty').hidden; })()"), 20000);
  await sjs("document.querySelector('#tab-worker [data-company=opencode]').open = true");
  await wait(200);
  await search('KIMI pro');
  const one = await openLines();
  await moPick('worker', 'opencode-go/kimi-k3.1-pro');
  await search('glm');
  const kept = await openLines();
  await sjs("document.querySelector('#tab-worker .mo-search').scrollIntoView({ block: 'center' })");
  await wait(200);
  writeFileSync(join(out, '17-settings-opencode-search.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  const openText = await saveModels();
  await until(async () => ((await attached()) ? null : true), 20000);
  check('OpenCode는 검색해서 고르고, 체크한 것은 검색과 상관없이 보이며, 연결 전에도 저장된다', one.shown.join() === 'kimi-k3.1-pro' && one.count === '1개 찾음' && kept.shown.join() === 'glm-5.3,kimi-k3.1-pro' && modelFile()?.workers?.opencode?.모두 === 'opencode-go/kimi-k3.1-pro' && modelFile().workers.muse?.모두 === 'meta/muse-spark-1.3' && /아직 연결 안 됨: OpenCode/.test(openText), { one, kept, openText, file: modelFile() });
  await test('openSettings', 'coordinator');
  await wait(900); // 앞에서 그린 목록이 아니라 다시 읽은 목록을 보게
  const coRows = await until(async () => { const x = await moRows('coordinator'); return x.length === 4 ? x : null; }, 20000);
  const coRow = (name) => coRows?.find((r) => r.text.includes(name))?.text ?? '';
  check('코디네이터 탭: Claude와 Meta는 고를 수 있고, OpenCode는 연결부터, Antigravity는 agy를 켠 뒤에 고른다', coRows && coRows[0].open && /연결됨 · 사용 안 함/.test(coRow('Meta')) && /비활성화.*계정에서 연결/.test(coRow('OpenCode')) && /(agy 확인 필요|agy 구독으로만).*에이전트에서 보기/.test(coRow('Antigravity')), coRows);
  await sjs("document.querySelector('#tab-coordinator details').open = true");
  await wait(200);
  await moPick('coordinator', 'claude-opus-5-6');
  writeFileSync(join(out, '16-settings-coordinator.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  const coText = await saveModels();
  await until(async () => ((await attached()) ? null : true), 20000);
  const again = await until(async () => { const x = await debug(); return x && x.term === 'running' ? x : null; }, 15000);
  check('코디네이터 모델을 저장하면 터미널이 다시 뜬다', modelFile()?.coordinator === 'claude-opus-5-6' && Boolean(modelFile()?.workers) && /다시 뜹니다\. 대화는 이어집니다/.test(coText) && Boolean(again), { coText, file: modelFile() });
  // 오퍼레이터: 연결된 다른 회사도 고를 수 있고, 연결 전인 회사와 아직 열지 않은 회사는 고를 수 없다
  await test('openSettings', 'operator');
  await wait(900);
  const opRows = await until(async () => { const x = await moRows('operator'); return x.length === 4 ? x : null; }, 20000);
  const opRow = (name) => opRows?.find((r) => r.text.includes(name))?.text ?? '';
  check('오퍼레이터 탭: Claude와 Meta는 고를 수 있고, OpenCode는 연결부터, Antigravity는 agy를 켠 뒤에 고른다', /기본값/.test(opRow('Claude')) && /연결됨 · 사용 안 함/.test(opRow('Meta')) && /비활성화.*계정에서 연결/.test(opRow('OpenCode')) && /(agy 확인 필요|agy 구독으로만).*에이전트에서 보기/.test(opRow('Antigravity')), opRows);
  await sjs("document.querySelector('#tab-operator details[data-company=muse]').open = true");
  await wait(200);
  await moPick('operator', 'meta/muse-spark-1.3');
  await wait(200);
  writeFileSync(join(out, '18-settings-operator.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  const opText = await saveModels();
  await until(async () => ((await attached()) ? null : true), 20000);
  check('오퍼레이터를 Meta 모델로 저장하면 적히고, 조사는 Claude로 한다고 알린다', modelFile()?.operator === 'meta/muse-spark-1.3' && modelFile().coordinator === 'claude-opus-5-6' && /muse-spark-1\.3 \(다음 하달부터\. 조사는 Claude로 합니다\)/.test(opText), { opText, file: modelFile() });
  await test('openSettings', 'agents');
  await wait(900); // 설정이 저장된 값을 다시 읽을 때까지
  const usedLine = await until(async () => { const x = await sjs("document.querySelector('#ag-claude .models').parentElement.textContent"); return /이 실행 폴더/.test(x) ? x : null; }, 20000);
  check('에이전트 탭의 워커 모델은 이 실행 폴더에서 고른 것이다', /claude-opus-5-6/.test(usedLine ?? '') && !/haiku/.test(usedLine ?? ''), usedLine);
  // ---- 설정 화면: 오퍼레이터 컴퓨터 ----
  await sjs("document.querySelector('[data-tab=computers]').click(); document.getElementById('pc-add').click(); document.getElementById('pc-add').click()");
  const pcFill = (rows) => sjs(`(() => { const rows = ${JSON.stringify(rows)}; [...document.querySelectorAll('.computer')].forEach((row, i) => [...row.querySelectorAll('input')].forEach((input, j) => { if (rows[i]) { input.value = rows[i][j]; input.dispatchEvent(new Event('input')); } })); })()`);
  const pcSave = async () => { await sjs("document.getElementById('save').click()"); await wait(300); await sjs("document.getElementById('confirm-yes').click()"); await wait(800); };
  const pcRows = () => sjs("[...document.querySelectorAll('.computer')].map((r) => [...r.querySelectorAll('input')].map((i) => i.value).join('|'))");
  await pcFill([['작업실 PC', '192.168.0.10', 'dev', '22'], ['서버', 'build.local', '', '']]);
  await pcSave();
  const pcStored = readPrefs().computers;
  check('설정의 컴퓨터: +로 두 줄을 더해 [저장]하면 적히고 관제탑으로 돌아온다', !(await attached()) && JSON.stringify(pcStored) === JSON.stringify([{ name: '작업실 PC', host: '192.168.0.10', user: 'dev', port: 22 }, { name: '서버', host: 'build.local', user: '', port: null }]), pcStored);
  await test('openSettings', 'accounts');
  await wait(900);
  const pcAgain = await until(async () => { const x = await pcRows(); return x.length === 2 ? x : null; }, 15000);
  check('다시 열면 등록한 컴퓨터가 보인다', JSON.stringify(pcAgain) === JSON.stringify(['작업실 PC|192.168.0.10|dev|22', '서버|build.local||']), pcAgain ?? await pcRows());
  await sjs("document.querySelector('[data-tab=computers]').click()");
  await wait(400);
  writeFileSync(join(out, '12-settings-computers.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  // 오퍼레이터를 돌릴 곳: 토큰이 있어야 켜지고, 토큰은 잠긴 파일에만 있다
  const remoteFile = () => { try { return JSON.parse(readFileSync(join(userData, 'operator-remote.json'), 'utf8')); } catch { return null; } };
  const rmFirst = await sjs("({ hidden: document.getElementById('rm-panel').hidden, where: document.getElementById('rm-where').value, options: [...document.getElementById('rm-where').options].map((o) => o.textContent), check: document.getElementById('rm-check').disabled })");
  check('오퍼레이터를 돌릴 곳: 처음은 이 PC이고 등록한 컴퓨터를 고를 수 있다', !rmFirst.hidden && rmFirst.where === '' && rmFirst.check && JSON.stringify(rmFirst.options) === JSON.stringify(['이 PC', '작업실 PC (192.168.0.10)', '서버 (build.local)']), rmFirst);
  await sjs("window.__alert = undefined; window.alert = (m) => { window.__alert = m; }; (() => { const s = document.getElementById('rm-where'); s.value = '작업실 PC'; s.dispatchEvent(new Event('change')); })()");
  await pcSave();
  const rmNoToken = await sjs('window.__alert ?? ""');
  check('Claude 토큰 없이는 다른 컴퓨터로 바꾸지 않는다', /토큰/.test(rmNoToken) && !remoteFile()?.on && (await attached()), rmNoToken);
  await sjs("document.getElementById('rm-check').click()");
  const rmCheck = await until(async () => { const x = await sjs("document.getElementById('rm-result').textContent"); return /닿지 못했습니다/.test(x) ? x : null; }, 20000);
  check('[연결 확인]은 닿지 못한 이유를 보인다', Boolean(rmCheck), rmCheck ?? await sjs("document.getElementById('rm-result').textContent"));
  await sjs("document.getElementById('rm-panel').scrollIntoView({ block: 'end' })");
  await wait(300);
  writeFileSync(join(out, '14-settings-remote.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  await sjs("(() => { const t = document.getElementById('rm-token'); t.value = 'smoke-token-value'; t.dispatchEvent(new Event('input')); })()");
  await pcSave();
  const rmOn = remoteFile();
  const sealed = readFileSync(join(userData, 'operator-remote-token.bin'), 'latin1');
  check('토큰을 넣고 저장하면 켜지고, 토큰은 어느 설정 파일에도 그대로 적히지 않는다', rmOn?.on === true && rmOn.computer.host === '192.168.0.10' && !`${sealed}${JSON.stringify(rmOn)}${JSON.stringify(readPrefs())}`.includes('smoke-token-value'), rmOn);
  await test('openSettings', 'computers');
  await wait(900);
  await until(async () => (await sjs("document.getElementById('rm-where').value")) === '작업실 PC', 15000);
  // 오퍼레이터 서버: 다른 컴퓨터를 고른 뒤에만 보이고, 누를 때만 확인하며, 닿지 못하면 까닭을 보인다
  const sv = () => sjs("({ hidden: document.getElementById('sv-box').hidden, quiet: document.getElementById('sv-state').hidden, busy: document.getElementById('sv-check').disabled, says: document.getElementById('sv-state').textContent })");
  const svFirst = await until(async () => { const x = await sv(); return x.hidden ? null : x; }, 10000);
  check('오퍼레이터 서버 칸은 켤 것 없이 보이고, 누르기 전에는 확인하지 않는다', svFirst?.quiet === true && !svFirst.busy, svFirst);
  await sjs("document.getElementById('sv-check').click()");
  const svSeen = await until(async () => { const x = await sv(); return /닿지 못함/.test(x.says) ? x : null; }, 30000);
  check('[지금 확인]은 서버를 보고, 닿지 못하면 까닭을 보인다', /닿지 못함\n.*닿지 못했습니다/.test(svSeen?.says ?? '') && !svSeen.busy, svSeen ?? await sv());
  await sjs("document.getElementById('sv-box').scrollIntoView({ block: 'end' })");
  await wait(300);
  writeFileSync(join(out, '15-settings-server.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  const [pcW, pcH] = await test('size');
  await test('resize', [720, 520]);
  await wait(700);
  const narrow = await sjs("(() => { const m = document.querySelector('main'); const right = Math.max(...[...document.querySelectorAll('.computer > *')].map((e) => e.getBoundingClientRect().right)); return { width: innerWidth, right: Math.round(right), overflow: m.scrollWidth - m.clientWidth }; })()");
  check('좁은 창(720)에서도 컴퓨터 줄이 화면 밖으로 넘치지 않는다', narrow.width < 800 && narrow.right <= narrow.width && narrow.overflow <= 0, narrow);
  writeFileSync(join(out, '13-settings-narrow.png'), Buffer.from((await settings.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  await test('resize', [pcW, pcH]);
  await wait(500);
  await sjs("window.alert = (m) => { window.__alert = m; }; document.querySelectorAll('.computer button')[1].click(); document.getElementById('pc-add').click()");
  await pcFill([['작업실 PC', '192.168.0.10', 'dev', '22'], ['나쁜 주소', '-oProxyCommand=x', '', '']]);
  await pcSave();
  const pcRefused = await sjs('window.__alert ?? ""');
  check('틀린 주소는 저장하지 않고 이유를 알린다', /주소/.test(pcRefused) && readPrefs().computers.length === 2 && (await attached()), pcRefused);
  await pcFill([['작업실 PC', '192.168.0.10', 'dev', '22'], ['', '', '', '']]);
  await pcSave();
  const pcLeft = readPrefs().computers;
  check('뺀 컴퓨터와 빈 줄은 저장되지 않는다', pcLeft.length === 1 && pcLeft[0].name === '작업실 PC', pcLeft);
  // 고른 컴퓨터를 목록에서 빼면 이 PC로 돌아간다
  await js('window.terrarium.saveComputers([])');
  check('돌리던 컴퓨터를 목록에서 빼면 오퍼레이터는 이 PC로 돌아온다', remoteFile()?.on === false && (await js('window.terrarium.remote.get()')).name === '', remoteFile());
  await js('window.terrarium.closeSettings()');
  const limits = await js('window.terrarium.usage.limits()');
  const g = limits.find((r) => r.name === 'Antigravity');
  check('한도 창의 Antigravity 줄이 agy 남은 한도를 쓴 양으로 보인다', g?.role === 'Gemini 모델 (agy)' && JSON.stringify(g.meters.map((m) => m.pct)) === '[0,6]', g);
  const usage2 = await rectOf('button[aria-label="사용량·한도"]');
  await click(usage2.x, usage2.y);
  await wait(900);
  await shot('09-gemini-limits');
  await click(usage2.x, usage2.y);
  // 설정에서 새로 설치한 것처럼, 화면을 거치지 않고 실행 폴더가 바뀐 경우(문제 기록 65)
  const chip = () => js(`document.querySelector('nav button[aria-haspopup="dialog"]').textContent`);
  const chipBefore = await chip();
  const newRun = join(userData, 'runs', 'smoke-second').replace(/\\/g, '/');
  mkdirSync(`${newRun}/handoffs`, { recursive: true });
  writeFileSync(`${newRun}/harness.json`, JSON.stringify({ harnessDir, designatedRepo: 'owner/smoke-issues', projectName: 'memo', runDir: newRun }, null, 2));
  const switched = await test('selectRun', newRun);
  const chipAfter = await until(async () => { const x = await chip(); return x.includes('smoke-second') ? x : null; }, 5000);
  check('새로 설치한 실행 폴더로 바뀌면 왼쪽 위 폴더 칸도 그 폴더가 된다', switched === true && chipBefore.includes('smoke-run') && Boolean(chipAfter) && (await debug()).folder === newRun, { switched, chipBefore, chipAfter: chipAfter ?? await chip(), current: readPrefs().currentRun });
  check('콘솔 오류가 없다', errors.length === 0, errors.slice(0, 5));
  settings.close();
  // 껍데기에만 있는 확인: 화면이 쓰는 다리의 모양
  const shape = await js(`(() => { const walk = (o, p) => Object.keys(o).flatMap((k) => (o[k] && typeof o[k] === 'object') ? walk(o[k], p + k + '.') : [p + k + ':' + typeof o[k]]); return walk(window.terrarium, '').sort(); })()`);
  writeFileSync(join(out, 'bridge-shape.json'), JSON.stringify(shape, null, 2));
  page.close();
}

try {
  await Promise.race([smoke(), wait(240000).then(() => { throw new Error('240초 안에 끝나지 않음'); })]);
} catch (e) {
  check('스모크가 끝까지 돌았다', false, String(e?.stack ?? e).slice(0, 600));
}
await Promise.all(explained);
// 창을 닫는 길까지 확인한다. 끝나지 않으면 프로세스 트리를 끝낸다(내가 띄운 것만).
if (child.exitCode === null) spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
writeFileSync(join(out, 'results.json'), JSON.stringify(results, null, 2));
await wait(1500);
try { rmSync(tmp, { recursive: true, force: true, maxRetries: 5 }); } catch { /* 가짜 코디네이터가 아직 잡고 있음 */ }
const failed = results.filter((x) => !x.ok).length;
console.log(failed ? `SMOKE FAILED: ${failed} of ${results.length}` : `SMOKE OK: ${results.length} checks`);
process.exit(failed ? 1 : 0);
