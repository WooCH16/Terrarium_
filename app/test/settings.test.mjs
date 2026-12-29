// 설정 화면(app/renderer/app.js)의 JS를 보는 시험. 브라우저 없이 돈다: 화면 요소는 글과 값만 기억하는 대역이다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const source = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');

class El {
  constructor() { Object.assign(this, { value: '', className: '', disabled: false, hidden: false, children: [], own: '', dataset: {}, handlers: {}, classList: { toggle() {} } }); }
  get textContent() { return this.own + this.children.map((c) => c.textContent).join(' '); }
  set textContent(t) { this.own = String(t); this.children = []; }
  get firstChild() { return this.children[0]; }
  append(...c) { this.children.push(...c); }
  replaceChildren(...c) { this.own = ''; this.children = c; }
  addEventListener(type, f) { this.handlers[type] = f; }
  querySelector(s) { return (this.found ??= new Map()).get(s) ?? this.found.set(s, new El()).get(s); }
  closest() { return this; }
  setAttribute() {}
  focus() {}
}

async function settings(api) {
  const made = new Map();
  const $ = (id) => made.get(id) ?? made.set(id, new El()).get(id);
  const rows = new El();
  const document = { getElementById: $, createElement: () => new El(), querySelector: (s) => (s.startsWith('[data-account=') ? rows.querySelector(s) : Object.assign(new El(), { value: 'pi' })), querySelectorAll: () => [], addEventListener() {} };
  const terrarium = {
    onSettingsTab() {}, listRuns: async () => ({ runs: [], current: null }), keyStatus: async () => ({ names: [], has: {}, labels: {}, encryption: true }),
    getSettings: async () => ({}), computers: async () => ({ computers: [] }), remote: { get: async () => ({ supported: false, name: '' }) },
    models: { get: async () => ({ error: '시험에서는 읽지 않는다' }) }, gemini: async () => ({ error: '시험에서는 읽지 않는다' }), workerLimit: async () => ({ error: '시험에서는 읽지 않는다' }), accounts: async () => ({}), agents: async () => ({ agents: [], tools: [] }), ...api,
  };
  const app = new Function('window', 'document', 'location', 'setInterval', 'alert', `${source('../renderer/models.js')}\n${source('../renderer/app.js')}
return { refreshProgress, prefillInstall, openLogin, loadAccounts, choose: (run) => { currentRun = run; } };`)({ terrarium, addEventListener() {} }, document, { search: '' }, () => {}, () => {});
  await new Promise((done) => setTimeout(done, 5)); // 켤 때 읽는 것이 끝나기를 기다린다
  const row = (id) => rows.querySelector(`[data-account="${id}"]`);
  return { ...app, $, said: (id) => row(id).querySelector('.state').textContent, button: (id) => row(id).querySelector('button') };
}
const status = (title) => ({ ok: true, status: { issues: [{ number: 1, title, open: true, label: '대기', url: '' }], handoffs: [], advice: [], guard: { total: 0, denied: [] } } });

test('진행: 폴더를 바꾼 뒤 늦게 온 앞 폴더의 답은 버리고, (없음)을 고르면 앞 폴더의 내용을 지운다', async () => {
  const waiting = {};
  const s = await settings({ status: (run) => new Promise((ok) => { waiting[run] = ok; }) });
  s.choose('/a');
  const first = s.refreshProgress();
  s.choose('/b');
  const second = s.refreshProgress();
  waiting['/b'](status('B의 이슈'));
  await second;
  waiting['/a'](status('A의 이슈'));
  await first;
  assert.match(s.$('pg-issues').textContent, /B의 이슈/);
  s.choose('');
  await s.refreshProgress();
  assert.doesNotMatch(s.$('pg-issues').textContent, /이슈/);
});

test('동시 워커 수: 저장하지 못하면 까닭을 보이고, 저장돼 있는 값으로 되돌려 다시 고를 수 있다', async () => {
  const s = await settings({ workerLimit: async () => ({ setting: 'auto', text: '자동: 지금은 2개까지' }), setWorkerLimit: async () => ({ ok: false, error: '파일을 쓰지 못했습니다' }) });
  s.choose('/a');
  const select = s.$('wl-select');
  select.value = '3';
  await select.handlers.change({ target: select });
  assert.deepEqual([select.disabled, select.value, s.$('wl-state').textContent], [false, 'auto', '파일을 쓰지 못했습니다']);
});

