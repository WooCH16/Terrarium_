// 관제탑 화면(app/tower)의 JS를 보는 시험. 브라우저 없이 돈다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const source = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');

// 관제탑 클래스를 화면 없이 만든다
function tower(backend) {
  class DCLogic {
    constructor(props) { this.props = props; }
    setState(s, done) { Object.assign(this.state, s); done?.(); }
  }
  const Component = new Function('DCLogic', 'DC', 'document', 'window', 'localStorage', `${source('../tower/app.js')}\nreturn Component;`)(
    DCLogic, { mount() {} }, { getElementById: () => null }, { terrarium: backend }, { getItem: () => null, setItem() {} });
  return new Component({});
}

test('탭 닫기: 지금 탭을 닫으려는데 바꾸기를 거절하면 탭이 남는다', async () => {
  for (const [ok, tabs] of [[false, ['a', 'b']], [true, ['b']]]) {
    const c = tower({ folders: { select: async () => ({ ok, cancelled: !ok }) } });
    c.state.ws = [{ id: 1, name: 'a', path: '/a' }, { id: 2, name: 'b', path: '/b' }];
    c.state.activeWs = 1;
    c.state.folder = '/a';
    c.closeWs(1);
    await new Promise((done) => setImmediate(done));
    assert.deepEqual(c.state.ws.map((w) => w.name), tabs);
    assert.equal(c.state.folder, ok ? '/b' : '/a');
    assert.equal(c.state.folderNote, '', '거절은 오류가 아니다');
  }
});

test('실행 폴더가 바뀌었다는 신호를 받으면 폴더 칸과 목록을 다시 읽는다(문제 기록 65)', async () => {
  let answer = { folders: [{ name: 'b', path: '/b' }], current: '/b' };
  const c = tower({ folders: { list: async () => answer } });
  c.refresh = () => {};
  Object.assign(c.state, { ws: [], activeWs: 0, folder: '', folderNote: '실행 폴더가 없습니다.' });
  await c.readFolders();
  assert.equal(c.state.folder, '/b');
  assert.equal(c.state.folderNote, '');
  assert.deepEqual(c.state.ws.map((w) => [w.name, w.id === c.state.activeWs]), [['b', true]]);
  assert.deepEqual(c.folderList.map((f) => f.path), ['/b']);
  // 화면이 스스로 바꾼 뒤에 온 같은 신호는 탭을 늘리지 않고, 열려 있던 탭도 그대로 둔다
  const tabs = c.state.ws;
  await c.readFolders();
  assert.equal(c.state.ws, tabs);
  answer = { folders: [{ name: 'b', path: '/b' }, { name: 'c', path: '/c' }], current: '/c' };
  await c.readFolders();
  assert.deepEqual(c.state.ws.map((w) => w.name), ['b', 'c']);
  assert.equal(c.state.folder, '/c');
  // 지금 실행 폴더를 못 읽으면 보이던 것을 지우지 않는다
  answer = { folders: [], current: null };
  await c.readFolders();
  assert.equal(c.state.folder, '/c');
});

test('터미널 시작이 던지면 오류를 보이고, Enter로 다시 시도할 수 있다', async () => {
  let starts = 0;
  let type;
  const written = [];
  const noop = () => {};
  const T = { base: '', start: async () => { starts += 1; throw new Error('키 파일 오류'); }, input: noop, resize: noop, onData: noop, onExit: noop, onRetry: noop };
  class Terminal {
    loadAddon() {} open() {} focus() {} attachCustomKeyEventHandler() {} onResize() {}
    write(s) { written.push(s); }
    onData(fn) { type = fn; }
  }
  const window = { terrarium: { terminal: T }, Terminal, FitAddon: { FitAddon: class { fit() {} } } };
  const document = { createElement: () => ({}), head: { appendChild: (el) => queueMicrotask(el.onload) } };
  new Function('window', 'document', 'ResizeObserver', source('../tower/terminal.js'))(window, document, class { observe() {} });
  await window.TerrariumTerminal.attach({}, {});
  await new Promise((done) => setImmediate(done));
  assert.match(written.join(''), /키 파일 오류/);
  type('\r');
  await new Promise((done) => setImmediate(done));
  assert.equal(starts, 2);
});

