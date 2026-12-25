// window.terrarium 계약: rust/shell/src/preload.js(wry)가 bridge-contract.json에 적힌 이름의 함수를 갖고,
// 적힌 채널에 적힌 인자를 보내고, 적힌 채널의 알림을 받는지 본다. 앱을 띄우지 않는다.
// 계약은 Electron 판(app/preload.cjs)에서 뽑은 것이다. preload.cjs가 있는 동안에는 그것도 계약과 같은지 본다.
//   node --test rust/shell/test/bridge.test.mjs
//   node rust/shell/test/bridge.test.mjs --freeze   (preload.cjs에서 계약을 다시 뽑는다)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..', '..');
const read = (p) => readFileSync(join(root, p), 'utf8');
const contractFile = join(here, 'bridge-contract.json');
const BASE = 'app://base/@xterm';
const ELECTRON = 'app/preload.cjs';
const noElectron = existsSync(join(root, ELECTRON)) ? false : 'app/preload.cjs가 없다(Electron 판을 지움)';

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
  vm.runInNewContext(read(ELECTRON), { require: () => ({ contextBridge, ipcRenderer }) });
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
const plain = (v) => JSON.parse(JSON.stringify(v ?? null));
const LISTENS = /(^|\.)on[A-Z]/;
const argsFor = (name) => (name.endsWith('resize') ? [80, 24] : name.startsWith('set') || name === 'setGemini' ? ['C:/run', 'agy'] : [{ sample: name }, 'second']);
const ALERTS = { onSettingsTab: 'settings:tab', 'orchestrator.onEvent': 'orchestrator:event', 'rules.onChanged': 'rules:changed', 'server.onStatus': 'server:status', 'update.onStatus': 'update:status', 'terminal.onData': 'term:data', 'terminal.onExit': 'term:exit', 'terminal.onRetry': 'term:retry' };

// 다리 하나를 계약 모양으로: 이름과 종류, 값, 함수마다 보내는 것
function describe(side) {
  const names = [];
  const values = {};
  const sends = {};
  for (const { path, type } of walk(side.api)) {
    const name = path.join('.');
    names.push(`${name}:${type}`);
    if (type !== 'function') { values[name] = plain(at(side.api, path)); continue; }
    if (LISTENS.test(name)) continue;
    side.sent.length = 0;
    at(side.api, path)(...argsFor(name));
    sends[name] = plain(side.sent);
  }
  const sorted = (o) => Object.fromEntries(Object.entries(o).sort(([a], [b]) => a.localeCompare(b)));
  return { names: names.sort(), values: sorted(values), sends: sorted(sends) };
}

function listens(make, label) {
  const side = make();
  for (const [name, channel] of Object.entries(ALERTS)) {
    const got = [];
    const off = at(side.api, name.split('.'))((v) => got.push(v));
    side.emit(channel, { n: 1 });
    assert.deepEqual(plain(got), [{ n: 1 }], `${label} ${name}`);
    if (name === 'orchestrator.onEvent') {
      off();
      side.emit(channel, { n: 2 });
      assert.equal(got.length, 1, `${label} 해제`);
    }
  }
}

if (process.argv.includes('--freeze')) {
  writeFileSync(contractFile, `${JSON.stringify(describe(electron()), null, 2)}\n`);
  console.log(`계약을 다시 뽑았습니다: ${contractFile}`);
  process.exit(0);
}
const contract = JSON.parse(readFileSync(contractFile, 'utf8'));

test('이름과 종류, 값이 계약과 같다', () => {
  const got = describe(shell());
  assert.deepEqual(got.names, contract.names);
  assert.deepEqual(got.values, contract.values);
});

test('함수마다 계약의 채널에 계약의 인자를 보낸다', () => {
  assert.deepEqual(describe(shell()).sends, contract.sends);
});

test('계약의 채널로 온 알림을 받는다(관제탑 흐름은 해제도 된다)', () => {
  assert.deepEqual(contract.names.filter((n) => LISTENS.test(n.split(':')[0])).map((n) => n.split(':')[0]).sort(), Object.keys(ALERTS).sort(), '알림 목록이 계약과 같다');
  listens(shell, 'shell');
});

test('화면이 다리를 바꾸지 못한다', () => {
  const { api } = shell();
  assert.ok(Object.isFrozen(api) && Object.isFrozen(api.terminal) && Object.isFrozen(api.update));
});

test('보내는 채널마다 Rust에 처리기가 있다', () => {
  const handlers = read('rust/shell/src/handlers.rs');
  for (const { channel } of Object.values(contract.sends).flat()) assert.ok(new RegExp(`"${channel}"( \\| "[a-z:-]+")* =>|\\| "${channel}" =>`).test(handlers), channel);
});

test('Electron 판의 다리도 계약과 같다', { skip: noElectron }, () => {
  assert.deepEqual(describe(electron()), contract);
  listens(electron, 'electron');
});
