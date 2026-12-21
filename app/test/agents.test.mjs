// 설정 화면의 에이전트 목록(lib/agents.mjs): 찾은 것만 감지됨으로 세고, 모델은 하네스 설정에 적힌 값만 보인다.
import assert from 'node:assert/strict';
import test from 'node:test';
import { agentList } from '../lib/agents.mjs';

const config = { runners: {
  claude: { cli: 'claude', modelId: 'claude-x' },
  gemini: { cli: 'pi', modelId: 'google/gemini-x' },
  muse: { cli: 'pi', modelId: 'meta/muse-x' },
} };

test('실행 파일을 찾은 에이전트만 감지됨이고 경로를 보인다', () => {
  const found = { claude: { bin: 'C:/node.exe', args: ['C:/npm/claude/cli.js'] }, pi: null, agy: { bin: 'C:/agy/agy.exe', args: [] } };
  const list = agentList({ launcher: (name) => found[name], config });
  assert.deepEqual(list.map((a) => [a.id, a.found, a.path]), [
    ['claude', true, 'C:/npm/claude/cli.js'],
    ['agy', true, 'C:/agy/agy.exe'],
    ['pi', false, null],
  ]);
});

test('모델은 그 CLI로 도는 하네스 러너의 값이다', () => {
  const list = agentList({ launcher: () => null, config });
  assert.deepEqual(Object.fromEntries(list.map((a) => [a.id, a.models])), {
    claude: ['claude-x'], agy: [], pi: ['google/gemini-x', 'meta/muse-x'],
  });
});

test('설정을 읽지 못해도 목록은 나오고 모델만 비어 있다', () => {
  const list = agentList({ launcher: () => null, config: null });
  assert.equal(list.length, 3);
  assert.ok(list.every((a) => a.models.length === 0));
});
