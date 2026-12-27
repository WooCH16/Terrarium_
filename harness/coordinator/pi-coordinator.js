// 코디네이터를 Pi로 띄울 때의 연결(ADR 0024). Claude Code가 해 주던 것 가운데 Pi에 없는 것을 여기서 잇는다:
//  - 가드: 모든 도구 호출을 같은 판정(guard.mjs, 역할 없음 = 코디네이터)에 묻는다. operator/pi-guard.js와 같은 방법이다.
//  - advisor: 어드바이저를 따로 뜨는 Pi로 부른다. 가드에는 Claude Code의 하위 에이전트와 같은 모양으로 묻는다(관제탑이 그 기록을 읽는다).
//  - background: 오래 걸리는 하네스 명령을 뒤에서 돌리고, 끝나면 결과를 대화에 넣어 차례를 다시 시작한다(결정 8-80).
//  - 압축 뒤 보존 노트 알림, 관제탑 위쪽 칸의 모델과 컨텍스트.
// 하네스의 pi-coordinator 명령(rust/src/port/cmd/pi_coordinator.rs)이 띄운다. 가드가 없으면 모든 도구를 막는다.
import { spawn } from 'node:child_process';
import { readdirSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { check, createGuard, PI_TOOLS } from '../operator/pi-guard.js';

const LONG = /^node\s+"?[^"\s]+\/operator\/(run-operator|run-research|push-branch|run-train|wait-operator)\.mjs"?(\s|$)/;
const MAX_TEXT = 48 * 1024;
const ADVISOR_MS = 30 * 60 * 1000;
export const ADVISOR_NOTE = '지침의 도구 이름은 이렇게 읽는다: Bash → bash(timeout은 초), Read → read, Grep → grep, Glob → find·ls, Write → write. 읽는 도구에는 실행 폴더나 대상 프로젝트 안의 경로를 꼭 적는다. 스킬은 목록에 적힌 SKILL.md를 read로 읽는다. 마지막 답에는 지침이 돌려주라고 한 줄만 쓴다.';

const text = (t, details) => ({ content: [{ type: 'text', text: t }], details });
const tail = (t) => (t.length > MAX_TEXT ? `(앞을 줄임)\n${t.slice(-MAX_TEXT)}` : t);

/** 프로그램을 띄워 끝까지 기다린다: { code, out }. 셸은 쓰지 않는다. */
function runProgram(bin, args, { cwd, env = process.env, input = '', signal, timeoutMs = 0, onChild = () => {} }) {
  return new Promise((done) => {
    let out = '';
    let timer = null;
    let child;
    const end = (code) => { clearTimeout(timer); signal?.removeEventListener('abort', stop); done({ code, out: tail(out).trim() }); };
    const stop = () => child?.kill();
    try { child = spawn(bin, args, { cwd, env, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] }); } catch (e) { out = String(e.message); end(-1); return; }
    onChild(child);
    for (const s of [child.stdout, child.stderr]) s.setEncoding('utf8').on('data', (d) => { out += d; if (out.length > 4 * MAX_TEXT) out = out.slice(-2 * MAX_TEXT); });
    child.on('error', (e) => { out += e.message; end(-1); });
    child.on('close', (code) => end(code ?? -1));
    child.stdin.on('error', () => {});
    child.stdin.end(input);
    signal?.addEventListener('abort', stop);
    if (timeoutMs) timer = setTimeout(stop, timeoutMs);
  });
}
/** 실행 폴더에 깔린 스킬 가운데 이 역할의 것 */
export function skillArgs(run, role) {
  const dir = join(run, '.claude', 'skills');
  try { return readdirSync(dir).filter((n) => n.startsWith(`${role}-`)).sort().flatMap((n) => ['--skill', join(dir, n)]); } catch { return []; }
}

