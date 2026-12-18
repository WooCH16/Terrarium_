// 워커의 질문을 어드바이저에게 올리는 길(docs/plan-worker-escalation.md): ask-advisor.mjs, 훅 프로필, 오퍼레이터 스크립트 허용.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, existsSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { parseAdvisorReply, main } from '../../scripts/parity/oracle/operator/ask-advisor.mjs';
import { decide } from '../../scripts/parity/oracle/policy.mjs';
import { sessionSettings } from '../../scripts/parity/oracle/operator/launch.mjs';

const HARNESS = fileURLToPath(new URL('..', import.meta.url)).replace(/\\/g, '/').replace(/\/$/, '');

test('parseAdvisorReply: 답 / 답할 수 없음 / 모양이 틀리면 답할 수 없음', () => {
  assert.deepEqual(parseAdvisorReply('답: 빈 문자열은 거부한다 / 근거: 완료 기준 2'), { kind: '답', text: '빈 문자열은 거부한다 / 근거: 완료 기준 2' });
  assert.deepEqual(parseAdvisorReply('\n답: A 방식\n'), { kind: '답', text: 'A 방식' });
  assert.deepEqual(parseAdvisorReply('답할 수 없음: 이슈 범위 밖이다'), { kind: '답할 수 없음', text: '이슈 범위 밖이다' });
  for (const bad of ['', '   ', '그냥 A로 하세요', '답:', '답:   ', '답할 수 없음:']) {
    assert.equal(parseAdvisorReply(bad).kind, '답할 수 없음', JSON.stringify(bad));
  }
  // 앞에 군더더기가 있어도 첫 번째 `답:` 줄을 쓰지 않는다: 맨 앞 줄이 아니면 모양이 틀린 것이다.
  assert.equal(parseAdvisorReply('생각해 보니\n답: A').kind, '답할 수 없음');
  // 답과 답할 수 없음이 같이 있으면 믿지 않는다.
  assert.equal(parseAdvisorReply('답: A\n답할 수 없음: B').kind, '답할 수 없음');
});

function makeRun({ kind = '질문', question = 'A와 B 중 무엇인가' } = {}) {
  const run = mkdtempSync(`${tmpdir().replace(/\\/g, '/')}/ask-advisor-`);
  mkdirSync(`${run}/worktrees/h1/issue-7/.harness`, { recursive: true });
  mkdirSync(`${run}/handoffs/h1`, { recursive: true });
  writeFileSync(`${run}/harness.json`, JSON.stringify({ harnessDir: HARNESS, designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: `${run}/memo` }));
  writeFileSync(`${run}/worktrees/h1/issue-7/.harness/asking.md`,
    `## 질문 번호\n7-1\n\n## 종류\n${kind}\n\n## 이슈 번호\n7\n\n## 질문\n${question}\n`);
  return run;
}
const ARGS = ['--handoff', 'h1', '--issue', '7'];
function deps(reply, calls = []) {
  const lines = [];
  return {
    lines, calls,
    write: (l) => lines.push(l),
    issueText: async () => '## 목표\n메모 프로그램\n',
    advise: async (o) => { calls.push(o); return typeof reply === 'function' ? reply(o) : { code: 0, timedOut: false, stdout: reply }; },
  };
}

test('main: 답이 오면 한 줄로 돌려주고 종료 코드 0, 기록을 남긴다', async () => {
  const run = makeRun();
  try {
    const d = deps('답: A로 한다 / 근거: 완료 기준 1');
    const code = await main(ARGS, { HARNESS_RUN_DIR: run }, d);
    assert.equal(code, 0);
    assert.deepEqual(d.lines, ['어드바이저 답: A로 한다 / 근거: 완료 기준 1']);
    const rec = JSON.parse(readFileSync(`${run}/handoffs/h1/advisor-7-q7-1.json`, 'utf8'));
    assert.equal(rec.kind, '답');
    assert.match(rec.questionSha256, /^[0-9a-f]{64}$/);
    // 질문 본문은 프롬프트에 데이터로 들어가고, 어드바이저는 읽기 모드로 뜬다.
    assert.equal(d.calls.length, 1);
    assert.match(d.calls[0].prompt, /A와 B 중 무엇인가/);
    assert.match(d.calls[0].prompt, /메모 프로그램/);
    assert.equal(d.calls[0].mode, 'advise');
  } finally { rmSync(run, { recursive: true, force: true }); }
});

