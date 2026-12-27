// 코디네이터 설정(coordinator.config.json)의 값과 모양. 결정 8-78: 제품 어디에서도 읽지 않던 Node 로더(config.mjs)와 그 검증 시험 넷을 지우고, 데이터 파일을 직접 본다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
const ADVICE_LIMIT = 2; // rust/src/port/cmd/run_reviewer.rs의 같은 이름 상수(결정 8-79: Node 기준 구현을 지움)

const harnessDir = join(dirname(fileURLToPath(import.meta.url)), '..');
const readJson = (p) => JSON.parse(readFileSync(join(harnessDir, p), 'utf8'));
const config = () => readJson('coordinator.config.json');

// docs/design/01-overview.md 8절의 시작값(측정하지 않은 값). 코디네이터가 쓰는 것만 이 파일에 있다.
test('8절 수치(코디네이터가 쓰는 값)가 설정 파일 한 곳에 있다', () => {
  const c = config();
  assert.equal(c.reworkLimitPerIssue, 5); // 결정 8-44
  assert.equal(c.blockedIssuesReportThreshold, 3);
  assert.equal(c.cancelledIssuesCleanupThreshold, 8);
  assert.equal(c.preferenceProposalAtRepeat, 3);
  assert.equal(c.advisorRevisionAfterReject, 1); // 소유자 결정 8-2: 판정은 첫 제출 + 수정 1회
  assert.deepEqual(c.lightCheck, { maxFiles: 3, maxReads: 3 });
  assert.equal(c.researchRetry, 1);
  assert.deepEqual(c.researchResult, { maxLines: 50, maxTokens: 2000 });
  assert.deepEqual(c.bigToolOutput, { lines: 50, tokens: 2000 });
  assert.equal(c.recentContextPercent, 10);
  assert.equal(c.preserveListPercent, 5);
  assert.equal(c.noResponseMinutes, 30); // 소유자 결정 3-3(이슈 #2)
});

test('오퍼레이터 쪽 값(워커 재시도 2, 세션 재시작 1)과 재작업 한도가 어긋나지 않는다', () => {
  const op = readJson('operator/operator.config.json');
  assert.equal(op.workerRetries, 2);
  assert.equal(op.sessionRestarts, 1);
  assert.equal(op.rejectLimit, config().reworkLimitPerIssue);
});

test('워커 모델 허용 값은 claude, gemini, muse, opencode이고 codex가 없다(중복·빈 값도 없다)', () => {
  const { workerModels } = config();
  assert.deepEqual(workerModels, ['claude', 'gemini', 'muse', 'opencode']);
  assert.ok(!workerModels.includes('codex'));
  assert.equal(new Set(workerModels).size, workerModels.length);
  assert.ok(workerModels.every((m) => typeof m === 'string' && m.length > 0));
});

test('오퍼레이터 설정과 코디네이터 규칙의 모델 목록이 허용 값 안에 있고 codex가 없다', () => {
  const allowed = config().workerModels;
  const op = readJson('operator/operator.config.json');
  const used = [...op.allowedModels, ...Object.keys(op.runners), ...Object.keys(op.fallback), ...Object.values(op.fallback)];
  for (const m of used) assert.ok(allowed.includes(m), `operator.config.json의 ${m}`);
  const line = readFileSync(join(harnessDir, 'coordinator', 'AGENT.md'), 'utf8').split(/\r?\n/).find((l) => l.startsWith('- 워커 모델:'));
  assert.ok(line, 'coordinator.md의 워커 모델 줄');
  assert.ok(!/codex/.test(line), line);
  for (const m of allowed) assert.ok(line.includes(`\`${m}\``), `${m}가 coordinator.md 워커 모델 줄에 있어야 한다`);
});

// 지운 로더의 검증(필수 키 누락, 알 수 없는 키, 정수가 아닌 값, 0 이하)이 지키던 모양을 데이터 파일에서 직접 확인한다.
test('설정 파일의 모양: 알려진 키만 있고, 수치는 모두 1 이상의 정수다', () => {
  const c = config();
  assert.deepEqual(Object.keys(c).sort(), ["advisorRevisionAfterReject","bigToolOutput","blockedIssuesReportThreshold","cancelledIssuesCleanupThreshold","lightCheck","noResponseMinutes","preferenceProposalAtRepeat","preserveListPercent","recentContextPercent","researchResult","researchRetry","reworkLimitPerIssue","workerModels"]);
  const isCount = (v) => Number.isInteger(v) && v >= 1;
  const walk = (v, path) => {
    if (Array.isArray(v)) return; // workerModels
    if (v && typeof v === 'object') { for (const [k, x] of Object.entries(v)) walk(x, `${path}.${k}`); return; }
    assert.ok(isCount(v), `${path}는 1 이상의 정수여야 한다: ${JSON.stringify(v)}`);
  };
  for (const [k, v] of Object.entries(c)) if (k !== 'workerModels') walk(v, k);
});

test('조언 판정 한도: 규칙의 "거부 후 수정" 횟수 + 첫 제출 = run-reviewer의 판정 횟수(소유자 결정 8-2)', () => {
  assert.equal(config().advisorRevisionAfterReject + 1, ADVICE_LIMIT);
});
