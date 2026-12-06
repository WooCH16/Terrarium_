import { test } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { UpdateNotifier, UPDATE_EVERY_MS } from '../lib/updater.mjs';

const fake = () => {
  const u = new EventEmitter();
  u.checks = 0; u.downloads = 0; u.installed = null;
  u.checkForUpdates = async () => { u.checks += 1; };
  u.downloadUpdate = async () => { u.downloads += 1; };
  u.quitAndInstall = (silent, run) => { u.installed = { silent, run }; };
  return u;
};

test('업데이트 알림: 확인 주기는 1시간이다', () => {
  assert.equal(UPDATE_EVERY_MS, 60 * 60 * 1000);
});

test('업데이트 알림: 찾기만 하고 받지도 깔지도 않는다. [업데이트]를 눌러야 받고, 다 받으면 자동으로 깐다', async () => {
  const u = fake();
  const sent = [];
  let before = 0;
  const n = new UpdateNotifier(u, { send: (s) => sent.push(s), beforeInstall: () => { before += 1; } });
  assert.equal(u.autoDownload, false, '묻지 않고 받지 않는다');
  assert.equal(u.autoInstallOnAppQuit, false, '앱을 닫을 때 몰래 깔지 않는다');
  assert.equal(n.apply(), false, '찾기 전에는 받지 않는다');
  await n.check();
  assert.equal(u.checks, 1);
  u.emit('update-available', { version: '0.4.0' });
  assert.deepEqual(sent.map((s) => s.state), ['available']);
  assert.equal(u.downloads, 0, '찾기만 해서는 받지 않는다');
  assert.equal(u.installed, null);
  await n.check();
  assert.equal(u.checks, 2, '알려만 둔 동안에도 더 새 버전이 있는지 다시 확인한다');
  assert.equal(n.apply(), true);
  await Promise.resolve();
  assert.equal(u.downloads, 1);
  u.emit('download-progress', { percent: 41.7 });
  u.emit('download-progress', { percent: 41.9 }); // 같은 %면 다시 안 보냄
  assert.equal(u.installed, null, '다 받기 전에는 깔지 않는다');
  u.emit('update-downloaded', { version: '0.4.0' });
  assert.deepEqual(sent.map((s) => [s.state, s.percent ?? null]), [['available', null], ['downloading', 0], ['downloading', 41], ['ready', null]]);
  assert.deepEqual(u.installed, { silent: true, run: true }, '다 받으면 한 번에 조용히 깔고 다시 켠다');
  assert.equal(before, 1);
  await n.check();
  assert.equal(u.checks, 2, '받은 뒤에는 다시 확인하지 않는다');
});

test('업데이트 알림: 확인 실패는 조용히, 받는 중 실패만 알린다. 주기 확인을 건다', async () => {
  const u = fake();
  const sent = [];
  const logs = [];
  const n = new UpdateNotifier(u, { send: (s) => sent.push(s), log: (m) => logs.push(m) });
  u.checkForUpdates = async () => { throw new Error('오프라인'); };
  assert.equal(await n.check(), null);
  u.emit('error', new Error('오프라인'));
  assert.equal(sent.length, 0);
  assert.equal(logs.length, 2);
  u.emit('update-available', { version: '1.0.0' });
  n.apply();
  u.emit('error', new Error('끊김'));
  assert.equal(sent.at(-1).state, 'error');
  assert.equal(u.installed, null, '받기가 실패하면 깔지 않는다');
  u.emit('update-available', { version: '1.0.0' });
  assert.equal(sent.at(-1).state, 'available', '다음 확인에서 다시 찾으면 [업데이트]를 다시 누를 수 있다');
  const timers = [];
  n.start({ firstMs: 5, everyMs: 7, setTimer: (fn, ms) => timers.push(['once', ms]), setEvery: (fn, ms) => timers.push(['every', ms]) });
  assert.deepEqual(timers, [['once', 5], ['every', 7]]);
});