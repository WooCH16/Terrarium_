// window.terrarium 계약: app/preload.cjs(Electron)와 rust/shell/src/preload.js(wry)가 같은 이름의 함수를 갖고,
// 같은 채널에 같은 인자를 보내고, 같은 채널의 알림을 받는지 본다. 앱을 띄우지 않는다.
//   node --test rust/shell/test/bridge.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const read = (p) => readFileSync(join(root, p), 'utf8');
const BASE = 'app://base/@xterm';

function electron() {
  const sent = [];
  const listeners = new Map();
  let api;
  const ipcRenderer = {
    invoke: (channel, arg) => { sent.push({ kind: 'invoke', channel, arg }); return Promise.resolve(); },
    send: (channel, arg) => sent.push({ kind: 'send', channel, arg }),
    sendSync: () => BASE,
    on: (channel, fn) => { if (!listeners.has(channel)) listeners.set(channel, new Set()); listeners.get(channel).add(fn); },
    removeListener: (channel, fn) => listeners.get(channel)?.delete(fn),
  };
  const contextBridge = { exposeInMainWorld: (_name, value) => { api = value; } };
  vm.runInNewContext(read('app/preload.cjs'), { require: () => ({ contextBridge, ipcRenderer }) });
  return { api, sent, emit: (channel, payload) => { for (const fn of listeners.get(channel) ?? []) fn({}, payload); } };
}

function shell() {
  const sent = [];
  const window = { ipc: { postMessage: (text) => { const m = JSON.parse(text); sent.push({ kind: m.id ? 'invoke' : 'send', channel: m.channel, arg: m.arg }); } } };
  window.top = window;
  vm.runInNewContext(read('rust/shell/src/preload.js').replace('__XTERM_BASE__', JSON.stringify(BASE)), { window, addEventListener: () => {} });
  return { api: window.terrarium, sent, emit: (channel, payload) => window.__terrariumBridge.emit(channel, payload), bridge: window.__terrariumBridge };
}

const walk = (o, path = []) => Object.entries(o).flatMap(([k, v]) => (v && typeof v === 'object' ? walk(v, [...path, k]) : [{ path: [...path, k], type: typeof v }]));
const at = (o, path) => path.reduce((x, k) => x[k], o);
const names = (api) => walk(api).map((e) => `${e.path.join('.')}:${e.type}`).sort();
const plain = (v) => JSON.parse(JSON.stringify(v ?? null));

test('이름과 종류가 같다', () => {
  assert.deepEqual(names(shell().api), names(electron().api));
});

test('함수마다 같은 채널에 같은 인자를 보낸다', () => {
  const a = electron();
  const b = shell();
  for (const { path, type } of walk(a.api)) {
    if (type !== 'function') { assert.equal(at(b.api, path), at(a.api, path), path.join('.')); continue; }
    const name = path.join('.');
    if (/(^|\.)on[A-Z]/.test(name)) continue;
    const args = name.endsWith('resize') ? [80, 24] : name.startsWith('set') || name === 'setGemini' ? ['C:/run', 'agy'] : [{ sample: name }, 'second'];
    a.sent.length = 0;
    b.sent.length = 0;
    at(a.api, path)(...args);
    at(b.api, path)(...args);
    assert.deepEqual(plain(b.sent), plain(a.sent), name);
  }
});

test('같은 채널의 알림을 받는다(관제탑 흐름은 해제도 된다)', () => {
  const channels = { onSettingsTab: 'settings:tab', 'orchestrator.onEvent': 'orchestrator:event', 'rules.onChanged': 'rules:changed', 'update.onStatus': 'update:status', 'terminal.onData': 'term:data', 'terminal.onExit': 'term:exit', 'terminal.onRetry': 'term:retry' };
  for (const make of [electron, shell]) {
    const side = make();
    for (const [name, channel] of Object.entries(channels)) {
      const got = [];
      const off = at(side.api, name.split('.'))((v) => got.push(v));
      side.emit(channel, { n: 1 });
      assert.deepEqual(plain(got), [{ n: 1 }], `${make.name} ${name}`);
      if (name === 'orchestrator.onEvent') {
        off();
        side.emit(channel, { n: 2 });
        assert.equal(got.length, 1, `${make.name} 해제`);
      }
    }
  }
});

test('화면이 다리를 바꾸지 못한다', () => {
  const { api } = shell();
  assert.ok(Object.isFrozen(api) && Object.isFrozen(api.terminal) && Object.isFrozen(api.update));
});

test('보내는 채널마다 Rust에 처리기가 있다', () => {
  const a = electron();
  for (const { path, type } of walk(a.api)) if (type === 'function' && !/(^|\.)on[A-Z]/.test(path.join('.'))) at(a.api, path)('x', 'y');
  const handlers = read('rust/shell/src/handlers.rs');
  for (const { channel } of a.sent) assert.ok(new RegExp(`"${channel}"( \\| "[a-z:-]+")* =>|\\| "${channel}" =>`).test(handlers), channel);
});