export default function piCoordinator(pi, env = process.env) {
  const judge = createGuard(env, { role: false });
  let session = null;
  try { session = JSON.parse(env.HARNESS_PI_SESSION); } catch { /* 가드는 그대로 돌고, 아래 도구만 안 된다 */ }
  const running = new Map();
  let count = 0;

  pi.on('tool_call', async (event, ctx) => {
    const ask = (tool_name, tool_input) => judge({ hook_event_name: 'PreToolUse', tool_name, tool_input, cwd: ctx.cwd });
    const input = event.input ?? {};
    let no;
    if (event.toolName === 'advisor') no = await ask('Agent', { subagent_type: 'advisor', description: input.description, prompt: input.prompt });
    else if (event.toolName === 'background') no = LONG.test(input.command ?? '') ? await ask('Bash', { command: input.command }) : 'background로는 node <하네스>/operator/의 run-operator, run-research, push-branch, run-train, wait-operator만 돌린다. 나머지는 bash로 한다.';
    else no = await check(event, ctx, judge);
    return no ? { block: true, reason: no } : undefined;
  });

  pi.registerTool({
    name: 'advisor',
    label: '어드바이저',
    description: '어드바이저(하위 에이전트 advisor)를 한 번 부르고 그 마지막 답을 돌려받는다. 지침의 "Agent 도구, subagent_type: advisor"가 이것이다. 한 응답에서 여러 번 부르면 나란히 돈다.',
    parameters: { type: 'object', properties: { description: { type: 'string', description: '무슨 일인지 한 줄' }, prompt: { type: 'string', description: '어드바이저에게 넘길 글 전부' } }, required: ['description', 'prompt'], additionalProperties: false },
    async execute(_id, params, signal, _update, ctx) {
      if (!session) throw new Error('세션 설정(HARNESS_PI_SESSION)이 없어 어드바이저를 부를 수 없다.');
      const [bin, ...pre] = session.pi;
      const args = [...pre, '-p', '--no-session', ...session.flags, '--model', session.model, '--tools', PI_TOOLS.join(','), '-e', `${session.harness}/operator/pi-guard.js`,
        '--append-system-prompt', join(session.run, '.claude', 'agents', 'advisor.md'), '--append-system-prompt', ADVISOR_NOTE, ...skillArgs(session.run, 'advisor')];
      const r = await runProgram(bin, args, { cwd: ctx.cwd, env: { ...env, HARNESS_PI_AGENT: 'advisor' }, input: params.prompt, signal, timeoutMs: ADVISOR_MS });
      if (r.code !== 0) throw new Error(`어드바이저가 끝까지 가지 못했다(종료 코드 ${r.code}). ${r.out.slice(-800)}`);
      return text(r.out || '(어드바이저가 아무것도 돌려주지 않았다)');
    },
  });

  pi.registerTool({
    name: 'background',
    label: '뒤에서 돌리기',
    description: '오래 걸리는 하네스 명령(run-operator, run-research, push-branch, run-train, wait-operator)을 뒤에서 돌린다. 지침의 "Bash 도구에 run_in_background: true"가 이것이다. 바로 돌아오고, 끝나면 출력과 종료 코드가 새 메시지로 온다. 부른 뒤에는 무엇을 시작했는지 한 줄로 말하고 차례를 끝낸다.',
    parameters: { type: 'object', properties: { command: { type: 'string', description: 'bash에 쓰는 것과 같은 명령 한 줄' } }, required: ['command'], additionalProperties: false },
    async execute(_id, params, _signal, _update, ctx) {
      const words = (params.command.match(/"[^"]*"|\S+/g) ?? []).slice(1).map((w) => w.replace(/^"(.*)"$/, '$1'));
      const n = ++count;
      runProgram(process.execPath, words, { cwd: ctx.cwd, env, onChild: (c) => running.set(n, c) }).then((r) => {
        if (!running.delete(n)) return; // 세션이 끝나며 멈췄다
        pi.sendMessage({ customType: 'terrarium-background', display: true, content: `[뒤에서 돌리던 명령 ${n}이 끝났다]\n${params.command}\n종료 코드: ${r.code}\n출력:\n${r.out || '(없음)'}`, details: { n, code: r.code } }, { triggerTurn: true, deliverAs: 'followUp' });
      });
      return text(`시작했다(${n}번). 끝나면 결과가 메시지로 온다. 끝났는지 되풀이해 살피지 말고 차례를 끝낸다.`, { n });
    },
  });

  // 하달은 분리 실행이라 기다리던 명령을 끝내도 계속 돈다
  pi.on('session_shutdown', () => { for (const c of running.values()) c.kill(); running.clear(); });
  pi.on('session_compact', async (event, ctx) => {
    if (!session) return;
    const r = await runProgram(process.execPath, [`${session.harness}/compact-notice.mjs`, '--config', `${session.run}/harness.json`], { cwd: ctx.cwd, env, timeoutMs: 30000 });
    if (r.out) pi.sendMessage({ customType: 'terrarium-compact', display: true, content: r.out, details: {} }, { triggerTurn: !event.willRetry, deliverAs: 'followUp' });
  });

  const status = (ctx) => {
    if (!session?.status) return;
    const used = ctx.getContextUsage?.();
    const size = used?.contextWindow ?? ctx.model?.contextWindow;
    const snap = { at: new Date().toISOString(), model: ctx.model?.name ?? session.model, version: null, fiveHour: null, sevenDay: null, context: used?.tokens != null && size ? Math.round((used.tokens / size) * 100) : null };
    try { writeFileSync(`${session.status}.tmp`, JSON.stringify(snap)); renameSync(`${session.status}.tmp`, session.status); } catch { /* 화면이 읽는 순간이면 다음에 쓴다 */ }
  };
  pi.on('turn_end', (_event, ctx) => status(ctx));
  pi.on('model_select', (_event, ctx) => status(ctx));
}
