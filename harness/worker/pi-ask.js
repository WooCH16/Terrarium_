// Pi 워커 확장(결정 8-39): 워커가 결정이 필요하면 오퍼레이터에게 묻고, 답을 받아 같은 세션에서 이어 간다.
// run-worker가 Pi를 `--no-extensions -e <이 파일>`로 띄운다. 다른 확장·패키지는 읽지 않는다(이 파일은 node: 모듈만 쓴다).
//  - 도구 ask_operator: 워커가 이슈가 정하지 않은 갈림길에서 부른다. 답이 올 때까지 기다렸다가 결정을 돌려준다.
//  - 훅(tool_call) 가드(ADR 0016): 모든 도구 호출을 claude 워커와 같은 가드(guard.mjs --role worker)에 먼저 묻는다. 정해진 명령만, 쓰기·읽기는 작업 폴더 안만 된다.
//    run-worker가 HARNESS_PI_GUARD(가드 명령, JSON 배열)를 준다. 없거나 판정하지 못하면 막는다. OS 샌드박스는 아니다(시험이 돌리는 코드는 보지 않는다).
//  - 훅(tool_call) 묻기: 이슈에 없는 결정으로 보이는 명령(새 패키지 설치, 기존 시험 지우기, package.json 의존성 더하기)을
//    실행하기 전에 막고, 오퍼레이터에게 허용 여부를 물어 답이 `허용`일 때만 실행시킨다. 답이 없으면 막는다.
// 통로: 질문은 워크트리의 .harness/asking.md(HARNESS_ASK_FILE)에 쓴다. run-worker가 그것을 보고 오퍼레이터에게 알린다.
// 답은 오퍼레이터가 <지정 저장소 클론>/.drafts/answer-<n>-h<N>-q<질문 번호>.md(HARNESS_ANSWER_PREFIX + 번호 + .md)에 쓴다.
// 답 파일 경로는 모델에게 보이는 글에 넣지 않는다(워커가 스스로 답을 쓰지 않게).
// 통로 환경 변수가 없거나 답이 제한 시간 안에 안 오면, 도구는 "질문 파일을 쓰고 끝내라"를 돌려주고 훅은 막는다.
import { existsSync, readFileSync, writeFileSync, renameSync, rmSync, mkdirSync, lstatSync, realpathSync } from 'node:fs';
import { dirname, basename, isAbsolute, relative, resolve, sep } from 'node:path';
import { spawn } from 'node:child_process';

const MAX_ANSWER_BYTES = 16 * 1024;
const POLL_MS = 2000;
const STALE_LOCK_MS = 10 * 1000; // pid를 적기 전에 죽은 잠금

