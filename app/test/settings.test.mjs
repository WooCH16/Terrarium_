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
  querySelector() { return new El(); }
  closest() { return this; }
  setAttribute() {}
  focus() {}
}

async function settings(api) {
  const made = new Map();
  const $ = (id) => made.get(id) ?? made.set(id, new El()).get(id);
  const document = { getElementById: $, createElement: () => new El(), querySelector: () => Object.assign(new El(), { value: 'pi' }), querySelectorAll: () => [], addEventListener() {} };
  const terrarium = {
    onSettingsTab() {}, listRuns: async () => ({ runs: [], current: null }), keyStatus: async () => ({ names: [], has: {}, labels: {}, encryption: true }),
    getSettings: async () => ({}), computers: async () => ({ computers: [] }), remote: { get: async () => ({ supported: false, name: '' }) },
    models: { get: async () => ({ error: '시험에서는 읽지 않는다' }) }, gemini: async () => ({ error: '시험에서는 읽지 않는다' }), workerLimit: async () => ({ error: '시험에서는 읽지 않는다' }), ...api,
  };
  const app = new Function('window', 'document', 'location', 'setInterval', 'alert', `${source('../renderer/models.js')}\n${source('../renderer/app.js')}
return { refreshProgress, prefillInstall, choose: (run) => { currentRun = run; } };`)({ terrarium }, document, { search: '' }, () => {}, () => {});
  await new Promise((done) => setTimeout(done, 5)); // 켤 때 읽는 것이 끝나기를 기다린다
  return { ...app, $ };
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