test('관제탑: [적용]이 성공하면 백업 위치를 알리고, 거절하면 알림이 남는다', async () => {
  for (const [result, state, note] of [[{ ok: true, backup: 'X/.harness-backup/1' }, 'current', /X\/\.harness-backup\/1/], [{ ok: false, cancelled: true }, 'outdated', /^$/], [{ ok: false, error: '실패 이유' }, 'outdated', /실패 이유/]]) {
    const c = tower({ rules: { status: async () => ({ state: 'outdated', run: 'r', files: ['CLAUDE.md'] }), apply: async () => result } });
    await c.checkRules();
    await c.rulesApply();
    assert.equal(c.state.rules.state, state);
    assert.match(c.state.rulesNote ?? '', note);
    assert.equal(c.state.rulesBusy, false);
  }
});

test('관제탑: 화면 미리보기 동안에만 설명 띠를 켠다', () => {
  const c = tower({});
  c.refresh = () => {};
  c.onEvent({ type: 'run.started', runId: 'testgo-1', text: '/tpreview' });
  assert.equal(c.preview, true);
  c.onEvent({ type: 'run.started', runId: 'blank-2', text: '' });
  assert.equal(c.preview, false);
});

// 관제탑 배치(app/tower/app.js의 layout): 화면 없이 클래스만 불러 좌표를 본다.
function towerLayout(defs, h = 460) {
  const src = readFileSync(new URL('../tower/app.js', import.meta.url), 'utf8');
  const Component = new Function('DCLogic', 'DC', 'document', `${src}\nreturn Component;`)(class {}, { mount() {} }, { getElementById: () => null });
  return Component.prototype.layout.call({ defs }, { dx: 0, dy: 0, w: 720, h });
}
const team = (op, n) => [{ id: op, role: 'op' }, ...Array.from({ length: n }, (_, i) => ({ id: `${op}-w${i + 1}`, role: 'wk', op }))];
const rect = (p) => ({ l: p.x - p.w / 2, r: p.x + p.w / 2, t: p.y - p.h / 2, b: p.y + p.h / 2 });
// 연결선(M, V, H, C)을 짧은 선분으로 나눠, 창 안쪽을 지나는 것이 있는지 본다
function crossed(path, boxes) {
  let x = 0, y = 0;
  const hit = new Set();
  const seg = (nx, ny) => {
    for (const [id, r] of boxes) {
      if (Math.max(x, nx) > r.l && Math.min(x, nx) < r.r && Math.max(y, ny) > r.t && Math.min(y, ny) < r.b) hit.add(id);
    }
    x = nx; y = ny;
  };
  for (const [, cmd, rest] of path.matchAll(/([MVHC])([^MVHC]*)/g)) {
    const n = rest.trim().split(/\s+/).map(Number);
    if (cmd === 'M') [x, y] = n;
    else if (cmd === 'V') seg(x, n[0]);
    else if (cmd === 'H') seg(n[0], y);
    else {
      const [x0, y0] = [x, y];
      for (let i = 1; i <= 100; i++) {
        const s = i / 100, u = 1 - s;
        const at = (p0, p1, p2, p3) => u * u * u * p0 + 3 * u * u * s * p1 + 3 * u * s * s * p2 + s * s * s * p3;
        seg(at(x0, n[0], n[2], n[4]), at(y0, n[1], n[3], n[5]));
      }
    }
  }
  return [...hit];
}
const noOverlap = (boxes) => {
  for (const [i, [id, r]] of boxes.entries()) for (const [other, q] of boxes.slice(i + 1)) {
    assert.ok(!(r.l < q.r && q.l < r.r && r.t < q.b && q.t < r.b), `${id}와 ${other}가 겹친다`);
  }
};
const boxesOf = (pos) => Object.entries(pos).map(([id, p]) => [id, rect(p)]);
const advisors = (n) => Array.from({ length: n }, (_, i) => ({ id: `adv${i + 1}`, role: 'adv' }));