const alive = (pid) => { try { process.kill(pid, 0); return true; } catch (e) { return e.code === 'EPERM'; } };
// 잠금 폴더를 잡는다. 잡으면 true, until까지 못 잡거나 중단되면 false. 죽은 프로세스의 잠금은 빼앗는다.
async function takeLock(lock, { until, now, sleep, pollMs, signal }) {
  mkdirSync(dirname(lock), { recursive: true });
  for (;;) {
    try { mkdirSync(lock); writeFileSync(`${lock}/pid`, String(process.pid)); return true; } catch (e) { if (e.code !== 'EEXIST') throw e; }
    let stale = false;
    try { stale = !alive(Number(readFileSync(`${lock}/pid`, 'utf8'))); } catch { try { stale = now() - lstatSync(lock).mtimeMs > STALE_LOCK_MS; } catch { /* 방금 풀렸다 */ } }
    if (stale) { rmSync(lock, { recursive: true, force: true }); continue; }
    if (signal?.aborted || now() >= until) return false;
    await sleep(pollMs);
  }
}
// ---- 결정으로 보이는 명령 가려내기 ----
const PKG_MANAGERS = {
  npm: ['install', 'i', 'add', 'isntall'], pnpm: ['add', 'install', 'i'], bun: ['add', 'install', 'i'], yarn: ['add'],
  cargo: ['add'], poetry: ['add'], gem: ['install'], composer: ['require'], conda: ['install'], go: ['get'],
};
const TEST_PATH = /(^|[\\/])(tests?|__tests__|specs?)([\\/]|$)|\.(test|spec)\.[A-Za-z0-9]+$|_test\.(go|py|rb)$|(^|[\\/])test_[^\\/]*\.py$/i;
const unquote = (t) => t.replace(/^(['"])([^]*)\1$/, '$2');
const words = (seg) => (seg.match(/"[^"]*"|'[^']*'|\S+/g) ?? []).map(unquote);
const plainArgs = (args, valueFlags = []) => {
  const out = [];
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (valueFlags.includes(a)) { i++; continue; }
    if (a.startsWith('-')) continue;
    out.push(a);
  }
  return out;
};

// 명령 한 줄에서 결정으로 보이는 것. 없으면 null.
// 셸마다 나누는 법이 달라 다섯 가지로 나눠 보고, 하나라도 결정으로 보이면 묻는다. 한 가지로 줄이면 다른 셸에서 놓치는 것이 생긴다.
//   기호마다 / 홑 &에서도(출력 돌리기 2>&1, &>의 &는 빼고) / 따옴표 밖에서만 / 따옴표 밖에서만, \와 `로 이스케이프한 글자도 빼고 / 묶는 괄호와 `에서도
export function classifyCommand(command) {
  return classifyText(String(command ?? ''), 0);
}
function classifyText(text, depth) {
  return classifyIn(text.split(/&&|\|\||[;|\n]/), depth) ?? classifyIn(text.split(/&&|\|\||[;|\n]|(?<!>)&(?!>)/), depth)
    ?? classifyIn(splitOutsideQuotes(text, false), depth) ?? classifyIn(splitOutsideQuotes(text, true), depth)
    ?? classifyIn(text.split(/[;|&\n(){}`]/), depth);
}
// 명령을 통째로 넘겨받는 것. 값은 뒤에 명령이 오는 깃발이고, null이면 앞쪽 깃발만 건너뛴다.
const SH_FLAG = /^-[A-Za-z]*c$/;
const CMD_FLAG = /^(?:\/\/?[A-Za-z])*?\/\/?[CcKk]/; // /c, //c(Git Bash), /s/c, /c"명령"
const HANDS_OVER = { bash: SH_FLAG, sh: SH_FLAG, dash: SH_FLAG, zsh: SH_FLAG, ksh: SH_FLAG, cmd: CMD_FLAG, powershell: null, pwsh: null, wsl: null, env: null, eval: null, iex: null, 'invoke-expression': null };
const MAX_DEPTH = 3;
function handedOver(bin, args) {
  if (!Object.hasOwn(HANDS_OVER, bin)) return [];
  const flag = HANDS_OVER[bin];
  let list = args;
  if (flag) {
    const at = args.findIndex((a) => flag.test(a));
    if (at < 0) return [];
    const glued = bin === 'cmd' ? args[at].replace(flag, '') : '';
    list = [...(glued ? [glued] : []), ...args.slice(at + 1)];
  } else if (bin === 'powershell' || bin === 'pwsh') {
    const file = args.findIndex((a) => /^-[Ff]([Ii]([Ll]([Ee])?)?)?$/.test(a)); // 뒤는 스크립트의 인자다
    if (file >= 0) list = args.slice(0, file);
  }
  const out = [];
  for (let i = 0; i < list.length && out.length < 4; i++) {
    if (list[i].startsWith('-')) continue;
    out.push(unquote(list.slice(i).join(' ')));
    if (i === 0 || !list[i - 1].startsWith('-')) break; // 깃발 바로 뒤는 그 깃발의 값일 수 있어 하나 더 본다
  }
  return out;
}
function splitOutsideQuotes(text, escapes) {
  const escape = (i) => escapes && (text[i] === '\\' || text[i] === '`');
  const out = [];
  let from = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (escape(i)) i++;
    else if (c === '"' || c === "'") {
      let end = i + 1;
      while (end < text.length && text[end] !== c) end += c === '"' && escape(end) ? 2 : 1;
      if (end < text.length) i = end; // 닫히지 않은 따옴표는 그냥 글자로 본다
    } else if (c === ';' || c === '|' || c === '\n' || (c === '&' && text[i - 1] !== '>' && text[i + 1] !== '>')) {
      out.push(text.slice(from, i));
      from = i + 1;
    }
  }
  return [...out, text.slice(from)];
}
function classifyIn(segments, depth) {
  for (const seg of segments) {
    let w = words(seg.trim());
    while (w.length && /^[A-Za-z_][A-Za-z0-9_]*=/.test(w[0])) w = w.slice(1); // 앞의 VAR=값
    if (w[0] === 'sudo' || w[0] === '&') w = w.slice(1); // & 는 PowerShell의 실행 연산자(agy 워커의 셸)
    if (!w.length) continue;
    const bin = basename(w[0]).toLowerCase().replace(/\.(exe|cmd|bat|ps1)$/, '');
    let rest = w.slice(1);
    for (const inner of depth < MAX_DEPTH ? handedOver(bin, rest) : []) {
      const found = classifyText(inner, depth + 1);
      if (found) return found;
    }
    // python -m pip install …, py -m pip …
    if ((bin === 'python' || bin === 'python3' || bin === 'py') && rest[0] === '-m' && rest[1] === 'pip') rest = rest.slice(2);
    const isPip = bin === 'pip' || bin === 'pip3' || ((bin === 'python' || bin === 'python3' || bin === 'py') && w[1] === '-m');
    if (isPip || (bin === 'uv' && rest[0] === 'pip')) {
      const r = bin === 'uv' ? rest.slice(1) : rest;
      if (r[0] === 'install' && plainArgs(r.slice(1), ['-r', '--requirement', '-e', '--editable', '-c', '--constraint', '-i', '--index-url', '--target', '-t']).filter((a) => a !== '.').length) return { category: '새 외부 패키지 설치', command: seg.trim() };
      continue;
    }
    if (bin === 'uv' && rest[0] === 'add') return { category: '새 외부 패키지 설치', command: seg.trim() };
    if (bin === 'dotnet' && rest[0] === 'add' && rest.includes('package')) return { category: '새 외부 패키지 설치', command: seg.trim() };
    if (Object.hasOwn(PKG_MANAGERS, bin) && PKG_MANAGERS[bin].includes(rest[0]) && plainArgs(rest.slice(1)).length) return { category: '새 외부 패키지 설치', command: seg.trim() };
    // 시험 지우기: rm·del·git rm·Remove-Item 등에 시험 경로
    const delArgs = ['rm', 'del', 'erase', 'rmdir', 'rd', 'unlink', 'remove-item', 'ri'].includes(bin) ? rest : bin === 'git' && rest[0] === 'rm' ? rest.slice(1) : null;
    if (delArgs && plainArgs(delArgs).some((a) => TEST_PATH.test(a))) return { category: '기존 시험 지우기', command: seg.trim() };
  }
  return null;
}

const depKeys = (text) => {
  try {
    const j = JSON.parse(text);
    return new Set(['dependencies', 'devDependencies', 'peerDependencies', 'optionalDependencies'].flatMap((k) => Object.keys(j?.[k] ?? {})));
  } catch { return null; }
};
// write·edit 도구가 package.json에 새 의존성을 더하는지. 더하면 그 이름들, 아니면 null.
export function addedDependencies(path, before, after) {
  if (basename(String(path ?? '')).toLowerCase() !== 'package.json') return null;
  const a = depKeys(after);
  if (!a) return null;
  const b = depKeys(before ?? '{}') ?? new Set();
  const added = [...a].filter((k) => !b.has(k));
  return added.length ? added : null;
}
const readOr = (p, fallback) => { try { return readFileSync(p, 'utf8'); } catch { return fallback; } };
function afterEdit(before, input) {
  const edits = Array.isArray(input?.edits) ? input.edits : [input];
  let text = before;
  for (const e of edits) {
    const o = e?.oldText ?? e?.old_string;
    const n = e?.newText ?? e?.new_string;
    if (typeof o !== 'string' || typeof n !== 'string') return null;
    if (!text.includes(o)) return null;
    text = text.replace(o, () => n);
  }
  return text;
}

// ---- 오퍼레이터에게 묻기 ----
export function createAsker(env = process.env, { now = () => Date.now(), sleep = (ms) => new Promise((r) => setTimeout(r, ms)), pollMs = Number(env.HARNESS_ASK_POLL_MS) > 0 ? Number(env.HARNESS_ASK_POLL_MS) : POLL_MS } = {}) {
  const askFile = env.HARNESS_ASK_FILE;
  const prefix = env.HARNESS_ANSWER_PREFIX;
  const issue = env.HARNESS_WORKER_ISSUE;
  const waitMs = Number(env.HARNESS_ASK_WAIT_MS) > 0 ? Number(env.HARNESS_ASK_WAIT_MS) : 30 * 60 * 1000;
  const limit = Number(env.HARNESS_ASK_LIMIT) > 0 ? Number(env.HARNESS_ASK_LIMIT) : 3;
  // agy 워커는 훅과 묻기 서버가 다른 프로세스다. 상태 폴더가 있으면 횟수와 차례를 그곳에서 나눈다(Pi는 한 프로세스라 쓰지 않는다).
  const state = env.HARNESS_ASK_STATE;  let count = 0;
  let chain = Promise.resolve();
  const ready = typeof askFile === 'string' && askFile !== '' && typeof prefix === 'string' && prefix !== '' && /^[1-9]\d*$/.test(issue ?? '');
  // 답: { answer } | { none: true }(통로 없음·시간 초과·중단) | { limit: true }
  async function once(kind, text, signal) {
    if (!ready) return { none: true };
    const until = now() + waitMs; // 차례를 기다린 시간도 대기 시간에 든다(훅 제한 시간 안에 끝나야 한다)
    if (!state) return exchange(kind, text, signal, until);
    const lock = `${state}/lock`;
    if (!(await takeLock(lock, { until, now, sleep, pollMs, signal }))) return { none: true };
    try {
      try { count = Number(readFileSync(`${state}/count`, 'utf8')) || 0; } catch { count = 0; }
      return await exchange(kind, text, signal, until);
    } finally {
      rmSync(lock, { recursive: true, force: true });
    }
  }
  async function exchange(kind, text, signal, until) {
    if (count >= limit) return { limit: true };
    count++;
    if (state) writeFileSync(`${state}/count`, String(count));    const id = `${process.pid}-${count}`;
    const answerFile = `${prefix}${id}.md`;
    rmSync(answerFile, { force: true }); // 같은 번호의 옛 답은 이번 답이 아니다
    mkdirSync(dirname(askFile), { recursive: true });
    const tmp = `${askFile}.${process.pid}.tmp`;
    writeFileSync(tmp, ['## 질문 번호', id, '', '## 종류', kind, '', '## 이슈 번호', issue, '', '## 질문', String(text).trim(), ''].join('\n'));
    renameSync(tmp, askFile);
    try {
      for (;;) {
        if (signal?.aborted) return { none: true };
        let st = null;
        try { st = lstatSync(answerFile); } catch { /* 아직 없음 */ }
        if (st) {
          if (!st.isFile() || st.size > MAX_ANSWER_BYTES) { rmSync(answerFile, { force: true }); return { none: true }; }
          const answer = readFileSync(answerFile, 'utf8').trim();
          rmSync(answerFile, { force: true });
          if (answer) return { answer };
        }
        if (now() >= until) return { none: true };
        await sleep(pollMs);
      }
    } finally {
      rmSync(askFile, { force: true });
    }
  }
  // 한 번에 하나씩: Pi는 같은 응답의 도구 호출을 동시에 돌린다. 두 질문이 한 답을 나눠 갖지 않게 줄 세운다.
  const ask = (kind, text, signal) => {
    const p = chain.then(() => once(kind, text, signal));
    chain = p.catch(() => {});
    return p;
  };
  return { ask, get count() { return count; }, limit };
}

const FALLBACK = '고르지 말고 워크트리의 .harness/worker-question.md에 `## 이슈 번호`와 `## 질문`을 쓰고 작업을 끝내라(결과 파일은 쓰지 않는다). 오퍼레이터가 답한 뒤 다시 부른다.';
export function toolText(r, limit) {
  if (r.answer) return `오퍼레이터 결정:\n${r.answer}\n\n이 결정대로 계속한다. 같은 것을 다시 묻지 않는다.`;
  if (r.limit) return `이번 실행의 질문 한도(${limit}번)에 닿았다. 더 묻지 않는다. ${FALLBACK}`;
  return `오퍼레이터의 답을 받지 못했다. ${FALLBACK}`;
}
// 훅이 물은 허용 여부의 답: 첫 줄이 `허용`으로 시작하면 실행한다.
export const allowed = (r) => Boolean(r.answer) && /^허용/.test(r.answer.split(/\r?\n/).find((l) => l.trim())?.trim() ?? '');

export const ASK_DESCRIPTION = '이슈가 정하지 않은 갈림길(목표·완료 기준이 두 가지로 읽혀 동작이 달라짐, 기준끼리 부딪히거나 그대로는 맞출 수 없음, 이슈에 없는 새 패키지·다른 코드가 쓰는 함수·인자·파일 형식 바꾸기·기존 시험 지우기가 필요함)에서 고르지 말고 이 도구로 오퍼레이터에게 묻는다. 답이 올 때까지 기다렸다가 결정을 돌려준다.';
export const ASK_PARAMETERS = {
  type: 'object',
  properties: { question: { type: 'string', description: '정해지지 않은 것, 고를 수 있는 것(가, 나 …)과 각각 무엇이 달라지는지, 권하는 것과 이유' } },
  required: ['question'],
  additionalProperties: false,
};
export const permissionQuestion = (found) => `${found}\n\n이슈에 없는 결정이라 실행 전에 허용을 묻는다. 첫 줄에 \`허용\` 또는 \`거부\`와 이유를 적어 답한다.`;
export const refusal = (found, r) => (r.answer ? `오퍼레이터가 허용하지 않았다: ${r.answer}` : `이슈에 없는 결정(${found.split(':')[0]})이라 오퍼레이터의 허용 없이는 실행하지 않는다. 이 명령 없이 하거나, ${FALLBACK}`);
export const commandFound = (c) => `${c.category}: 워커가 다음 명령을 실행하려 한다.\n\`${c.command}\``;
export const dependencyFound = (path, added) => `새 외부 패키지 설치: 워커가 ${path}에 의존성을 더하려 한다: ${added.join(', ')}`;

// ---- 실행 전 가드 (ADR 0016) ----
const GUARD_WAIT_MS = 55 * 1000; // guard.mjs 안의 제한(50초)보다 길게
const NO_GUARD = '하네스 가드 설정(HARNESS_PI_GUARD)이 없거나 올바르지 않아 모든 도구를 막는다.';
// { root, judge }
export function createGuard(env = process.env, { timeoutMs = GUARD_WAIT_MS } = {}) {
  let cmd = null;
  try { cmd = JSON.parse(env.HARNESS_PI_GUARD); } catch { /* 아래에서 막는다 */ }
  const root = Array.isArray(cmd) && cmd.length > 1 && cmd.every((a) => typeof a === 'string' && a !== '') && cmd.includes('--worktree') ? cmd[cmd.indexOf('--worktree') + 1] : null;
  if (!root) return { root: null, judge: async () => NO_GUARD };
  return { root, judge: createJudge(cmd, { timeoutMs }) };
}
// 가드 명령을 띄워 묻는다: judge(훅 입력) → 막을 이유, 허용이면 null. 종료 코드 0만 허용이다.
export function createJudge(cmd, { timeoutMs = GUARD_WAIT_MS, requireRole = true } = {}) {
  return (input) => new Promise((done) => {
    let err = '';
    let timer = null;
    const end = (reason) => { clearTimeout(timer); done(reason); };
    const failed = (why) => end(`하네스 가드가 판정하지 못해 막는다(${why}).`);
    let child;
    try { child = spawn(cmd[0], cmd.slice(1), { stdio: ['pipe', 'ignore', 'pipe'], windowsHide: true, env: { ...process.env, HARNESS_REQUIRE_ROLE: requireRole ? '1' : '' } }); } catch (e) { failed(e.code ?? e.message); return; }
    timer = setTimeout(() => { child.kill('SIGKILL'); failed('시간 초과'); }, timeoutMs);
    child.on('error', (e) => failed(e.code ?? e.message));
    child.stderr.setEncoding('utf8');
    child.stderr.on('data', (d) => { if (err.length < 8192) err += d; });
    child.stdin.on('error', () => { /* 읽지 않고 끝난 가드: 종료 코드로 가린다 */ });
    child.on('close', (code) => {
      if (code === 0) end(null);
      else if (code === 2) end(err.trim() || '하네스 가드가 막았다.');
      else failed(`종료 코드 ${code ?? '없음'}`);
    });
    child.stdin.end(JSON.stringify(input));
  });
}

// Pi는 ~, @, file:, /c/…, 특수 공백을 스스로 바꿔 연다. 판정한 경로와 여는 경로가 달라지므로 그런 모양은 받지 않는다.
export function safePath(path, cwd) {
  if (typeof path !== 'string' || path === '') return { no: '경로가 없다.' };
  const win = process.platform === 'win32';
  const rest = win && /^[A-Za-z]:[\\/]/.test(path) ? path.slice(2) : path;
  if (/^[~@]/.test(path) || /[\0\u00A0\u2000-\u200A\u202F\u205F\u3000]/.test(path) || rest.includes(':') || (win && rest === path && /^[\\/]/.test(path)) || /^[\\/]{2}/.test(rest))
    return { no: `이 모양의 경로는 쓰지 않는다: ${path}. 작업 폴더 기준 상대 경로(예: src/a.js)로 쓴다.` };
  return { path: resolve(cwd, path) };
}
// 링크까지 풀어 작업 폴더 안에 실제로 있는 것만.
function readRefusal(path, root) {
  let real;
  let base;
  try { real = realpathSync.native(path); base = realpathSync.native(root); } catch { return `없거나 열 수 없는 경로다: ${path}`; }
  const rel = relative(base, real);
  return rel === '..' || rel.startsWith(`..${sep}`) || isAbsolute(rel) ? '작업 폴더 밖은 읽지 않는다.' : null;
}
// 오퍼레이터에게 허용을 물어도 되는 모양: 한 줄 전체가 그 결정 명령 하나이고, 셸이 풀 것과 밖을 가리키는 인자가 없다.
export function simpleDecision(command, found) {
  const c = String(command ?? '').trim();
  if (!found || found.command !== c || /[$`<>(){}\\*?~!#&|;\r\n]/.test(c)) return false;
  const w = words(c);
  return w[0] !== 'sudo' && !/^[A-Za-z_][A-Za-z0-9_]*=/.test(w[0]) && w.slice(1).every((a) => !/(^|[=/])\.\.(\/|$)|(^|=)(\/|[A-Za-z]:)/.test(a));
}

const READ_TOOLS = { read: 'Read', grep: 'Grep', find: 'Glob', ls: 'Glob' };
export const PI_TOOLS = ['read', 'bash', 'edit', 'write', 'grep', 'find', 'ls', 'ask_operator'];
// 도구 호출을 가드에 묻는다. 막을 이유, 허용이면 null. 경로는 판정한 절대 경로로 input에 적어 Pi가 그대로 열게 한다.
async function guardCall(event, ctx, guard) {
  if (!guard.root) return NO_GUARD;
  const tool = event.toolName;
  const input = event.input ?? {};
  const cwd = ctx?.cwd ?? guard.root;
  const ask = (tool_name, tool_input) => guard.judge({ hook_event_name: 'PreToolUse', tool_name, tool_input, cwd });
  if (tool === 'bash') return typeof input.command === 'string' ? ask('Bash', { command: input.command }) : '명령이 없다.';
  if (Object.hasOwn(READ_TOOLS, tool)) {
    if (tool !== 'read' && (input.path === undefined || input.path === null || input.path === '')) input.path = guard.root;
    const p = safePath(input.path, cwd);
    const no = p.no ?? readRefusal(p.path, guard.root);
    if (no) return no;
    input.path = p.path;
    return ask(READ_TOOLS[tool], tool === 'read' ? { file_path: p.path } : { pattern: input.pattern ?? '*', path: p.path, ...(input.glob ? { glob: input.glob } : {}) });
  }
  if (tool === 'write' || tool === 'edit') {
    const p = safePath(input.path, cwd);
    if (p.no) return p.no;
    input.path = p.path;
    if (tool === 'write') return ask('Write', { file_path: p.path, content: input.content });
    const edits = Array.isArray(input.edits) ? input.edits : [input];
    return ask('MultiEdit', { file_path: p.path, edits: edits.map((e) => ({ old_string: e?.oldText, new_string: e?.newText })) });
  }
  return `이 워커가 쓸 수 없는 도구다(${tool ?? '이름 없음'}). ${PI_TOOLS.join(', ')}만 쓴다.`;
}

export default function piAsk(pi, env = process.env, guard = createGuard(env)) {
  const asker = createAsker(env);
  pi.registerTool({
    name: 'ask_operator',
    label: '오퍼레이터에게 묻기',
    description: ASK_DESCRIPTION,
    parameters: ASK_PARAMETERS,
    async execute(_id, params, signal) {
      const r = await asker.ask('질문', params?.question ?? '', signal);
      return { content: [{ type: 'text', text: toolText(r, asker.limit) }], details: { answered: Boolean(r.answer) } };
    },
  });
  pi.on('tool_call', async (event, ctx) => {
    if (event?.toolName === 'ask_operator') return undefined;
    let found = null;
    if (event?.toolName === 'bash') {
      const c = classifyCommand(event.input?.command);
      if (guard.root && simpleDecision(event.input?.command, c)) found = commandFound(c); // 가드가 늘 막는 명령이라, 오퍼레이터가 허용한 때만 연다
    }
    if (!found) {
      const no = await guardCall(event ?? {}, ctx, guard);
      if (no) return { block: true, reason: no };
    }
    if (event?.toolName === 'write' || event?.toolName === 'edit') {
      const p = event.input.path;
      const before = readOr(p, null);
      const after = event.toolName === 'write' ? event.input?.content : before === null ? null : afterEdit(before, event.input);
      if (typeof after !== 'string' && before !== null && basename(p).toLowerCase() === 'package.json') return { block: true, reason: 'package.json을 고친 결과를 확인할 수 없다. 파일 전체를 써라.' };
      const added = typeof after === 'string' ? addedDependencies(p, before, after) : null;
      if (added) found = dependencyFound(p, added);
    }
    if (!found) return undefined;
    const r = await asker.ask('허용 여부', permissionQuestion(found), ctx?.signal);
    if (allowed(r)) return undefined;
    return { block: true, reason: refusal(found, r) };
  });
}