test('사전 점검: 고른 폴더를 넘기고, 어느 저장소로 인식했는지와 경고를 실패와 나눠 보인다', async () => {
  const asked = [];
  let recognized = { from: 'run', name: 'shop-run', repo: 'me/issues-shop', target: 'me/shop', ignored: null };
  const s = await settings({
    pickProject: async () => 'C:/src/app', install: async () => ({ ok: true, run: 'C:/runs/app-run' }), selectRun: async () => ({ ok: true }),
    preflight: async (a) => { asked.push(a); return { ok: true, report: { ok: true, recognized, models: [], checks: [{ id: 'git', ok: true, required: true, label: 'git' }, { id: 'target-remote', ok: false, required: false, label: '대상 저장소', fix: '그대로 써도 됩니다' }] } }; },
  });
  const press = async () => { await s.$('pf-run').handlers.click(); return s.$('pf-result').textContent; };
  s.choose('C:/runs/shop-run');
  let shown = await press();
  assert.deepEqual(asked.pop(), { run: 'C:/runs/shop-run', project: undefined, repo: undefined }, '저장하기 전이라도 지금 고른 실행 폴더');
  assert.match(shown, /shop-run.*me\/issues-shop.*me\/shop/s);
  assert.match(shown, /사전 점검 통과/);
  assert.match(shown, /경고.*대상 저장소/s);
  assert.doesNotMatch(shown, /실패/, '없어도 되는 것은 실패라고 하지 않는다');

  recognized = { from: 'run', name: 'shop-run', repo: 'me/issues-shop', target: null, ignored: 'old/issues' };
  shown = await press();
  assert.match(shown, /GitHub에 연결 안 됨/);
  assert.match(shown, /old\/issues/, '입력란의 다른 이름은 쓰지 않았다고 알린다');

  // 설치하기 전에 고른 폴더도 본다. 설치하거나 실행 폴더를 다시 고르면 그쪽을 본다
  await s.$('in-pick').handlers.click();
  recognized = { from: 'project', name: 'C:/src/app', repo: null, target: 'me/app', ignored: null };
  shown = await press();
  assert.equal(asked.pop().project, 'C:/src/app');
  assert.match(shown, /C:\/src\/app.*설치할 때.*me\/app/s);
  await s.$('in-run').handlers.click();
  await press();
  assert.equal(asked.pop().project, undefined);
});

test('계정: 로그인 창이 닫히면 새로 고치지 않아도 바뀌고, 열려 있는 동안에는 두 번 열지 않는다', async () => {
  let signedIn = false, closed;
  const opened = [];
  const s = await settings({
    accounts: async (ids) => Object.fromEntries(ids.map((id) => [id, { installed: true, ok: signedIn, name: signedIn && id === 'claude' ? 'me@example.com' : null, why: null }])),
    openLogin: (id) => { opened.push(id); return new Promise((ok) => { closed = ok; }); },
  });
  assert.deepEqual([s.said('claude'), s.button('claude').textContent], ['로그인 안 됨', '로그인']);
  const waiting = s.openLogin('claude');
  s.openLogin('claude');
  assert.deepEqual([opened, s.said('claude')], [['claude'], '로그인 창이 열려 있습니다']);
  signedIn = true;
  closed({ ok: true });
  await waiting;
  assert.deepEqual([s.said('claude'), s.button('claude').textContent, s.said('gh')], ['연결됨 · me@example.com', '다시 로그인', '로그인 안 됨']);
});

test('계정: Pi가 없으면 그렇다고 알리고, 깔리면 설치 단추를 숨긴다. 읽지 못한 것을 로그인 안 됨으로 말하지 않는다', async () => {
  const gone = { installed: false, ok: false, name: null, why: null };
  let state = { claude: gone, gh: { installed: true, ok: false, name: null, why: '확인하지 못함' }, 'pi-meta': gone, pi: gone };
  const s = await settings({ accounts: async () => state });
  assert.deepEqual(['claude', 'gh', 'pi-meta', 'pi'].map(s.said), ['프로그램이 설치되지 않음', '확인하지 못함', '로그인 안 됨 · Pi부터 설치합니다', '설치 안 됨']);
  assert.equal(s.button('pi').hidden, false);
  state = { ...state, pi: { installed: true, ok: true, name: null, why: null } };
  await s.loadAccounts();
  assert.deepEqual([s.said('pi'), s.button('pi').hidden], ['설치됨', true]);
});

test('계정: 늦게 온 앞 답으로 새 답을 덮지 않는다', async () => {
  const answers = [];
  const s = await settings({ accounts: () => new Promise((ok) => answers.push(ok)) });
  const first = answers.length, a = s.loadAccounts(['gh']), b = s.loadAccounts(['gh']);
  answers[first + 1]({ gh: { installed: true, ok: true, name: 'new' } });
  await b;
  answers[first]({ gh: { installed: true, ok: false } });
  await a;
  assert.equal(s.said('gh'), '연결됨 · new');
});

test('설치: 두 번째로 고른 프로젝트의 이름으로 바꾸고, 직접 친 이름은 지킨다', async () => {
  const s = await settings({});
  s.prefillInstall('C:/src/alpha');
  assert.equal(s.$('in-name').value, 'alpha-run');
  s.prefillInstall('C:/src/beta');
  assert.equal(s.$('in-name').value, 'beta-run');
  s.$('in-name').value = 'mine';
  s.prefillInstall('C:/src/gamma');
  assert.equal(s.$('in-name').value, 'mine');
});