test('배치: 워커는 한 줄에 셋, 넷째부터 아랫줄. 창끼리 겹치지 않고 연결선이 창을 지나지 않는다', () => {
  const { pos, pWork } = towerLayout([...team('a', 7), ...team('b', 5)]);
  const y = (id) => pos[id].y;
  assert.equal(y('a-w1'), y('a-w3'));
  assert.ok(y('a-w4') > y('a-w1'), '넷째 워커는 아랫줄');
  assert.equal(y('a-w4'), y('a-w6'));
  assert.ok(y('a-w7') > y('a-w4'));
  assert.equal(pos['a-w7'].x, pos.a.x, '남은 하나는 가운데');
  noOverlap(boxesOf(pos));
  assert.deepEqual(crossed(pWork, boxesOf(pos)), []);
});

test('배치: 워커 셋까지는 한 줄', () => {
  const { pos } = towerLayout(team('a', 3));
  assert.equal(pos['a-w1'].y, pos['a-w3'].y);
  assert.ok(pos['a-w1'].x < pos['a-w2'].x && pos['a-w2'].x < pos['a-w3'].x);
});

test('배치: 어드바이저는 세로 셋, 넷째부터 옆에 새 줄. 연결선이 창을 지나지 않는다', () => {
  assert.equal(new Set(Object.values(towerLayout(advisors(3)).pos).map((p) => p.x)).size, 1);
  for (const n of [4, 5, 6, 7]) {
    const { pos, pAdv } = towerLayout(advisors(n));
    assert.ok(pos.adv4.x > pos.adv1.x, '넷째는 옆 줄');
    if (n === 7) assert.ok(pos.adv7.x > pos.adv4.x);
    noOverlap(boxesOf(pos));
    assert.deepEqual(crossed(pAdv, boxesOf(pos)), [], `어드바이저 ${n}명`);
  }
});

test('배치: 오퍼레이터 줄과 그 연결선은 어드바이저 아래에 있다(코디네이터 창이 작아도)', () => {
  const defs = [...advisors(7), ...['a', 'b', 'c', 'd', 'e'].map((id) => ({ id, role: 'op' }))];
  for (const h of [300, 460, 700]) {
    const { pos, pOps } = towerLayout(defs, h);
    noOverlap(boxesOf(pos));
    assert.deepEqual(crossed(pOps, boxesOf(pos)), [], `창 높이 ${h}`);
  }
});

// ---- 새 프로젝트 창 ----
function newProject(over = {}) {
  const calls = [];
  const c = tower({
    getSettings: async () => ({ designatedRepo: 'me/issues' }),
    pickProject: async () => 'C:/work/내 앱 my_shop',
    models: { get: async () => ({ companies: [{ id: 'claude', models: [{ id: 'claude-sonnet-5-6', label: 'Sonnet 5.6' }] }] }), set: async (run, pick) => { calls.push(['models', run, pick]); return over.models ?? { ok: true }; } },
    install: async (input) => { calls.push(['install', input]); return over.install ?? { ok: true, run: 'C:/runs/my_shop' }; },
    folders: { list: async () => ({ folders: [{ name: 'my_shop', path: 'C:/runs/my_shop' }], current: 'C:/runs/old' }), select: async (path) => { calls.push(['select', path]); return { ok: true }; } },
  });
  c.refresh = () => {};
  Object.assign(c.state, { folder: 'C:/runs/old', ws: [{ id: 1, name: 'old', path: 'C:/runs/old' }], activeWs: 1 });
  return { c, calls };
}
const settle = () => new Promise((done) => setTimeout(done, 5));

test('새 프로젝트: 저장소는 비워 두고, 폴더를 고르면 이름을 채우며, 만든 뒤 고른 모델을 적고 그 폴더로 바꾼다', async () => {
  const { c, calls } = newProject();
  c.addWs();
  await settle();
  assert.equal(c.state.np.repo, '', '앞 프로젝트의 저장소를 채우지 않는다(기록이 섞인다)');
  assert.equal(c.npReady(), false, '이름이 비면 만들 수 없다');
  await c.npPick();
  assert.equal(c.state.np.name, 'my_shop');
  c.npModel('coordinator', 'claude-sonnet-5-6')();
  await c.create();
  await settle();
  assert.deepEqual(calls, [
    ['install', { repo: '', runName: 'my_shop', project: 'C:/work/내 앱 my_shop' }],
    ['models', 'C:/runs/my_shop', { coordinator: 'claude-sonnet-5-6', operator: null, workers: null }],
    ['select', 'C:/runs/my_shop'],
  ]);
  assert.equal(c.state.np, null);
  assert.equal(c.state.folder, 'C:/runs/my_shop');
  assert.deepEqual(c.state.ws.map((w) => w.name), ['old', 'my_shop']);
});

