// 윗 역할(오퍼레이터와 어드바이저)을 Pi로 띄울 때의 가드(ADR 0023, 0024). Pi의 도구 호출을 Claude Code 훅과 같은 모양으로 바꿔 같은 판정(guard.mjs --role …)에 묻는다.
// 규칙은 여기에 없다: 명령·쓰기·읽기 범위는 모두 하네스 실행 파일이 정한다. 가드 명령이 없거나, 띄우지 못하거나, 판정하지 못하면 막는다.
// 이 파일이 예외를 던져도 Pi는 그 도구를 실행하지 않는다. 세션은 `pi --no-extensions --tools <PI_TOOLS> -e <이 파일>`로 뜬다(rust/src/port/launch.rs).
import { createJudge, safePath } from '../worker/pi-ask.js';

export const PI_TOOLS = ['read', 'bash', 'edit', 'write', 'grep', 'find', 'ls'];
const NO_GUARD = '하네스 가드 설정(HARNESS_PI_GUARD)이 없거나 올바르지 않아 모든 도구를 막는다.';
// Pi의 grep은 숨은 파일까지 본다. 무엇을 찾을지 적지 않으면 비밀값 파일을 빼고 찾게 한다
const NO_SECRETS = '!{.env*,*.pem,*.key,id_*,.netrc,.npmrc,credentials*,secrets.*}';
const NAMES_A_FILE = /\.[A-Za-z0-9]{1,8}$|^[^*?[\]{}]+$/;

/**
 * 가드에 묻는 함수: 훅 입력 → 막을 이유, 허용이면 null. 설정이 없거나 모양이 틀리면 모두 막는다.
 * role이 true면 --role이 있어야 한다(코디네이터로 열리지 않게). 코디네이터가 부른 어드바이저는 HARNESS_PI_AGENT로 가린다.
 */
export function createGuard(env, { role }) {
  const agent = env.HARNESS_PI_AGENT;
  let cmd = null;
  try { cmd = JSON.parse(env.HARNESS_PI_GUARD); } catch { /* 아래에서 막는다 */ }
  const right = Array.isArray(cmd) && cmd.length > 1 && cmd.every((a) => typeof a === 'string' && a !== '') && cmd.includes('--confined') && cmd.includes('--role') === role && (!agent || agent === 'advisor');
  if (!right) return async () => NO_GUARD;
  const judge = createJudge(cmd, { requireRole: role });
  let model;
  try { model = JSON.parse(env.HARNESS_PI_SESSION).model; } catch { /* 관제탑의 이름표에만 쓴다 */ }
  return (input) => judge({ ...input, ...(agent ? { agent_type: agent } : {}), ...(model ? { terrarium_model: model } : {}) });
}

/** 도구 호출 하나를 묻는다. 막을 이유, 허용이면 null. 경로는 판정한 절대 경로를 input에 적어 Pi가 그대로 열게 한다. */
export async function check(event, ctx, judge) {
  const tool = event?.toolName;
  const input = event?.input ?? {};
  const cwd = ctx?.cwd;
  if (!PI_TOOLS.includes(tool)) return `이 세션이 쓸 수 없는 도구다(${tool ?? '이름 없음'}). ${PI_TOOLS.join(', ')}만 쓴다.`;
  if (typeof cwd !== 'string' || cwd === '') return '작업 폴더를 알 수 없다.';
  const ask = (tool_name, tool_input) => judge({ hook_event_name: 'PreToolUse', tool_name, tool_input, cwd });
  if (tool === 'bash') return typeof input.command === 'string' ? ask('Bash', { command: input.command }) : '명령이 없다.';
  const p = safePath(input.path, cwd);
  if (p.no) return p.no;
  input.path = p.path;
  if (tool === 'read') return ask('Read', { file_path: p.path });
  if (tool === 'write') return ask('Write', { file_path: p.path, content: input.content });
  if (tool === 'edit') {
    const edits = Array.isArray(input.edits) ? input.edits : [input];
    const all = (k) => edits.map((e) => e?.[k] ?? '').join('\n');
    return ask('Edit', { file_path: p.path, old_string: all('oldText'), new_string: all('newText') });
  }
  if (tool === 'grep') {
    if (!input.glob) input.glob = NO_SECRETS;
    else if (!NAMES_A_FILE.test(input.glob)) return `glob은 파일 이름이나 확장자를 적는다(예: *.md): ${input.glob}`;
    return ask('Grep', { pattern: input.pattern ?? '', path: p.path, ...(input.glob === NO_SECRETS ? {} : { glob: input.glob }) });
  }
  return ask('Glob', { pattern: input.pattern ?? '*', path: p.path });
}

export default function piGuard(pi, env = process.env) {
  const judge = createGuard(env, { role: !env.HARNESS_PI_AGENT });
  pi.on('tool_call', async (event, ctx) => {
    const no = await check(event, ctx, judge);
    return no ? { block: true, reason: no } : undefined;
  });
}
