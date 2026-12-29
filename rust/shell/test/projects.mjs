// 모든 프로젝트 화면(app/tower/projects.js)을 진짜 앱에서 마우스와 글쇠로 다뤄 본다.
//   node rust/shell/test/projects.mjs <Terrarium.exe> [--out <폴더>] [--size <폭>x<높이>]
// Terrarium.exe는 `cargo build --features testhooks`로 만든 것이어야 한다. 임시 앱 데이터와 임시 실행 폴더만 쓰고 코디네이터는 가짜다.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { isolatedApp } from './isolated.mjs';
import { explain, trail } from './trail.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const exe = resolve(process.argv[2] ?? '');
if (!process.argv[2] || !existsSync(exe)) { console.error('사용법: node projects.mjs <Terrarium.exe> [--out <폴더>]'); process.exit(2); }
const option = (name) => { const i = process.argv.indexOf(name); return i > 0 ? process.argv[i + 1] : null; };
const out = resolve(option('--out') ?? join(root, 'app', 'out', 'projects'));
const [W, H] = (option('--size') ?? '1440x900').split('x').map(Number);
mkdirSync(out, { recursive: true });

// ---- 실행 폴더 넷: 일하는 중(코디네이터가 켜질 곳), 정지됨, 답 필요, 대기 중 ----
const tmp = mkdtempSync(join(tmpdir(), 'terrarium-projects-'));
const { appDir, harnessDir, env: baseEnv } = isolatedApp(root, join(tmp, 'repo'));
const userData = join(tmp, 'userdata');
mkdirSync(userData);
const folder = (name) => join(tmp, name).replace(/\\/g, '/');
const json = (file, v) => writeFileSync(file, JSON.stringify(v));
function project(name, handoffs = []) {
  const run = folder(name);
  mkdirSync(`${run}/handoffs`, { recursive: true });
  json(`${run}/harness.json`, { harnessDir, designatedRepo: 'owner/smoke-issues', projectName: name, runDir: run });
  for (const h of handoffs) handoff(run, h);
  return run;
}
function handoff(run, { n, team = 'dev', issues, workers, running }) {
  const d = `${run}/handoffs/h${n}`;
  const startedAt = new Date(Date.now() - 4 * 60000).toISOString();
  const endedAt = running ? null : new Date().toISOString();
  mkdirSync(d, { recursive: true });
  json(`${d}/session.json`, { mode: 'work', issues, pid: running ? process.pid : 1, startedAt, endedAt });
  json(`${d}/dispatch.json`, { team, mode: 'work', requested: issues, live: issues, excluded: [], startedAt, endedAt, sessionOk: running ? null : true });
  writeFileSync(`${d}/workers.jsonl`, workers.flatMap(([issue, model, status]) => [{ event: 'start', issue, model }, ...(status ? [{ event: 'end', issue, status, attempts: 1 }] : [])]).map((x) => JSON.stringify(x)).join('\n') + '\n');
}
const booking = project('booking-app', [
  { n: 1, team: 'design', issues: [21], workers: [[21, 'gemini', '완료']], running: true },
  { n: 2, issues: [22, 23, 24], workers: [[22, 'claude'], [23, 'muse']], running: true },
]);
const stock = project('stock-tool', [{ n: 7, issues: [6, 7], workers: [[6, 'claude', '완료'], [7, 'claude', '막힘']] }]);
const notes = project('lab-notes', [{ n: 3, issues: [12], workers: [[12, 'claude', '결정필요']] }]);
const site = project('company-site');
const runs = [booking, stock, notes, site];
const { version } = JSON.parse(readFileSync(join(appDir, 'package.json'), 'utf8'));
const prefsFile = join(userData, 'prefs.json');
json(prefsFile, { currentRun: booking, extraRuns: runs, preflightOk: true, preflightApp: version });
const currentRun = () => JSON.parse(readFileSync(prefsFile, 'utf8')).currentRun;