test('새 프로젝트: 폴더를 git 저장소로 만들었으면 만든 뒤에 알린다', async () => {
  const { c } = newProject({ install: { ok: true, run: 'C:/runs/my_shop', output: '', prepared: '프로젝트 폴더를 git 저장소로 만들었습니다.' } });
  c.addWs();
  await c.npPick();
  await c.create();
  await settle();
  assert.match(c.state.folderNote, /git 저장소로 만들었습니다/);
});

test('새 프로젝트: 저장소를 비우면 어느 저장소를 쓰는지 알리고, 적으면 그것을 쓴다', async () => {
  const output = '지정 저장소를 비공개로 만들었다: me/harness-issues-my_shop\n실행 폴더 준비 완료';
  for (const [typed, note] of [['', /me\/harness-issues-my_shop/], ['me/mine', /^$/]]) {
    const { c, calls } = newProject({ install: { ok: true, run: 'C:/runs/my_shop', output } });
    c.openNew();
    await settle();
    c.npName({ target: { value: 'shop' } });
    c.npRepo({ target: { value: typed } });
    await c.create();
    await settle();
    assert.equal(calls[0][1].repo, typed);
    assert.match(c.state.folderNote, note);
  }
});

test('새 프로젝트: 직접 친 이름은 폴더를 골라도 그대로이고, 모델을 고르지 않으면 적지 않는다', async () => {
  const { c, calls } = newProject();
  c.openNew();
  await settle();
  c.npName({ target: { value: 'shop' } });
  await c.npPick();
  assert.equal(c.state.np.name, 'shop');
  await c.create();
  await settle();
  assert.deepEqual(calls.map((x) => x[0]), ['install', 'select']);
});

test('새 프로젝트: 만들지 못하면 창과 입력이 남고 이유가 보인다. 만드는 동안에는 두 번 만들거나 닫지 못한다', async () => {
  const { c, calls } = newProject({ install: { ok: false, error: '지정 저장소가 비공개가 아닙니다.', output: 'x' } });
  c.openNew();
  await settle();
  c.npName({ target: { value: 'shop' } });
  const first = c.create();
  c.create();
  c.closeNew();
  assert.equal(c.state.np.busy, true);
  await first;
  assert.equal(calls.length, 1);
  assert.deepEqual([c.state.np.busy, c.state.np.name, c.state.np.error, c.state.np.output], [false, 'shop', '지정 저장소가 비공개가 아닙니다.', 'x']);
  c.closeNew();
  assert.equal(c.state.np, null);
});

test('새 프로젝트: 만들었지만 모델을 적지 못하면 폴더는 바꾸고 알린다', async () => {
  const { c } = newProject({ models: { ok: false, error: '이유' } });
  c.openNew();
  await settle();
  c.npName({ target: { value: 'shop' } });
  c.npModel('operator', 'claude-sonnet-5-6')();
  await c.create();
  await settle();
  assert.equal(c.state.folder, 'C:/runs/my_shop');
  assert.match(c.state.folderNote, /모델을 저장하지 못했습니다.*이유/);
});

test('워커 목록의 모델마다 아이콘이 있다', () => {
  const html = source('../tower/index.html');
  const c = tower({});
  for (const { k } of c.models) {
    const on = Object.entries(c.modelFlags(k)).filter(([, v]) => v === true).map(([name]) => name);
    assert.equal(on.length, 1, `${k}: ${on}`);
    assert.ok(html.includes(`{{w.${on[0]}}}`), `${k}의 아이콘이 index.html에 없다`);
  }
});