test('main: 답할 수 없음이면 이유를 돌려주고 종료 코드 1', async () => {
  const run = makeRun();
  try {
    const d = deps('답할 수 없음: 이슈 범위 밖이다');
    assert.equal(await main(ARGS, { HARNESS_RUN_DIR: run }, d), 1);
    assert.deepEqual(d.lines, ['어드바이저 답할 수 없음: 이슈 범위 밖이다']);
  } finally { rmSync(run, { recursive: true, force: true }); }
});

test('main: 세션 실패·시간 초과·이상한 출력은 답할 수 없음(실패를 답으로 보지 않는다)', async () => {
  for (const reply of [{ code: 1, timedOut: false, stdout: '답: A' }, { code: 0, timedOut: true, stdout: '답: A' },
    { code: -1, timedOut: false, spawnError: 'ENOENT', stdout: '' }, { code: 0, timedOut: false, stdout: '글쎄요' }]) {
    const run = makeRun();
    try {
      const d = deps(() => reply);
      assert.equal(await main(ARGS, { HARNESS_RUN_DIR: run }, d), 1, JSON.stringify(reply));
      assert.match(d.lines[0], /^어드바이저 답할 수 없음: /);
    } finally { rmSync(run, { recursive: true, force: true }); }
  }
});

test('main: 허용 여부 질문은 어드바이저를 부르지 않는다', async () => {
  const run = makeRun({ kind: '허용 여부' });
  try {
    const d = deps('답: 허용');
    assert.equal(await main(ARGS, { HARNESS_RUN_DIR: run }, d), 1);
    assert.equal(d.calls.length, 0);
    assert.match(d.lines[0], /^어드바이저 답할 수 없음: .*허용 여부/);
  } finally { rmSync(run, { recursive: true, force: true }); }
});

test('main: 같은 질문에 두 번째 호출은 어드바이저를 다시 부르지 않는다', async () => {
  const run = makeRun();
  try {
    const d = deps('답: A');
    assert.equal(await main(ARGS, { HARNESS_RUN_DIR: run }, d), 0);
    const d2 = deps('답: A');
    assert.equal(await main(ARGS, { HARNESS_RUN_DIR: run }, d2), 1);
    assert.equal(d2.calls.length, 0);
    assert.match(d2.lines[0], /이미 한 번 물었다/);
  } finally { rmSync(run, { recursive: true, force: true }); }
});

test('main: 질문 파일이 없거나 모양이 틀리면 부르지 않고 답할 수 없음', async () => {
  const run = makeRun();
  try {
    rmSync(`${run}/worktrees/h1/issue-7/.harness/asking.md`);
    const d = deps('답: A');
    assert.equal(await main(ARGS, { HARNESS_RUN_DIR: run }, d), 1);
    assert.equal(d.calls.length, 0);
    assert.match(d.lines[0], /^어드바이저 답할 수 없음: 질문 파일/);
  } finally { rmSync(run, { recursive: true, force: true }); }
});

test('main: 인자 오류는 종료 코드 2', async () => {
  const run = makeRun();
  try {
    for (const argv of [[], ['--handoff', 'h1'], ['--handoff', 'x', '--issue', '7'], ['--handoff', 'h1', '--issue', '0'],
      ['--handoff', 'h1', '--issue', '7', '--question', 'C:/x'], [...ARGS, '--issue', '8']]) {
      const d = deps('답: A');
      assert.equal(await main(argv, { HARNESS_RUN_DIR: run }, d), 2, JSON.stringify(argv));
      assert.equal(d.calls.length, 0);
    }
  } finally { rmSync(run, { recursive: true, force: true }); }
});

