// 앱 검토에서 찾은 문제(docs/checks/problem-log.md 18)의 시험.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { checkRules, applyRules } from '../lib/rules.mjs';
import { maySwitch } from '../lib/switch.mjs';
import { menuTemplate } from '../lib/menu.mjs';
import { STATE_LABELS } from '../lib/status.mjs';
import { STATES, DECISION_LABEL } from '../../scripts/parity/oracle/operator/protocol.mjs';
import { KeyStore } from '../lib/keys.mjs';
import { exec } from '../lib/exec.mjs';
import { readPrefs, writePrefs, preflightRecord, preflightState } from '../lib/prefs.mjs';
import { createRecheck } from '../lib/recheck.mjs';
import { skipNoNative } from '../../harness/test/helpers/native-exe.mjs';

const temp = () => mkdtempSync(join(tmpdir(), 'terrarium-robust-'));
const source = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');

test('실행 폴더 바꾸기: 도는 세션이 있으면 묻고, [돌아가기]면 바꾸지 않는다', async () => {
  const asked = [];
  const ask = (answer) => async (opts) => { asked.push(opts); return { response: answer }; };
  assert.equal(await maySwitch({ changed: true, busy: 2, ask: ask(1) }), false);
  assert.equal(await maySwitch({ changed: true, busy: 2, ask: ask(0) }), true);
  assert.equal(asked.length, 2);
  assert.deepEqual(asked[0].buttons, ['확인', '돌아가기']);
  assert.equal(await maySwitch({ changed: true, busy: 0, ask: ask(1) }), true);
  assert.equal(await maySwitch({ changed: false, busy: 2, ask: ask(1) }), true);
  assert.equal(asked.length, 2, '세션이 없거나 같은 폴더면 묻지 않는다');
});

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

test('메뉴: 다시 읽기는 터미널이 쓰는 Ctrl+R을 잡지 않는다', () => {
  const items = menuTemplate(() => {}).flatMap((m) => m.submenu);
  const reload = items.find((i) => i.role === 'reload');
  assert.equal(reload.accelerator, 'F5');
});

test('진행 기록: 하네스의 모든 상태와 결정 이슈 라벨을 안다', () => {
  const classes = source('../renderer/app.js').match(/const LABEL_CLASS = \{([^}]*)\}/)[1];
  for (const label of [...STATES, DECISION_LABEL]) {
    assert.ok(STATE_LABELS.includes(label), `${label}: status.mjs`);
    assert.ok(classes.includes(`${label}:`), `${label}: renderer 색`);
  }
});

