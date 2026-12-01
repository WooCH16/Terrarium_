// /testgo 화면 시험(app/lib/testgo.mjs) 시험: 시간표 모양과 터미널 입력 가로채기.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { testgoTimeline, scanTestgo, typedLines } from '../lib/testgo.mjs';

const spawnedAt = (tl) => tl.filter((x) => x.ev.type === 'session.spawned').map((x) => ({ at: x.at, ...x.ev.session }));

test('/testgo: 어드바이저 3, 오퍼레이터 다섯 팀, 워커는 한 명씩 늘어 n번째 팀 아래 n명, 20초 안에 다 뜨고 1분 뒤 끝', () => {
  const tl = testgoTimeline();
  const s = spawnedAt(tl);
  assert.deepEqual(s.filter((x) => x.role === 'advisor').map((x) => x.label), ['Advisor 1', 'Advisor 2', 'Advisor 3']);
  assert.deepEqual(s.filter((x) => x.role === 'operator').map((x) => x.label), ['개발 Operator', '디자인 Operator', '테스터 Operator', '기획 Operator', '보안 Operator']);
  const wk = s.filter((x) => x.role === 'worker');
  assert.equal(wk.length, 15);
  assert.ok(wk.every((w, i) => i === 0 || w.at > wk[i - 1].at), '워커는 한 번에 한 명씩 뜬다');
  const per = ['dev', 'design', 'tester', 'plan', 'sec'].map((t) => wk.filter((w) => w.parentId === `op-${t}`).length);
  assert.deepEqual(per, [1, 2, 3, 4, 5]);
  assert.ok(wk.every((w) => /^Worker #\d+$/.test(w.label)), '워커 이름은 진짜 흐름과 같은 모양');
  assert.equal(tl.at(-1).ev.type, 'test.end');
  assert.equal(tl.at(-1).at, 60000);
  assert.ok(wk.at(-1).at <= 20000, `마지막 워커 ${wk.at(-1).at}ms: 화면을 빨리 보여 주는 것이 목적`);
  assert.ok(tl.every((x) => x.at <= 60000));
  assert.ok(tl.every((x, i) => i === 0 || x.at >= tl[i - 1].at), '시간 순');
});

test('/testgo: Jev는 일정 간격으로 어드바이저 쪽과 오퍼레이터 쪽이 번갈아 켜진다', () => {
  const jev = testgoTimeline().filter((x) => x.ev.type === 'jev.active');
  assert.ok(jev.length >= 8, String(jev.length));
  assert.deepEqual(jev.slice(0, 4).map((x) => x.ev.side), ['adv', 'ops', 'adv', 'ops']);
  const gaps = new Set(jev.slice(1).map((x, i) => x.at - jev[i].at));
  assert.deepEqual([...gaps], [6000]);
  assert.ok(jev.every((x) => x.ev.on === true && x.ev.ms === 3000));
});

test('/testgo 줄은 코디네이터에 보내지 않고(친 글자는 지움), 다른 줄은 그대로 보낸다', () => {
  let r = scanTestgo('', '/testgo');
  assert.equal(r.forward, '/testgo');
  r = scanTestgo(r.line, '\r');
  assert.equal(r.fire, true);
  assert.equal(r.forward, '\x7f'.repeat(7), 'Enter 대신 지우기');
  assert.equal(r.line, '');
  r = scanTestgo('', '/testgo\r');
  assert.equal(r.fire, true);
  assert.equal(r.forward, `/testgo${'\x7f'.repeat(7)}`);
  r = scanTestgo('', '정렬 기능 하달해줘\r');
  assert.equal(r.fire, false);
  assert.equal(r.forward, '정렬 기능 하달해줘\r');
  r = scanTestgo('/testgox', '\x7f\r');
  assert.equal(r.fire, true, '지우고 고친 줄도 된다');
  r = scanTestgo('/testgo', '\x1b[A');
  assert.deepEqual([r.fire, r.line, r.forward], [false, '', '\x1b[A'], '화살표는 그대로 보내고 줄을 잊는다');
});

// 화면 기록 줄에 "<35;74;15M<35;77;…"가 쌓이던 문제: Claude Code가 마우스 추적을 켜면 xterm이 마우스 위치를 SGR 순서로 보낸다.
const MOUSE = '\x1b[<35;74;15M\x1b[<35;77;16M\x1b[<0;10;5m';
test('마우스·포커스·붙여넣기 표시는 친 글자가 아니다: 화면 기록 줄에 들어가지 않는다', () => {
  let s = typedLines('', `정렬${MOUSE}\x1b[I 기능\x1b[O 하달해줘\r`);
  assert.deepEqual(s.lines, ['정렬 기능 하달해줘']);
  assert.equal(s.typed, '');
  s = typedLines('', `${MOUSE}${MOUSE}`);
  assert.deepEqual([s.lines, s.typed], [[], ''], '마우스만 움직이면 아무것도 남지 않는다');
  s = typedLines('', '\x1b[200~붙여 넣은 글\x1b[201~\r');
  assert.deepEqual(s.lines, ['붙여 넣은 글']);
  s = typedLines('', '\x1b[M #!'); // 옛 X10 마우스(ESC [ M + 3바이트)
  assert.equal(s.typed, '');
  s = typedLines('abc', '\x1b');
  assert.equal(s.typed, '', 'Esc 키 하나는 친 줄을 비운다');
  s = typedLines('ab', '\x7fc\r');
  assert.deepEqual(s.lines, ['ac']);
});

test('/testgo를 치는 사이에 마우스를 움직여도 /testgo로 알아본다(마우스는 그대로 보낸다)', () => {
  let r = scanTestgo('', '/test');
  r = scanTestgo(r.line, MOUSE);
  assert.deepEqual([r.line, r.forward], ['/test', MOUSE]);
  r = scanTestgo(r.line, 'go');
  r = scanTestgo(r.line, `${MOUSE}\r`);
  assert.equal(r.fire, true);
  assert.equal(r.forward, `${MOUSE}${'\x7f'.repeat(7)}`);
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

test('/tpreview가 사용자 명령이고 /testgo도 그대로 된다', () => {
  for (const command of ['/tpreview', '/testgo']) {
    const r = scanTestgo('', `${command}\r`);
    assert.equal(r.fire, true, command);
    assert.equal(r.forward, `${command}${'\x7f'.repeat(command.length)}`);
  }
  assert.equal(scanTestgo('', '/tpreviews\r').fire, false);
  const first = testgoTimeline().find((x) => x.ev.type === 'coordinator.log').ev.text;
  assert.match(first, /^❯ \/tpreview .*실제 작업이 아닙니다/);
});