// ---- 훅 ----
const run = 'C:/run';
const cfg = { designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: `${run}/memo`, harnessDir: 'C:/src/Terrarium/harness', runDir: run, role: 'advisor-escalation', handoff: 'h1', issue: 7 };
const dep = { visibility: () => 'PRIVATE', readFile: () => '' };
const op = (tool_name, tool_input) => ({ tool_name, tool_input, cwd: run });

test('훅 advisor-escalation: 읽기 도구만, 비밀값 파일은 거부', () => {
  for (const [t, i] of [['Read', { file_path: `${run}/memo/a.mjs` }], ['Grep', { pattern: 'x', path: `${run}/memo` }], ['Glob', { pattern: '**/*.mjs', path: `${run}/memo` }]]) {
    assert.equal(decide(op(t, i), cfg, dep).allow, true, t);
  }
  assert.equal(decide(op('Read', { file_path: `${run}/memo/.env` }), cfg, dep).allow, false);
  assert.equal(decide(op('Grep', { pattern: 'x', glob: '.env' }), cfg, dep).allow, false);
});

test('훅 advisor-escalation: 쓰기·명령·하위 에이전트·웹은 모두 거부', () => {
  for (const [t, i] of [['Write', { file_path: `${run}/issues/.drafts/a.md`, content: 'x' }], ['Edit', { file_path: `${run}/memo/a.mjs`, old_string: 'a', new_string: 'b' }],
    ['Bash', { command: 'git -C C:/run/memo log' }], ['Bash', { command: 'gh issue view 7' }], ['Agent', { subagent_type: 'advisor', prompt: 'x' }],
    ['WebFetch', { url: 'https://example.com' }], ['NotebookEdit', { notebook_path: 'a.ipynb', new_source: 'x' }]]) {
    assert.equal(decide(op(t, i), cfg, dep).allow, false, t);
  }
});

test('훅 advisor-escalation: 이슈 번호·하달이 없으면 모든 도구 거부', () => {
  for (const c of [{ ...cfg, issue: undefined }, { ...cfg, handoff: undefined }]) {
    assert.equal(decide(op('Read', { file_path: `${run}/memo/a.mjs` }), c, dep).allow, false);
  }
});

test('훅 operator-work: ask-advisor.mjs는 자기 하달·이슈로만 부를 수 있다', () => {
  const wcfg = { ...cfg, role: 'operator-work', issue: undefined };
  const bash = (command) => decide({ tool_name: 'Bash', tool_input: { command }, cwd: run }, wcfg, dep);
  const s = 'C:/src/Terrarium/harness/operator/ask-advisor.mjs';
  assert.equal(bash(`node ${s} --handoff h1 --issue 7`).allow, true);
  assert.equal(bash(`node ${s} --issue 7 --handoff h1`).allow, true);
  for (const c of [`node ${s} --handoff h2 --issue 7`, `node ${s} --handoff h1`, `node ${s} --handoff h1 --issue x`, `node ${s} --handoff h1 --issue 7 --question C:/a`,
    `node ${s} --handoff h1 --issue 7 --handoff h1`, `node C:/other/ask-advisor.mjs --handoff h1 --issue 7`]) {
    assert.equal(bash(c).allow, false, c);
  }
});

test('코디네이터·조사·반영 역할은 ask-advisor.mjs를 못 부른다', () => {
  const s = 'node C:/src/Terrarium/harness/operator/ask-advisor.mjs --handoff h1 --issue 7';
  for (const role of [undefined, 'operator-research', 'operator-reflect']) {
    const c = { ...cfg, role, issue: role === 'operator-research' ? 7 : undefined };
    assert.equal(decide({ tool_name: 'Bash', tool_input: { command: s }, cwd: run }, c, dep).allow, false, String(role));
  }
});

test('sessionSettings: advise 모드는 advisor-escalation 역할 훅과 하달·이슈를 건다', () => {
  const s = sessionSettings({ mode: 'advise', handoff: 'h1', run: 'C:/run', harnessDir: 'C:/h', issue: 7 });
  assert.match(s.hooks.PreToolUse[0].hooks[0].command, /--role advisor-escalation --handoff h1 --issue 7/);
});
