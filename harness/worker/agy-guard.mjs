// agy 워커의 PreToolUse 훅(docs/plan-agy-worker.md): node agy-guard.mjs <워크트리> [읽어도 되는 곳 …]. 표준 입력의 도구 호출을 읽고 auto_approve·deny 한 줄을 낸다.
// auto_approve는 "넘긴다"가 아니라 승인이다: 권한 규칙에 없는 것도 열린다(명령은 이 승인으로만 실행된다, T9).
// 그래서 judge가 null을 돌려주는 경우를 늘리면 그만큼 그대로 실행된다.
// Pi 확장(pi-ask.js)과 같은 판별·같은 묻기를 쓴다. 다른 점: agy는 도구가 많아 허용 목록 밖은 모두 막고,
// 작업 폴더 밖 쓰기를 여기서 거부한다(권한 규칙의 자동 거부는 agy 실행을 결과 없이 끝낸다, T8 3차).
import { readFileSync, realpathSync } from 'node:fs';
import { resolve, relative, dirname, basename, join, isAbsolute, sep } from 'node:path';
import { pathToFileURL } from 'node:url';
import { classifyCommand, addedDependencies, createAsker, allowed, permissionQuestion, refusal, commandFound, dependencyFound } from './pi-ask.js';
import { AGY_DIRS } from '../operator/agy-home.mjs';

// 편집 도구로 고치면 안 되는 폴더(.harness는 결과 파일을 쓰는 곳이라 둔다).
// 이 검사만으로는 보호가 아니다(셸은 여기를 거치지 않는다). 셸 쓰기는 agy-home.mjs가 AGY_DIRS를 미리 만들고 거부해 막는다(T8 4·5차).
const GUARDED = new Set(['.git', '.claude', ...AGY_DIRS]);

// 있는 가장 가까운 상위까지 링크를 풀어, 링크를 거친 바깥 쓰기를 잡는다.
function real(path) {
  const rest = [];
  let cur = resolve(path);
  for (;;) {
    try { return join(realpathSync.native(cur), ...rest); } catch { /* 아직 없는 경로 */ }
    if (dirname(cur) === cur) return resolve(path);
    rest.unshift(basename(cur));
    cur = dirname(cur);
  }
}
const inside = (root, path) => {
  const rel = relative(real(root), path);
  return rel !== '..' && !rel.startsWith(`..${sep}`) && !isAbsolute(rel);
};
function writeRefusal(path, worktree) {
  if (typeof path !== 'string' || path === '') return '쓸 경로를 알 수 없다.';
  const rel = relative(real(worktree), real(resolve(worktree, path)));
  if (rel === '' || rel === '..' || rel.startsWith(`..${sep}`) || isAbsolute(rel)) return '작업 폴더 밖에는 쓰지 않는다.';
  if (rel.split(/[\\/]/).some((s) => GUARDED.has(s.split(':')[0].replace(/[.\s]+$/, '').toLowerCase()))) return '.git, .claude와 agy 설정 폴더(.agents 등)는 고치지 않는다.';
  return null;
}
const readOr = (p) => { try { return readFileSync(p, 'utf8'); } catch { return null; } };

async function permit(found, ask) {
  const r = await ask('허용 여부', permissionQuestion(found));
  return allowed(r) ? null : refusal(found, r);
}

// 막을 이유(글), 두면 null. ask(kind, text)는 pi-ask의 asker.ask와 같은 모양이다.
export async function judge(payload, { worktree, readRoots = [], ask }) {
  const name = payload?.toolCall?.name;
  const args = payload?.toolCall?.args ?? {};
  if (name === 'read_file' || name === 'view_file') {
    if (typeof args.Path !== 'string' || args.Path === '') return '읽을 경로를 알 수 없다.';
    const target = real(resolve(worktree, args.Path));
    return [worktree, ...readRoots].some((root) => inside(root, target)) ? null : '작업 폴더 밖은 읽지 않는다.';
  }
  if (name === 'call_mcp_tool' && args.ServerName === 'terrarium' && args.ToolName === 'ask_operator') return null;
  if (name === 'run_command') {
    if (args.BypassSandbox === true || String(args.BypassSandbox).toLowerCase() === 'true') return '샌드박스 밖 실행은 하지 않는다.';
    const c = classifyCommand(args.CommandLine);
    return c ? permit(commandFound(c), ask) : null;
  }
  if (name === 'write_file' || name === 'edit_file') {
    const no = writeRefusal(args.Path, worktree);
    if (no) return no;
    const path = resolve(worktree, args.Path);
    if (basename(path).toLowerCase() !== 'package.json') return null;
    const before = readOr(path);
    let after = args.Content;
    if (name === 'edit_file') {
      if (before === null || typeof args.Target !== 'string' || typeof args.Replacement !== 'string' || !before.includes(args.Target)) return 'package.json을 고친 결과를 확인할 수 없다. 파일 전체를 써라.';
      after = before.replace(args.Target, () => args.Replacement);
    }
    const added = typeof after === 'string' ? addedDependencies(path, before, after) : null;
    return added ? permit(dependencyFound(args.Path, added), ask) : null;
  }
  return '이 워커가 쓸 수 없는 도구다. 파일 읽기·쓰기·고치기, 명령 실행, ask_operator만 쓴다.';
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { runNative } = await import('../native.mjs');
  const native = runNative('agy-guard', process.argv.slice(2));
  if (native !== null) process.exit(native);
  let reason;
  try {
    let raw = '';
    for await (const chunk of process.stdin) raw += chunk;
    const asker = createAsker(process.env);
    reason = await judge(JSON.parse(raw), { worktree: process.argv[2], readRoots: process.argv.slice(3), ask: (kind, text) => asker.ask(kind, text) });
  } catch (e) {
    reason = `안전장치가 판단하지 못했다(${e.code ?? e.name}).`;
  }
  console.log(JSON.stringify(reason ? { decision: 'deny', reason } : { decision: 'auto_approve' }));
}