test('키 파일이 깨져도 읽기는 던지지 않고, 새 값을 저장할 수 있다', () => {
  const file = join(temp(), 'keys.json');
  writeFileSync(file, '{"x":');
  const store = new KeyStore({ file, safe: { isEncryptionAvailable: () => true, encryptString: (v) => Buffer.from(v), decryptString: String } });
  assert.deepEqual(store.env(), {});
  store.set('GEMINI_API_KEY', 'fake-value');
  assert.deepEqual(store.env(), { GEMINI_API_KEY: 'fake-value' });
  assert.equal(readFileSync(`${file}.broken`, 'utf8'), '{"x":', '깨진 파일은 남겨 둔다');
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

test('바깥 명령이 시간 초과면 그렇다고 알린다', async () => {
  const r = await exec(process.execPath, ['-e', 'setTimeout(() => {}, 5000)'], { timeout: 200 });
  assert.equal(r.status, null);
  assert.equal(r.timedOut, true);
  assert.match(r.error, /시간 초과/);
  const ok = await exec(process.execPath, ['-e', 'process.stdout.write("hi")'], {});
  assert.deepEqual([ok.status, ok.stdout, ok.timedOut], [0, 'hi', undefined]);
});

test('설정 저장: 합쳐 쓰고, 쓰다 실패해도 있던 설정은 남는다', () => {
  const file = join(temp(), 'sub', 'prefs.json');
  writePrefs(file, { a: 1 });
  writePrefs(file, { b: 2 });
  assert.deepEqual(readPrefs(file), { a: 1, b: 2 });
  assert.ok(!existsSync(`${file}.tmp`));
  mkdirSync(`${file}.tmp`); // 임시 파일을 못 쓰게 한다
  assert.throws(() => writePrefs(file, { a: 9 }));
  assert.deepEqual(readPrefs(file), { a: 1, b: 2 });
});

// ---- 실행 폴더의 규칙 갱신 알림 ----
const harness = fileURLToPath(new URL('../../harness', import.meta.url)).replace(/\\/g, '/');
function makeRun() {
  const run = join(temp(), 'run').replace(/\\/g, '/');
  const r = spawnSync(process.execPath, [`${harness}/setup.mjs`, '--run', run, '--repo', 'owner/issues', '--no-clone'], { encoding: 'utf8' });
  assert.equal(r.status, 0, r.stderr);
  return run;
}
const nodeExec = (bin, args, opts) => exec(bin === 'node' ? process.execPath : bin, args, opts);

test('규칙 확인과 적용: 옛 규칙이면 알리고, 적용하면 백업을 남기고 같아진다', { skip: skipNoNative }, async () => {
  const run = makeRun();
  const args = { run, harnessDir: harness, exec: nodeExec };
  assert.equal((await checkRules(args)).state, 'current');
  writeFileSync(`${run}/CLAUDE.md`, '옛 규칙');
  assert.deepEqual(await checkRules(args), { state: 'outdated', run, files: ['CLAUDE.md'] });
  const r = await applyRules(args);
  assert.equal(r.ok, true, r.error);
  assert.deepEqual(r.files, ['CLAUDE.md']);
  assert.equal(readFileSync(`${r.backup}/CLAUDE.md`, 'utf8'), '옛 규칙');
  assert.equal((await checkRules(args)).state, 'current');
});

test('규칙 확인: 다른 하네스 폴더를 쓰는 실행 폴더는 건드리지 않는다', { skip: skipNoNative }, async () => {
  const run = makeRun();
  const config = JSON.parse(readFileSync(`${run}/harness.json`, 'utf8'));
  writeFileSync(`${run}/harness.json`, JSON.stringify({ ...config, harnessDir: 'C:/elsewhere/harness' }));
  writeFileSync(`${run}/CLAUDE.md`, '옛 규칙');
  const args = { run, harnessDir: harness, exec: nodeExec };
  assert.equal((await checkRules(args)).state, 'other');
  assert.equal((await applyRules(args)).ok, false);
  assert.equal(readFileSync(`${run}/CLAUDE.md`, 'utf8'), '옛 규칙');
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

test('사전 점검 통과는 통과한 앱 버전에서만 통한다: 업데이트하면 다시 해야 한다', () => {
  const file = join(temp(), 'prefs.json');
  assert.equal(preflightState(readPrefs(file), '0.3.15'), 'needed', '한 번도 안 함');
  writePrefs(file, preflightRecord(true, '0.3.14'));
  assert.equal(preflightState(readPrefs(file), '0.3.14'), 'passed');
  assert.equal(preflightState(readPrefs(file), '0.3.15'), 'stale');
  // 버전을 적지 않던 앱(0.3.14 이하)이 남긴 통과 기록
  assert.equal(preflightState({ preflightOk: true, preflightAt: '2026-11-01T00:00:00Z' }, '0.3.15'), 'stale');
  writePrefs(file, preflightRecord(false, '0.3.15'));
  assert.equal(preflightState(readPrefs(file), '0.3.15'), 'needed', '이번 버전에서 실패');
});

// 0.3.14 이하가 남긴 통과 기록(버전 없음)에서 시작하는 재검사. result: 사전 점검을 돌린 결과
function recheckOver(prefs, result) {
  const store = { ...prefs };
  const calls = { run: 0, notify: 0 };
  const recheck = createRecheck({
    version: '0.3.15',
    read: () => store,
    write: (patch) => Object.assign(store, patch),
    run: async () => { calls.run += 1; return result; },
    notify: () => { calls.notify += 1; },
  });
  return { recheck, store, calls };
}
const oldPass = { preflightOk: true };
const passReport = { ok: true, report: { ok: true, checks: [] } };

test('업데이트 뒤: 지난 통과 기록이면 사전 점검을 스스로 돌리고 통과를 새 버전으로 적는다', async () => {
  const { recheck, store, calls } = recheckOver(oldPass, passReport);
  assert.equal(await recheck(), null);
  assert.equal(preflightState(store, '0.3.15'), 'passed');
  assert.deepEqual(calls, { run: 1, notify: 1 });
});

test('업데이트 뒤: 이 버전에서 통과했거나 통과한 적이 없으면 돌리지 않는다', async () => {
  for (const prefs of [preflightRecord(true, '0.3.15'), preflightRecord(false, '0.3.14'), {}]) {
    const { recheck, calls } = recheckOver(prefs, passReport);
    assert.equal(await recheck(), null);
    assert.deepEqual(calls, { run: 0, notify: 0 });
  }
});

test('업데이트 뒤: 점검에 실패하면 필수 실패 항목을 알리고 실패로 적는다', async () => {
  const checks = [
    { label: 'gh 로그인', ok: false, required: true, fix: 'gh auth login 을 실행하세요' },
    { label: 'git', ok: true, required: true },
    { label: '대상 원격', ok: false, required: false },
  ];
  const { recheck, store } = recheckOver(oldPass, { ok: true, report: { ok: false, checks } });
  const error = await recheck();
  assert.match(error, /gh 로그인.*gh auth login 을 실행하세요/);
  assert.doesNotMatch(error, /대상 원격|git —/);
  assert.equal(preflightState(store, '0.3.15'), 'needed');
});

test('업데이트 뒤: 점검을 돌리지 못하면 적지 않아 다음 시작에 다시 한다', async () => {
  const { recheck, store, calls } = recheckOver(oldPass, { ok: false, error: 'node를 실행하지 못했습니다' });
  assert.match(await recheck(), /node를 실행하지 못했습니다/);
  assert.equal(preflightState(store, '0.3.15'), 'stale');
  await recheck();
  assert.equal(calls.run, 2);
});

test('업데이트 뒤: 점검 중에 또 불러도 점검은 한 번이고, 부른 쪽마다 안내를 받는다', async () => {
  const { recheck, calls } = recheckOver(oldPass, passReport);
  assert.deepEqual(await Promise.all([recheck(), recheck()]), [null, null]);
  assert.deepEqual(calls, { run: 1, notify: 2 });
});
