// 설정의 오퍼레이터 컴퓨터 목록(lib/computers.mjs): 저장 전에 검사한다. 주소는 나중에 명령줄에 들어갈 수 있어 좁게 받는다.
import assert from 'node:assert/strict';
import test from 'node:test';
import { checkComputers } from '../lib/computers.mjs';

const one = (over = {}) => ({ name: '작업실 PC', host: '192.168.0.10', user: '', port: '', ...over });

test('이름과 주소만 있으면 받고, 앞뒤 빈칸은 떼고, 포트는 숫자나 null이다', () => {
  assert.deepEqual(checkComputers([one({ name: '  작업실 PC ', host: ' build.local ', user: ' dev ', port: '2222' }), one({ name: 'b', host: 'fe80::1' })]), {
    ok: true,
    computers: [{ name: '작업실 PC', host: 'build.local', user: 'dev', port: 2222 }, { name: 'b', host: 'fe80::1', user: '', port: null }],
  });
  assert.deepEqual(checkComputers([]), { ok: true, computers: [] });
  assert.equal(checkComputers([one({ user: 'DOMAIN\\dev', port: 22 })]).computers[0].port, 22);
});

test('명령줄 옵션처럼 보이거나 빈칸·제어 문자가 든 주소와 사용자 이름은 받지 않는다', () => {
  for (const host of ['', '-oProxyCommand=x', 'a b', 'a;b', 'a\nb', 'host/path', 'user@host', '$(x)', 'x'.repeat(254)]) {
    assert.equal(checkComputers([one({ host })]).ok, false, JSON.stringify(host.slice(0, 40)));
  }
  for (const user of ['-l', 'a b', 'a;b', 'x'.repeat(65)]) assert.equal(checkComputers([one({ user })]).ok, false, user);
});

test('이름은 1~40자이고 겹치지 않으며, 포트는 1~65535, 목록은 32대까지다', () => {
  for (const name of ['', '   ', 'x'.repeat(41), 'a\tb']) assert.match(checkComputers([one({ name })]).error, /이름/);
  assert.match(checkComputers([one({ name: 'A' }), one({ name: 'a' })]).error, /같은 이름/);
  for (const port of [0, 65536, '1.5', 'abc', -1]) assert.match(checkComputers([one({ port })]).error, /포트/, String(port));
  assert.equal(checkComputers(Array.from({ length: 32 }, (_, i) => one({ name: `c${i}` }))).ok, true);
  assert.match(checkComputers(Array.from({ length: 33 }, (_, i) => one({ name: `c${i}` }))).error, /32대/);
  for (const bad of [null, 'x', {}, [null], [5]]) assert.equal(checkComputers(bad).ok, false, JSON.stringify(bad));
});
