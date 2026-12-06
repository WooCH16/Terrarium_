import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildLimits } from '../lib/limits.mjs';

test('한도 창: 읽을 수 있는 한도는 막대로, 못 읽는 계정은 상태와 이유만', () => {
  const rows = buildLimits({
    status: { fiveHour: { pct: 8, resetsAt: 1795519200 }, sevenDay: { pct: 53, resetsAt: 1795651200 }, context: 8 },
    gh: { limit: 5000, remaining: 4871, reset: 1795504880 },
    pi: { anthropic: { status: 'ready', authType: 'oauth' }, meta: { status: 'not_ready' } },
    keys: { TYPESAFE_API_KEY: true, GEMINI_API_KEY: false },
  });
  const by = Object.fromEntries(rows.map((r) => [r.name, r]));
  assert.deepEqual(rows.map((r) => r.name), ['Claude', 'GitHub', 'Pi · Anthropic', 'Pi · Meta', 'Antigravity', 'Jev(TypeSafe)']);
  assert.deepEqual(by.Claude.meters.map((m) => [m.label, m.pct]), [['5시간 한도', 8], ['주간 한도', 53], ['코디네이터 컨텍스트', 8]]);
  assert.equal(by.GitHub.meters[0].label, 'API 4871/5000 남음');
  assert.equal(by.GitHub.meters[0].pct, 3);
  assert.equal(by['Pi · Anthropic'].state, '연결됨');
  assert.match(by['Pi · Anthropic'].note, /알려 주지 않습니다/);
  assert.equal(by['Pi · Meta'].state, '연결 안 됨');
  assert.equal(by.Antigravity.state, '키 없음');
  assert.equal(by['Jev(TypeSafe)'].state, '키 있음');
  for (const r of rows.slice(2)) assert.equal(r.meters.length, 0, `${r.name}은 지어낸 막대가 없다`);
});

test('한도 창: 아무것도 못 읽으면 모름과 할 일을 적는다', () => {
  const rows = buildLimits({});
  const by = Object.fromEntries(rows.map((r) => [r.name, r]));
  assert.equal(by.Claude.state, '모름');
  assert.match(by.Claude.note, /첫 답/);
  assert.equal(by.GitHub.state, '모름');
  assert.equal(by['Pi · Anthropic'].state, '모름');
  assert.match(by['Pi · Anthropic'].note, /확인하지 못했습니다/);
  // 구독이 아니면(컨텍스트만 옴) 한도 막대가 없는 이유를 적는다
  const api = Object.fromEntries(buildLimits({ status: { context: 11 } }).map((r) => [r.name, r]));
  assert.equal(api.Claude.meters.length, 1);
  assert.match(api.Claude.note, /구독/);
});

test('한도 창: 실행 폴더가 agy면 Antigravity 줄에 쓴 양 막대를 5시간, 주간 순으로 보인다', () => {
  const gemini = (agy) => buildLimits({ agy, keys: { GEMINI_API_KEY: true }, now: Date.parse('2026-12-05T00:00:00Z') }).find((r) => r.name === 'Antigravity');
  const row = gemini({ rows: [{ window: 'Weekly', remaining: 94, resetsAt: '2026-12-08T13:19:19Z' }, { window: 'Five Hour', remaining: 100, resetsAt: null }] });
  assert.equal(row.role, 'Gemini 모델 (agy)');
  assert.equal(row.state, '연결됨');
  assert.deepEqual(row.meters.map((m) => [m.label, m.pct]), [['5시간 한도', 0], ['주간 한도', 6]]);
  assert.match(row.meters[1].sub, /^resets \d+\/\d+ \d\d:\d\d$/);
  assert.equal(row.meters[0].sub, '');
  assert.equal(row.note, '');
  const unread = gemini({ rows: null });
  assert.equal(unread.state, '모름');
  assert.equal(unread.meters.length, 0);
  assert.match(unread.note, /로그인/);
  assert.equal(gemini(null).role, 'Gemini API 키 (Pi)');
  assert.equal(gemini(null).state, '키 있음');
});

// ---- 한 줄 요약(위쪽 단추, 간략 탭)용 값: 대표 %, 초기화까지 남은 시간, 요약에 넣을 계정 ----
const NOW = Date.parse('2026-12-06T00:00:00Z');
const inSec = (ms) => Math.round((NOW + ms) / 1000);
const D = 86400000, H = 3600000, M = 60000;

