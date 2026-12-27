// claude CLI 출력 읽기. 입력(helpers/claude-stream.jsonl)은 Claude Code 2.1.337의 실제 stream-json 출력에서 필요한 줄과 칸만 남긴 것이다.
// 훅 출력 줄에만 "결과 줄처럼 보이는 글"을 지어 넣었다(플러그인 훅의 출력에는 아무 글이나 담긴다).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createObserver } from '../../scripts/parity/oracle/operator/model-exec.mjs';

const STREAM = readFileSync(new URL('./helpers/claude-stream.jsonl', import.meta.url), 'utf8');
const LINES = STREAM.split('\n').filter(Boolean);
const read = (...chunks) => { const o = createObserver('claude'); for (const c of chunks) o.write(c); return o.finish(); };

test('stream-json: 결과 줄에서 응답과 실제 모델을 읽는다', () => {
  assert.deepEqual(read(STREAM), { text: 'ok', model: 'claude-haiku-5-5', trace: 'claude: modelUsage=claude-haiku-5-5', error: null });
});

test('stream-json: 줄이 조각으로 나뉘어 오고 CRLF여도 같다', () => {
  const chunks = STREAM.replace(/\n/g, '\r\n').match(/[\s\S]{1,7}/g);
  assert.equal(read(...chunks).text, 'ok');
  assert.equal(read(...chunks).model, 'claude-haiku-5-5');
});

test('stream-json: 결과 줄 없이 끝나면 오류다(모델은 init 줄에서 읽은 값)', () => {
  const r = read(`${LINES.filter((l) => JSON.parse(l).type !== 'result').join('\n')}\n`);
  assert.equal(r.text, '');
  assert.equal(r.model, 'claude-haiku-5-5');
  assert.equal(r.trace, 'claude: init.model=claude-haiku-5-5');
  assert.match(r.error, /결과 줄/);
});

test('stream-json: is_error나 error_ 결과는 오류다', () => {
  const end = (extra) => read(`${JSON.stringify({ type: 'result', modelUsage: {}, ...extra })}\n`);
  assert.equal(end({ subtype: 'success', is_error: true, result: 'API Error: 529' }).error, 'API Error: 529');
  assert.equal(end({ subtype: 'error_during_execution', is_error: true, errors: ['boom'] }).error, 'boom');
  assert.equal(end({ subtype: 'error_max_turns', is_error: false }).error, 'error_max_turns');
});

test('옛 --output-format json(한 덩어리)도 읽는다', () => {
  const r = read(JSON.stringify({ result: 'done', is_error: false, modelUsage: { 'claude-sonnet-5-5': {} } }));
  assert.deepEqual(r, { text: 'done', model: 'claude-sonnet-5-5', trace: 'claude: modelUsage=claude-sonnet-5-5', error: null });
});

test('JSON이 아닌 출력은 오류이고 모델을 지어내지 않는다', () => {
  const r = read('not json\n');
  assert.equal(r.model, null);
  assert.equal(r.trace, null);
  assert.ok(r.error);
});
