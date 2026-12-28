// 실행 폴더의 하달 한 건이 남긴 기록(읽기만 한다)에서 시간을 구간으로 나눈다.
// 쓰임: 하네스를 바꾸기 전후를 같은 방법으로 비교하는 기준선(docs/plans/plan-rust-harness.md 1단계).
//   node scripts/bench/run-timing.mjs <실행 폴더> <h번호> [--json]
// 읽는 파일(없으면 그 값만 null): handoffs/<h>/dispatch.json · session.json · workers.jsonl · ci.jsonl · train.json,
//   logs/<h>/guard.log. 아무것도 쓰거나 지우지 않는다.
import { readFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ms = (iso) => (iso ? Date.parse(iso) : NaN);
const diff = (a, b) => (Number.isFinite(a) && Number.isFinite(b) ? b - a : null);

function readJson(file) {
  if (!existsSync(file)) return null;
  try { return JSON.parse(readFileSync(file, 'utf8')); } catch { return null; }
}

function readJsonl(file) {
  if (!existsSync(file)) return [];
  const rows = [];
  for (const line of readFileSync(file, 'utf8').split('\n')) {
    if (!line.trim()) continue;
    try { rows.push(JSON.parse(line)); } catch { /* 깨진 줄은 건너뛴다 */ }
  }
  return rows;
}

export function analyzeHandoff(runDir, handoff) {
  const h = join(runDir, 'handoffs', handoff);
  const dispatch = readJson(join(h, 'dispatch.json'));
  const session = readJson(join(h, 'session.json'));
  const dStart = ms(dispatch?.startedAt);
  const dEnd = ms(dispatch?.endedAt);
  const sStart = ms(session?.startedAt);
  const sEnd = ms(session?.endedAt);

  // 워커: 이슈별로 start와 end를 짝지어 일한 시간을 낸다(재시도는 attempts에 이미 묶여 한 쌍으로 온다).
  const starts = new Map();
  const workers = [];
  const spans = [];
  for (const e of readJsonl(join(h, 'workers.jsonl'))) {
    if (e.event === 'start') starts.set(e.issue, e);
    else if (e.event === 'end') {
      const s = starts.get(e.issue);
      workers.push({
        issue: e.issue,
        model: e.model ?? null,
        actualModel: e.actualModel ?? null,
        attempts: e.attempts ?? null,
        status: e.status ?? null,
        ms: diff(ms(s?.time), ms(e.time)),
      });
      spans.push([ms(s?.time), ms(e.time)]);
    }
  }
  const workersBusyMs = workers.every((w) => w.ms !== null) && workers.length ? workers.reduce((a, w) => a + w.ms, 0) : null;
  // 워커가 하나라도 돌던 시간. 함께 돈 시간은 한 번만 센다
  let covered = 0;
  let until = -Infinity;
  for (const [from, to] of spans.sort((a, b) => a[0] - b[0])) { covered += Math.max(0, to - Math.max(from, until)); until = Math.max(until, to); }

  const ci = readJsonl(join(h, 'ci.jsonl')).map((r) => ms(r.at)).filter(Number.isFinite);
  const lastCi = ci.length ? Math.max(...ci) : NaN;
  const train = readJson(join(h, 'train.json'));

  const logRows = readJsonl(join(runDir, 'logs', handoff, 'guard.log'));
  const times = logRows.map((r) => ms(r.time)).filter(Number.isFinite);
  const byTool = {};
  for (const r of logRows) byTool[r.tool_name ?? '(없음)'] = (byTool[r.tool_name ?? '(없음)'] ?? 0) + 1;

  const sessionMs = diff(sStart, sEnd);
  return {
    handoff,
    dispatchMs: diff(dStart, dEnd),
    sessionStartGapMs: diff(dStart, sStart),
    sessionMs,
    // 세션이 끝난 뒤 하달 기록이 닫히기까지(결과 확인·정리). 위 세 구간을 하달마다 더하면 dispatchMs가 된다.
    afterSessionMs: diff(sEnd, dEnd),
    workers,
    workersBusyMs,
    // 오퍼레이터만의 시간 = 세션 시간에서 워커가 하나라도 돌던 시간을 뺀 것(모델 응답과 도구 호출이 섞여 있다)
    operatorOnlyMs: sessionMs !== null && workersBusyMs !== null ? sessionMs - covered : null,
    afterDispatchCiMs: diff(dEnd, lastCi),
    trainMs: diff(lastCi, ms(train?.at)),
    guard: {
      calls: logRows.length,
      denied: logRows.filter((r) => r.allow === false).length,
      byTool,
      spanMs: times.length ? Math.max(...times) - Math.min(...times) : null,
    },
  };
}

const fmt = (v) => {
  if (v === null || v === undefined) return '없음';
  const s = Math.round(v / 1000);
  return s >= 60 ? `${Math.floor(s / 60)}분 ${s % 60}초` : `${s}초`;
};

function main() {
  const [runDir, handoff, ...rest] = process.argv.slice(2);
  if (!runDir || !handoff || !/^h[1-9]\d*$/.test(handoff) || !existsSync(join(runDir, 'handoffs', handoff))) {
    process.stderr.write('쓰임: node scripts/bench/run-timing.mjs <실행 폴더> <h번호> [--json]\n하달 폴더가 없다.\n');
    process.exit(2);
  }
  const r = analyzeHandoff(runDir, handoff);
  if (rest.includes('--json')) { process.stdout.write(JSON.stringify(r, null, 2) + '\n'); return; }
  const lines = [
    `하달 ${r.handoff}`,
    `  전체(하달 시작~끝)      ${fmt(r.dispatchMs)}`,
    `  오퍼레이터 세션 시작 지연 ${fmt(r.sessionStartGapMs)}`,
    `  오퍼레이터 세션         ${fmt(r.sessionMs)}`,
    `  세션 끝~하달 끝(마무리) ${fmt(r.afterSessionMs)}`,
    ...r.workers.map((w) => `  워커 #${w.issue} (${w.actualModel ?? w.model}, ${w.attempts}회)  ${fmt(w.ms)}`),
    `  워커 합계               ${fmt(r.workersBusyMs)}`,
    `  오퍼레이터만            ${fmt(r.operatorOnlyMs)}`,
    `  하달 끝~마지막 CI       ${fmt(r.afterDispatchCiMs)}`,
    `  마지막 CI~트레인        ${fmt(r.trainMs)}`,
    `  안전장치 호출           ${r.guard.calls}회(막음 ${r.guard.denied}), 기간 ${fmt(r.guard.spanMs)}, ${JSON.stringify(r.guard.byTool)}`,
  ];
  process.stdout.write(lines.join('\n') + '\n');
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