test('한도 요약: Claude의 대표 %는 컨텍스트를 뺀 창 중 가장 높은 값이고, 남은 시간은 그 창의 것이다', () => {
  const rows = buildLimits({ now: NOW, status: { fiveHour: { pct: 8, resetsAt: inSec(2 * H + 5 * M) }, sevenDay: { pct: 53, resetsAt: inSec(3 * D + 11 * H + 20 * M) }, context: 90 } });
  const c = rows.find((r) => r.name === 'Claude');
  assert.equal(c.icon, 'claude');
  assert.equal(c.chip, true);
  assert.equal(c.pct, 53, '컨텍스트 90은 구독 한도가 아니라서 대표 값이 아니다');
  assert.equal(c.remain, '3일 11시간');
  assert.equal(c.meters.find((m) => m.label === '코디네이터 컨텍스트').kind, 'context');
  assert.equal(c.meters[0].remain, '2시간 5분');
  assert.equal(c.brief, '');
});

test('한도 요약: 남은 시간 표기는 일+시간, 시간+분, 분이고, 지났거나 모르면 비운다', () => {
  const at = (ms) => buildLimits({ now: NOW, status: { sevenDay: { pct: 1, resetsAt: inSec(ms) } } })[0].meters[0].remain;
  assert.equal(at(25 * D + 11 * H), '25일 11시간');
  assert.equal(at(2 * D), '2일');
  assert.equal(at(5 * H + 9 * M), '5시간 9분');
  assert.equal(at(7 * M), '7분');
  assert.equal(at(-5 * M), '');
  assert.equal(buildLimits({ now: NOW, status: { sevenDay: { pct: 1 } } })[0].meters[0].remain, '');
});

test('한도 요약: 못 읽은 계정은 대표 %가 없고, 오른쪽에 보일 짧은 이유가 있다', () => {
  const by = (o) => Object.fromEntries(buildLimits({ now: NOW, ...o }).map((r) => [r.name, r]));
  const none = by({});
  assert.equal(none.Claude.pct, null);
  assert.equal(none.Claude.brief, '첫 답 뒤 표시');
  assert.equal(by({ status: { context: 11 } }).Claude.brief, '구독 한도 없음');
  const ok = by({ pi: { anthropic: { status: 'ready' }, meta: { status: 'not_ready' } }, keys: { TYPESAFE_API_KEY: true } });
  assert.equal(ok['Pi · Anthropic'].brief, '한도를 알려 주지 않음');
  assert.equal(ok['Pi · Meta'].brief, '연결 안 됨');
  assert.equal(ok['Jev(TypeSafe)'].brief, '한도를 알려 주지 않음');
  assert.deepEqual([none.GitHub.icon, none['Pi · Meta'].icon, none['Jev(TypeSafe)'].icon, none.Antigravity.icon], ['github', 'pi', 'jev', 'gemini']);
});

test('한도 요약: 한 줄 요약에는 Claude와, agy를 켠 Antigravity만 넣는다', () => {
  const chips = (o) => buildLimits({ now: NOW, ...o }).filter((r) => r.chip).map((r) => r.name);
  assert.deepEqual(chips({}), ['Claude']);
  assert.deepEqual(chips({ keys: { GEMINI_API_KEY: true } }), ['Claude'], 'API 키 Gemini는 읽을 한도가 없다');
  const agy = { rows: [{ window: 'Weekly', remaining: 94, resetsAt: '2026-12-08T13:19:19Z' }, { window: 'Five Hour', remaining: 99, resetsAt: '2026-12-06T04:00:00Z' }] };
  assert.deepEqual(chips({ agy }), ['Claude', 'Antigravity']);
  const g = buildLimits({ now: NOW, agy }).find((r) => r.name === 'Antigravity');
  assert.equal(g.pct, 6, '쓴 양이 큰 주간 창이 대표');
  assert.equal(g.remain, '2일 13시간');
});

test('한도 창: 지난 초기화 시각(쓰지 않은 창의 1970년 값)은 적지 않는다', () => {
  const row = buildLimits({ agy: { rows: [{ window: 'Weekly', remaining: 100, resetsAt: '1970-01-01T00:00:00Z' }] } }).find((r) => r.name === 'Antigravity');
  assert.equal(row.meters[0].sub, '');
});