const port = 9800 + (process.pid % 190);
const child = spawn(exe, [], {
  cwd: root, stdio: ['ignore', 'inherit', 'inherit'],
  env: { ...baseEnv, TERRARIUM_APP_DIR: appDir, TERRARIUM_USER_DATA: userData, TERRARIUM_SMOKE: out, TERRARIUM_CDP_PORT: String(port), TERRARIUM_FAKE_CLAUDE: join(appDir, 'test', 'fake-coordinator.mjs'), HARNESS_AGY_BIN: join(appDir, 'test', 'fake-agy.mjs'), HARNESS_CLAUDE_BIN: join(appDir, 'test', 'fake-models.mjs'), HARNESS_PI_BIN: join(appDir, 'test', 'fake-models.mjs') },
});

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (fn, ms = 8000) => { const end = Date.now() + ms; let v; while (Date.now() < end) { v = await fn(); if (v) return v; await wait(100); } return v; };
const results = [], explained = [];
let where = null; // 실패하면 누른 자리와 직전의 일을 찍는다(trail.mjs)
const check = (name, ok, detail) => { results.push({ name, ok: Boolean(ok), detail }); console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail === undefined ? '' : `  ${JSON.stringify(detail)}`}`); if (!ok) explained.push(explain(where, results.at(-1))); };
const errors = [];

async function attach() {
  const target = await until(async () => { try { return (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === 'page' && /tower\/index\.html/.test(t.url)); } catch { return null; } }, 30000);
  if (!target) throw new Error('관제탑 화면을 찾지 못함');
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = () => no(new Error('CDP 연결 실패')); });
  let seq = 0;
  const pending = new Map();
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    if (d.id) { const p = pending.get(d.id); pending.delete(d.id); if (p) p(d); return; }
    if (d.method === 'Runtime.exceptionThrown') errors.push(String(d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text).slice(0, 200));
    if (d.method === 'Log.entryAdded' && d.params.entry.level === 'error') errors.push(`${d.params.entry.text} ${d.params.entry.url ?? ''}`.slice(0, 200));
  };
  const send = (method, params = {}) => new Promise((ok, no) => {
    const id = ++seq;
    const timer = setTimeout(() => no(new Error(`${method} 답 없음`)), 15000);
    pending.set(id, (d) => { clearTimeout(timer); if (d.error) no(new Error(d.error.message)); else ok(d.result); });
    ws.send(JSON.stringify({ id, method, params }));
  });
  for (const m of ['Runtime.enable', 'Log.enable', 'Page.enable']) await send(m);
  const js = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  return { send, js };
}

async function main() {
  const { send, js } = await attach();
  where = await trail(send, js);
  const test = (channel, arg) => js(`window.__terrariumBridge.invoke(${JSON.stringify(`test:${channel}`)}, ${JSON.stringify(arg ?? null)})`);
  await until(() => js('Boolean(window.__terrariumDebug && window.__terrariumDebug().term === "running")'), 15000);
  await test('resize', [W, H]);
  await wait(400);
  const shot = async (name) => writeFileSync(join(out, `${W}-${name}.png`), Buffer.from((await send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  const state = () => js('window.TerrariumProjects.debug()');
  const still = () => until(async () => !(await state()).moving);
  const mouse = (type, x, y, down) => (type === 'mousePressed' && where.press(x, y), send('Input.dispatchMouseEvent', { type, x, y, button: type === 'mouseMoved' && !down ? 'none' : 'left', buttons: down ? 1 : 0, clickCount: type === 'mouseMoved' ? 0 : 1 }));
  /** 보이는 글로 단추를 찾아 진짜로 누른다. 다른 것에 가려져 있으면 실패다. */
  const at = (sel, text) => js(`(() => { const e = [...document.querySelectorAll(${JSON.stringify(sel)})].find((x) => x.textContent.includes(${JSON.stringify(text)}) && x.getBoundingClientRect().width); if (!e) return null; const r = e.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height / 2, h = document.elementFromPoint(x, y); return { x, y, hit: e.contains(h) }; })()`);
  const click = async (sel, text) => {
    const p = await until(() => at(sel, text), 3000);
    if (!p?.hit) { check(`누르기: ${text}`, false, p); return false; }
    await mouse('mouseMoved', p.x, p.y); await mouse('mousePressed', p.x, p.y, true); await mouse('mouseReleased', p.x, p.y);
    return true;
  };
  const key = async (k, code) => { await send('Input.dispatchKeyEvent', { type: 'keyDown', key: k, code: k, windowsVirtualKeyCode: code }); await send('Input.dispatchKeyEvent', { type: 'keyUp', key: k, code: k, windowsVirtualKeyCode: code }); };
  const drag = async (x, y, dx, dy, steps = 12) => { await mouse('mouseMoved', x, y); await mouse('mousePressed', x, y, true); for (let i = 1; i <= steps; i++) { await mouse('mouseMoved', x + dx * i / steps, y + dy * i / steps, true); await wait(12); } };
  const win = async (k) => (await state()).wins.find((w) => w.k === k);
  const text = () => js('document.querySelector("#projects").innerText');
  const lit = () => js(`(() => { const c = document.querySelector('#projects .fx'), d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 3; i < d.length; i += 4) if (d[i] > 12) n++; return n; })()`);

  const overlap = async () => {
    const ws = (await state()).wins;
    for (let i = 0; i < ws.length; i++) for (let j = i + 1; j < ws.length; j++) { const [a, b] = [ws[i], ws[j]]; if (a.x < b.x + b.w - 1 && b.x < a.x + a.w - 1 && a.y < b.y + b.h - 1 && b.y < a.y + a.h - 1) return [a.k, b.k]; }
    return null;
  };

  // ---- 열기 ----
  check('앱은 전처럼 코디네이터 화면으로 열린다', !(await state()).shown && await js('Boolean(document.querySelector("#term .xterm"))'));
  const box = (sel, label) => js(`(() => { const e = [...document.querySelectorAll(${JSON.stringify(sel)})].find((x) => x.textContent.includes(${JSON.stringify(label)})), r = e.getBoundingClientRect(), s = getComputedStyle(e); return [r.x, r.y, r.width, r.height, s.fontSize, s.fontWeight, s.borderRadius, s.borderColor].map((v) => (typeof v === 'number' ? Math.round(v) : v)).join(' '); })()`);
  const here = await box('nav button', '모든 프로젝트');
  await click('nav button', '모든 프로젝트');
  await until(async () => (await state()).list.length === 4);
  await still();
  let s = await state();
  check('[코디네이터 화면] 단추가 [모든 프로젝트] 단추와 크기와 자리가 같다', (await box('#projects .nav', '코디네이터 화면')) === here, { here, there: await box('#projects .nav', '코디네이터 화면') });
  check('실행 폴더마다 카드가 있고 볼 것이 앞에 온다', JSON.stringify(s.list.map((p) => [p.name, p.state])) === JSON.stringify([['lab-notes', 'ask'], ['stock-tool', 'stop'], ['booking-app', 'run'], ['company-site', 'wait']]), s.list.map((p) => [p.name, p.state]));
  let t = await text();
  check('가운데 창이 봐 줄 것을 먼저 보인다', t.includes('프로젝트 2개를 봐 주세요') && t.includes('이슈 #12에 답이 필요합니다') && t.includes('이슈 #7을 끝내지 못했습니다'));
  await shot('1-all');
  check('처음 열면 배율이 70%다', Math.abs(s.cam.z - 0.7) < 0.001 && (await text()).includes('70%'), s.cam.z);
  check('창이 서로 겹치지 않는다(모두 보기)', !(await overlap()), await overlap());
  const boxes = await js('[...document.querySelectorAll("#projects .win")].map((e) => { const r = e.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom]; })');
  check('모든 창이 화면 안에 들어온다', boxes.every(([l, a, r, b]) => l >= 0 && a >= 32 && r <= W + 1 && b <= H + 1), boxes.find(([l, a, r, b]) => l < 0 || a < 32 || r > W + 1 || b > H + 1));
  const order = await js('(() => { const w = document.querySelector("#projects .world"); return w.firstElementChild.classList.contains("wires"); })()');
  const path = await js(`(() => { const g = document.querySelectorAll('#projects .wires g'); return [...g].map((x) => x.firstChild.getAttribute('d')).map((d) => Number(d.match(/^M([-\\d.]+)/)[1])); })()`);
  check('선이 창 아래 층에 있고 가운데에서 한 다발로 나온다', order && path.length === 4 && Math.max(...path) - Math.min(...path) <= 10, path);

  // ---- 아래 터미널이 살아 있고 글쇠를 받지 않는다 ----
  const screen = () => js('(() => { const b = window.__terrariumTerm.buffer.active; let s = ""; for (let i = 0; i < b.length; i++) s += b.getLine(i).translateToString(true); return s; })()');
  const had = await screen();
  for (const ch of 'zq') await send('Input.dispatchKeyEvent', { type: 'char', text: ch });
  await wait(300);
  check('떠 있는 동안 친 글자가 코디네이터로 가지 않는다', (await screen()) === had);

  // ---- 마우스 효과 ----
  for (let i = 0; i < 24; i++) { await mouse('mouseMoved', W * 0.1 + i * 9, H * 0.3 + Math.sin(i / 3) * 24); await wait(9); }
  const wake = await lit();
  check('마우스를 움직이면 물결이 그려진다', wake > 40, wake);
  await wait(1700);
  check('물결은 사라진다', (await lit()) === 0);

  // ---- 고르기: 코디네이터가 꺼지지 않는다 ----
  await click('#projects button.shell', 'booking-app');
  await until(async () => (await state()).pick);
  await still();
  t = await text();
  check('골라서 펼친 화면도 70%를 넘지 않는다', (await state()).cam.z <= 0.701, (await state()).cam.z);
  check('고르면 하달과 워커가 펼쳐진다', ['디자인 오퍼레이터', '개발 오퍼레이터', '워커 #21', '워커 #22', '워커 #23', 'Antigravity', 'Muse', '이슈 4개 중 1개 끝남'].every((x) => t.includes(x)));
  await shot('2-run');
  check('창이 서로 겹치지 않는다(상세)', !(await overlap()), await overlap());
  await click('#projects button.shell', 'stock-tool');
  await until(async () => (await state()).pick === stock);
  await still();
  check('다른 프로젝트를 보기만 하면 실행 폴더와 코디네이터가 그대로다', currentRun() === booking && (await test('state')).term === true && (await js('window.__terrariumDebug().term')) === 'running');
  t = await text();
  check('멈춘 까닭과 열면 닫히는 것을 알려 준다', t.includes('워커가 끝내지 못한 이슈가 있습니다') && t.includes('booking-app의 코디네이터는 닫힙니다'));
  await until(async () => (await text()).includes('이슈 제목을 GitHub에서 읽지 못했습니다'), 15000);
  check('제목을 못 읽으면 그렇다고 보이고 번호는 남는다', (await text()).includes('이슈 제목을 GitHub에서 읽지 못했습니다') && (await text()).includes('#7'));
  await shot('3-stop');
  await key('Escape', 27);
  await until(async () => !(await state()).pick);
  await still();

  // ---- 끌기, 크기, 배경, 확대, 정렬 ----
  const k = `p:${booking}`;
  const middle = `p:${stock}`; // 오른쪽에 옆 카드가 있다: 키우면 모서리가 그 카드와 겹친다
  const spot = (key = k) => js(`(() => { const e = [...document.querySelectorAll('#projects .win')].find((x) => x.dataset.k === ${JSON.stringify(key)}).getBoundingClientRect(); return { x: e.x, y: e.y, w: e.width, h: e.height }; })()`);
  const a = await win(k);
  let p = await spot();
  await drag(p.x + 60, p.y + 60, 40, -26); await wait(150); await mouse('mouseReleased', p.x + 100, p.y + 34);
  await still();
  const b = await win(k);
  const z = (await state()).cam.z;
  check('카드를 끌면 마우스만큼 옮겨지고 고르기로 세지 않는다', Math.abs(b.x - a.x - 40 / z) < 6 && Math.abs(b.y - a.y + 26 / z) < 6 && !(await state()).pick, { dx: b.x - a.x, dy: b.y - a.y, z });
  await click('#projects .pill', '창 정렬');
  await wait(100); await still();
  for (const round of [1, 2]) {
    const before = await win(middle);
    p = await spot(middle);
    await drag(p.x + p.w - 1, p.y + p.h - 1, 50, -10); await mouse('mouseReleased', p.x + p.w + 49, p.y + p.h - 11);
    await still();
    const after = await win(middle);
    check(`가장자리를 끌면 크기가 바뀐다(${round}번째${round > 1 ? ', 옆 카드와 겹친 모서리' : ''})`, after.w - before.w > 35 && before.h - after.h > 6, { dw: after.w - before.w, dh: after.h - before.h });
  }
  await click('#projects .pill', '창 정렬');
  await wait(100); await still();
  const c = await win(k);
  check('창 정렬을 누르면 제자리로 간다', Math.abs(c.x - a.x) < 1 && Math.abs(c.y - a.y) < 1 && Math.abs(c.w - a.w) < 1, { x: c.x - a.x, y: c.y - a.y });
  const blank = await js(`(() => { for (let y = innerHeight - 8; y > 120; y -= 7) for (let x = 8; x < innerWidth; x += 9) if (document.elementFromPoint(x, y)?.classList.contains('fx')) return { x, y }; })()`);
  const cam0 = (await state()).cam;
  await drag(blank.x, blank.y, 70, -30); await mouse('mouseReleased', blank.x + 70, blank.y - 30);
  await still();
  const cam1 = (await state()).cam;
  check('배경을 끌면 화면이 움직인다', Math.abs(cam1.x - cam0.x - 70) < 2 && Math.abs(cam1.y - cam0.y + 30) < 2, cam1);
  await send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: blank.x, y: blank.y, deltaX: 0, deltaY: -240 });
  await wait(200);
  check('휠로 확대한다', (await state()).cam.z > cam1.z * 1.2);
  await wait(3300);
  check('옮겨 둔 화면은 다시 읽어도 그대로다', Math.abs((await state()).cam.x - cam1.x) > 0 && (await state()).cam.z > cam1.z * 1.2);
  await click('#projects .pill', '창 정렬');
  await wait(100); await still();
  check('확대한 뒤 창 정렬을 누르면 70%로 돌아온다', Math.abs((await state()).cam.z - 0.7) < 0.001, (await state()).cam.z);

  // ---- 기록이 바뀌면 따라온다 ----
  handoff(site, { n: 1, issues: [40], workers: [[40, 'opencode']], running: true });
  check('새 하달이 생기면 몇 초 안에 카드가 바뀐다', await until(async () => (await state()).list.find((x) => x.path === site).state === 'run', 6000));

  // ---- 목록에서 고르기, 새 프로젝트 창 ----
  await still();
  await click('#projects #pj-picker', '프로젝트 고르기');
  await wait(200);
  await click('#projects .menu button', 'lab-notes');
  await until(async () => (await state()).pick === notes);
  await still();
  check('목록에서 고른 프로젝트가 펼쳐지고 답할 곳을 알려 준다', (await text()).includes('코디네이터 화면에서 답해 주세요'));
  await shot('4-ask');
  await click('#projects .pill', '새 프로젝트');
  check('새 프로젝트 창이 위에 뜨고 글을 넣을 수 있다', await until(() => js('(() => { const d = document.querySelector("dialog.np"); if (!d || !d.open) return false; const i = d.querySelector("input"); i.focus(); return document.activeElement === i; })()'), 3000));
  await key('Escape', 27);
  await until(() => js('!document.querySelector("dialog.np")'), 3000);
  check('새 프로젝트 창만 닫히고 이 화면은 남는다', (await state()).shown && (await state()).pick === notes);
  await key('Escape', 27);
  check('창이 닫힌 뒤에도 Esc가 이 화면에 듣는다', await until(async () => !(await state()).pick, 1500));
  await still();
  await click('#projects button.shell', 'lab-notes');
  await until(async () => (await state()).pick === notes);
  await still();

  // ---- 코디네이터 화면 열기: 거절하면 그대로, 허락하면 바뀐다 ----
  await test('answers', [1]);
  await click('#projects .b', '코디네이터 화면 열기');
  await wait(700);
  check('바꾸기를 거절하면 이 화면과 실행 폴더가 그대로다', (await state()).shown && currentRun() === booking && (await test('state')).asked.length === 1, (await test('state')).asked.length);
  await test('answers', [0]);
  await click('#projects .b', '코디네이터 화면 열기');
  await until(async () => !(await state()).shown);
  check('허락하면 그 프로젝트의 코디네이터 화면으로 간다', !(await state()).shown && currentRun() === notes && await until(() => js('window.__terrariumDebug().folder === ' + JSON.stringify(notes) + ' && window.__terrariumDebug().term === "running"'), 10000));
  await until(() => js('document.activeElement?.classList.contains("xterm-helper-textarea")'), 3000);
  check('돌아오면 터미널이 글쇠를 받는다', await js('!document.getElementById("root").inert && document.activeElement?.classList.contains("xterm-helper-textarea")'));
  await click('nav button', '모든 프로젝트');
  await until(async () => (await state()).list.find((x) => x.path === notes)?.current);
  // ---- 프로젝트 13개, 하달 셋에 워커 다섯씩 ----
  const many = (name, handoffs = []) => { const from = project(name, handoffs); const to = join(userData, 'runs', name); mkdirSync(dirname(to), { recursive: true }); renameSync(from, to); return to.replace(/\\/g, '/'); };
  const big = many('big-one', [1, 2, 3].map((n) => ({ n, issues: [1, 2, 3, 4, 5].map((i) => n * 10 + i), workers: [1, 2, 3, 4, 5].map((i) => [n * 10 + i, 'claude', i === 1 ? '완료' : undefined]), running: true })));
  for (let i = 1; i <= 8; i++) many(`project-${i}`);
  await until(async () => (await state()).list.length === 13);
  await until(async () => (await state()).wins.length === 14);
  await still();
  const inside = async () => (await js('[...document.querySelectorAll("#projects .win.in")].map((e) => { const r = e.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom]; })')).every(([l, a, r, b]) => l >= 0 && a >= 32 && r <= W + 1 && b <= H + 1);
  check('프로젝트 13개도 겹치지 않고 화면 안에 들어온다', !(await overlap()) && await inside(), await overlap());
  await shot('5-many');
  await click('#projects button.shell', 'big-one');
  await until(async () => (await state()).pick?.toLowerCase() === big.toLowerCase());
  await until(async () => (await state()).wins.length === 1 + 13 + 3 + 15 + 1);
  await still();
  check('하달 셋에 워커 다섯씩도 겹치지 않고 화면 안에 들어온다', !(await overlap()) && await inside(), await overlap());
  await shot('6-big');
  await key('Escape', 27);
  await until(async () => !(await state()).pick);
  await key('Escape', 27);
  check('Esc로 닫는다', await until(async () => !(await state()).shown, 2000));
  check('콘솔 오류가 없다', errors.length === 0, errors.slice(0, 5));
}

try {
  await Promise.race([main(), wait(120000).then(() => { throw new Error('120초 안에 끝나지 않음'); })]);
} catch (e) {
  check('끝까지 돌았다', false, String(e?.stack ?? e).slice(0, 600));
}
await Promise.all(explained);
if (child.exitCode === null) spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
await wait(1200);
try { rmSync(tmp, { recursive: true, force: true, maxRetries: 5 }); } catch { /* 가짜 코디네이터가 아직 잡고 있음 */ }
const failed = results.filter((x) => !x.ok).length;
console.log(failed ? `실패 ${failed} / ${results.length}` : `모두 통과: ${results.length}개`);
process.exit(failed ? 1 : 0);
