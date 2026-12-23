// 워커 시작: node run-worker.mjs --handoff h<N> --issue <n> --model <name> [--base main] [--detach yes]
// --detach yes: 기다리지 않고 바로 대기 번호를 낸다(서로 기대지 않는 이슈의 워커 동시 실행, background.mjs cliEntry가 처리).
// 이슈 브랜치 h<N>/issue-<n>의 워크트리를 만들고 러너를 최대 (workerRetries+1)번 실행해 .harness/worker-result.md를 검사한다.
// stdout에는 한 줄 JSON(시작·종료 main 해시, 시도 횟수, model(실제로 띄운 모델 타입), replacedFrom·replacedReason(대체됐을 때), 워크트리 이름)만, 오류는 stderr에 `오류:` 한 줄.
// 지정 모델을 쓸 수 없으면(허용 목록 밖, CLI 없음) operator.config.json의 fallback을 순환한다. publicOnly 모델(muse)은 이슈 본문에 `공개 가능: 예`가 있을 때만 대체로 쓴다.
// 그 때문에 쓸 모델이 남지 않으면 status 막힘(종료 코드 1), 아예 쓸 모델이 없으면 종료 코드 2다. 러너를 띄우지 못한 경우(실행 실패)는 대체하지 않고 종료 코드 2다.
// 종료 코드: 0 성공, 1 막힘(모든 시도 실패), 2 설정·인자·모델·저장소 실패, 3 중단(stop-operator의 표시), 4 결정 필요(워커가 묻고 멈춤).
// 워커는 이슈가 정하지 않은 갈림길에서 고르지 않고 .harness/worker-question.md를 쓰고 멈춘다(결정 8-38). 그러면 status 결정필요와 질문 파일 경로만 낸다(본문은 내지 않는다).
// 오퍼레이터가 <지정 저장소 클론>/.drafts/answer-<n>-h<N>.md에 결정을 쓰고 --answer yes로 다시 부르면 같은 워크트리·브랜치에서 이어 한다.
// 이어 하기는 질문 기록(handoffs/h<N>/question-<n>.json, 오퍼레이터가 쓰지 못하는 곳)이 있을 때만 된다. 같은 하달 재작업 통로가 아니다. 질문은 이슈마다 MAX_QUESTIONS번까지.
import { readFileSync, writeFileSync, appendFileSync, mkdirSync, existsSync, lstatSync, statSync, realpathSync, renameSync, rmSync, rmdirSync, readdirSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { delimiter, resolve as resolvePath, isAbsolute } from 'node:path';
import { spawn as nodeSpawn, execFileSync } from 'node:child_process';
import { pathToFileURL, fileURLToPath } from 'node:url';
import { loadOperatorConfig, ConfigError } from './config.mjs';
import { handoffNames } from './handoff.mjs';
import { resolveModel, runnerCommand, publicOkOf, ModelBlockedError, difficultyOf } from './runners.mjs';
import { sessionSettings, isStopped, assertPlain, killTree, pruneDeadPids } from './launch.mjs';
import { defaultExec } from './run-operator.mjs';
import { launcher, createObserver, modelMatches } from '../../../../harness/operator/model-exec.mjs';
import { buildAgyHome, AGY_DIRS } from './agy-home.mjs';
import { agyRefusal, VERIFIED_FILE } from '../../../../harness/operator/agy-check.mjs';
import { workerEnv } from '../../../../harness/operator/worker-env.mjs';
import { acquireSlot, createSampler, currentLimit, recordSample, claimCount } from '../../../../harness/operator/worker-slots.mjs';
import { readSecret } from './env-file.mjs';
import { OWNER_DECISION_HEAD, RESULT_FIELDS } from './protocol.mjs';
import { harnessPath, harnessUrl } from '../real-harness.mjs';

const fwd = (p) => String(p).replace(/\\/g, '/').replace(/\/+$/, '');
const ONE_LINE = (text) => String(text).replace(/[\p{Cc}\p{Zl}\p{Zp}]/gu, ' ').replace(/\s+/g, ' ').trim().slice(0, 300);
const DEFAULT_TIMEOUT_MS = 2 * 60 * 60 * 1000;
const DEFAULT_STALL_MS = 15 * 60 * 1000; // 러너가 이 시간 동안 아무것도 출력하지 않으면 멈춘 것으로 보고 대체 모델로 넘긴다
const MAX_PIDS = 64;
const MAX_RESULT_BYTES = 64 * 1024;
const MAX_BODY_BYTES = 200 * 1024;
const TOOLS = 'Bash Write Edit Read Glob Grep';
export const QUESTION_EXIT = 4;
// Pi 워커 확장(결정 8-39): 워커가 묻고 기다리는 도구 ask_operator와, 이슈에 없는 결정으로 보이는 명령을 실행 전에 허용 여부로 묻는 훅.
// Pi는 --no-extensions 그대로 이 파일 하나만 -e로 읽는다. 질문은 워크트리의 .harness/asking.md, 답은 오퍼레이터가 .drafts/answer-<n>-h<N>-q<번호>.md에 쓴다.
export const PI_ASK_EXT = fwd(harnessPath('worker/pi-ask.js'));
const ASKING_REL = '.harness/asking.md';
// 확장이 쓴 질문 파일의 번호와 종류. 없거나 모양이 틀리면 null.
function readAsking(file) {
  let t;
  try { t = readFileSync(file, 'utf8'); } catch { return null; }
  const id = /## 질문 번호\r?\n(\d{1,10}-\d{1,4})\s*(?:\r?\n|$)/.exec(t)?.[1];
  const kind = /## 종류\r?\n(질문|허용 여부)\s*(?:\r?\n|$)/.exec(t)?.[1];
  return id && kind ? { id, kind } : null;
}
export const MAX_QUESTIONS = 2;
const MAX_QUESTION_BYTES = 16 * 1024;
const MAX_ANSWER_BYTES = 16 * 1024;
const QUESTION_REL = '.harness/worker-question.md';
export const questionRecordFile = (run, handoff, issue) => `${run}/handoffs/${handoff}/question-${issue}.json`;
export const answerFile = (issuesClone, handoff, issue) => `${fwd(issuesClone)}/.drafts/answer-${issue}-${handoff}.md`;

// 워크트리에서 커밋·병합되면 안 되는 이름(프로젝트 설정·지침 파일)과 워커 입출력 폴더.
const EXCLUDE = ['.claude', 'CLAUDE.md', 'AGENTS.md', 'CLAUDE.local.md', '.mcp.json', '.harness/'];
// 실행 경로(ADR 0004): 모델 값마다 operator.config.json의 runners.<모델>.cli가 어느 CLI로 부를지 정한다(pi | agy | claude).
// 기본 설정: claude는 Claude Code(훅 있음, ADR 0015), gemini·muse는 Pi(ADR 0009, 이슈 #26). agy CLI(--sandbox)나 Pi 경유 claude도 설정으로 쓸 수 있다.
// 격리(쓰기 범위 제한)는 CLI마다 다르다. agy는 --sandbox와 워커별 가짜 홈의 안전장치(agy-home.mjs, T8), Pi는 없다(작업 폴더가 워크트리라는 것뿐).
// ADR 0003이 이 저장소에 없어 워커 격리 규칙은 미확인이다. 여기 없는 CLI는 격리를 확인하지 못한 것이라 실행하지 않는다.
const SANDBOX_BY_CLI = {
  agy: () => ['--sandbox'],
  pi: () => [],
};
const ISOLATION = { claude: '훅 설정(sessionSettings)', agy: 'agy 샌드박스 + 가짜 홈의 안전장치 훅(허용 목록, 명령은 훅이 승인해야 실행, 결정으로 보이는 명령은 묻기). 훅이 고장 나도 작업 폴더 안 파일 쓰기·웹 검색·하위 에이전트는 막지 못한다. 저장소의 AGENTS.md·GEMINI.md는 읽힌다', pi: '훅(하네스 워커 가드: 정해진 명령만, 작업 폴더 밖 읽기·쓰기를 막고, 결정으로 보이는 명령은 묻는다). OS 샌드박스는 없어 시험이 돌리는 코드는 막지 못한다' };
const cliOf = (cfg, model) => cfg.runners[model]?.cli ?? (model === 'gemini' ? 'agy' : model === 'claude' ? 'claude' : null);

// 설정 폴더(agy-home.mjs)에 무언가 들어 있거나 폴더가 아닌 것이 있으면 심긴 것이다. 빈 폴더는 이 실행기가 미리 만든 것이다. agy 워커에서만 본다.
const agyDirsIn = (dir) => AGY_DIRS.filter((d) => { try { const st = lstatSync(`${dir}/${d}`); return !st.isDirectory() || readdirSync(`${dir}/${d}`).length > 0; } catch { return false; } });
const removeEmptyAgyDirs = (dir) => { for (const d of AGY_DIRS) { try { rmdirSync(`${dir}/${d}`); } catch { /* 없거나 비어 있지 않으면 둔다 */ } } };
// stream-json이어야 중간 출력이 있어 멈춤 판정(stallMs)에 걸리지 않고, 관찰기가 읽을 수 있다.
function asStreamJson(args) {
  const out = [...args];
  const i = out.indexOf('--output-format');
  if (i < 0) out.push('--output-format', 'stream-json'); else out[i + 1] = 'stream-json';
  return out;
}

class UsageError extends Error {}

function parseArgs(argv) {
  const seen = {};
  for (let i = 0; i < argv.length; i += 2) {
    const flag = argv[i];
    if (!['--handoff', '--issue', '--model', '--base', '--answer'].includes(flag)) throw new UsageError(`알 수 없는 인자입니다: ${JSON.stringify(String(flag)).slice(0, 40)}. 사용법: --handoff h<N> --issue <n> --model <name> [--base <브랜치> | --answer yes]`);
    if (flag in seen) throw new UsageError(`인자 ${flag}가 두 번 이상 있습니다.`);
    if (argv[i + 1] === undefined) throw new UsageError(`인자 ${flag}에 값이 필요합니다.`);
    seen[flag] = argv[i + 1];
  }
  for (const flag of ['--handoff', '--issue', '--model']) if (!(flag in seen)) throw new UsageError(`인자 ${flag}가 필요합니다.`);
  if (!/^h[1-9]\d{0,8}$/.test(seen['--handoff'])) throw new UsageError('--handoff는 h<번호> 모양이어야 합니다(예: h1).');
  if (!/^[1-9]\d{0,8}$/.test(seen['--issue'])) throw new UsageError('--issue는 양의 정수 이슈 번호여야 합니다(예: 7).');
  if (!/^[A-Za-z0-9][A-Za-z0-9._:-]{0,39}$/.test(seen['--model'])) throw new UsageError('--model은 영문·숫자·._:-로 된 모델 이름이어야 합니다.');
  const base = seen['--base'] ?? 'main';
  if (!/^[A-Za-z0-9][A-Za-z0-9._/-]{0,99}$/.test(base) || base.includes('..') || base.includes('//') || /[/.]$/.test(base) || /\.lock(\/|$)/.test(base)) {
    throw new UsageError('--base는 안전한 브랜치 이름이어야 합니다(앞에 -, .., 공백·제어 문자, 끝의 / . .lock 불가).');
  }
  if ('--answer' in seen && seen['--answer'] !== 'yes') throw new UsageError('--answer는 yes만 받습니다.');
  const answer = seen['--answer'] === 'yes';
  // 이어 하기의 시작점은 질문 기록에 있다. 다른 시작점을 주면 섞이므로 받지 않는다.
  if (answer && '--base' in seen) throw new UsageError('--answer yes는 --base와 함께 쓰지 않습니다(시작점은 질문 기록을 따릅니다).');
  return { handoff: seen['--handoff'], issue: Number(seen['--issue']), model: seen['--model'], base, answer };
}

// 질문 기록(이어 하기의 근거). 없거나 깨졌으면 null.
function readQuestionRecord(file, issue) {
  try {
    const r = JSON.parse(readFileSync(file, 'utf8'));
    return r && r.issue === issue && typeof r.requestedModel === 'string' && typeof r.base === 'string' && /^[0-9a-f]{40}$/.test(r.baseCommit ?? '') && Number.isSafeInteger(r.rounds) ? r : null;
  } catch { return null; }
}
// 워커의 질문 파일. 없으면 null, 모양이 틀리면 { reason }, 맞으면 { text }(질문 칸).
function readQuestion(worktree, issue) {
  const file = `${worktree}/${QUESTION_REL}`;
  let st;
  try { st = lstatSync(file); } catch { return null; }
  if (!st.isFile() || st.size > MAX_QUESTION_BYTES) return { reason: '질문 파일(.harness/worker-question.md)이 일반 파일이 아니거나 너무 큽니다.' };
  const sections = {};
  let name = null;
  for (const line of readFileSync(file, 'utf8').split(/\r?\n/)) {
    const m = /^##\s+(.+?)\s*$/.exec(line);
    if (m) { name = m[1]; sections[name] = ''; } else if (name !== null) sections[name] += `${line}\n`;
  }
  if ((sections['이슈 번호'] ?? '').trim().replace(/^#/, '') !== String(issue)) return { reason: `질문 파일의 이슈 번호가 이 이슈(${issue})와 다릅니다.` };
  const text = (sections['질문'] ?? '').trim();
  if (!text) return { reason: '질문 파일에 ## 질문 칸이 없거나 비어 있습니다.' };
  return { text };
}

// 러너가 쓸 비밀값(runners.<m>.secretEnv, 이슈 #26). 하나라도 없으면 null. 값은 러너의 환경 변수로만 넘기고 기록하지 않는다.
export function secretsFor(cfg, model, { env, run, harnessDir }) {
  const out = {};
  for (const name of cfg.runners[model]?.secretEnv ?? []) {
    const r = readSecret(name, { env: { ...process.env, ...env }, run, harnessDir });
    if (!r) return null;
    out[name] = r.value;
  }
  return out;
}

// 비밀값이 없어 쓸 수 없는 모델이면 그 까닭(이름만, 값은 다루지 않는다). 아니면 null.
export function missingSecrets(cfg, model, { env, run, harnessDir }) {
  const names = (cfg.runners[model]?.secretEnv ?? []).filter((name) => { try { return readSecret(name, { env: { ...process.env, ...env }, run, harnessDir }) === null; } catch { return false; } });
  return names.length ? `비밀값 ${names.join('·')} 없음` : null;
}

export function defaultAvailable(env, cfg, where = {}) {
  // 러너는 셸 없이 띄우므로 .CMD·.BAT 래퍼는 띄울 수 없다. 실행 파일(.EXE·.COM)만 찾은 것으로 본다.
  const exts = process.platform === 'win32' ? ['', ...(env.PATHEXT || process.env.PATHEXT || '.EXE;.CMD').split(';').filter((x) => /^\.(exe|com)$/i.test(x))] : [''];
  return (model) => {
    if (secretsFor(cfg, model, { env, ...where }) === null) return false; // 비밀값이 없으면 쓸 수 없다(대체 표로 넘어간다)
    const cli = cfg.runners[model]?.cli;
    if (cli && cfg.runners[model].command?.[0] === cli) return launcher(cli, env) !== null;
    const bin = cliOf(cfg, model) === 'claude' && env.HARNESS_CLAUDE_BIN ? env.HARNESS_CLAUDE_BIN : cfg.runners[model]?.command?.[0];
    if (!bin) return false;
    if (isAbsolute(bin) || /[\\/]/.test(bin)) return existsSync(bin);
    const path = env.PATH ?? env.Path ?? process.env.PATH ?? process.env.Path ?? '';
    return path.split(delimiter).filter(Boolean).some((dir) => exts.some((x) => existsSync(`${dir}/${bin}${x}`)));
  };
}

// ---- session.json: 러너 pid를 pids에 적는다(stop-operator가 이 pid들을 종료한다). 오퍼레이터가 쓴 pid·시작 시각은 보존한다. ----
function readSessionFile(file) {
  let raw;
  try { raw = readFileSync(file, 'utf8'); } catch (e) { if (e.code === 'ENOENT') return null; throw new Error(`session.json을 읽을 수 없습니다(${e.code ?? '읽기 오류'})`); }
  let data;
  try { data = JSON.parse(raw); } catch { throw new Error('session.json이 올바른 JSON이 아닙니다. 시작하지 않습니다.'); }
  if (data === null || typeof data !== 'object' || Array.isArray(data)) throw new Error('session.json 형식이 올바르지 않습니다. 시작하지 않습니다.');
  if (data.pids !== undefined && !Array.isArray(data.pids)) throw new Error('session.json의 pids가 배열이 아닙니다. 시작하지 않습니다.');
  return data;
}
function writeSessionFile(file, data) {
  const tmp = `${file}.${process.pid}.tmp`;
  writeFileSync(tmp, JSON.stringify(data, null, 2));
  renameSync(tmp, file);
}
// 같은 하달의 워커들이 한 파일을 함께 고치므로 쓴 뒤 다시 읽어 확인하고, 사라졌으면 다시 쓴다.
function updateSession(file, mutate, confirm) {
  for (let i = 0; i < 8; i++) {
    const next = mutate(readSessionFile(file));
    writeSessionFile(file, next);
    if (confirm(readSessionFile(file))) return next;
  }
  throw new Error('session.json에 pid를 기록하지 못했습니다(동시 갱신 충돌).');
}
function registerPid(file, pid, now, probe) {
  updateSession(file, (cur) => {
    // 이미 끝난 세션의 기록(endedAt·stoppedAt)은 죽은 오퍼레이터 pid를 버리고 새 기록으로 바꾼다. 아직 살아 있는 워커 pid는 남기고 죽은 pid만 걸러낸다.
    const live = cur && !cur.endedAt && !cur.stoppedAt;
    const base = live ? cur : { startedAt: now().toISOString(), mode: 'worker', driverPid: process.pid };
    const pids = [...new Set([...(live ? (base.pids ?? []) : pruneDeadPids(cur?.pids ?? [], probe)), pid])];
    if (pids.length > MAX_PIDS) throw new Error(`session.json의 pid가 ${MAX_PIDS}개를 넘습니다.`);
    return { ...base, pids };
  }, (d) => d?.pids?.includes(pid) && !d.endedAt);
}
function releasePid(file, pid, now) {
  try {
    updateSession(file, (cur) => {
      if (!cur) return { startedAt: now().toISOString(), mode: 'worker', pids: [], endedAt: now().toISOString() };
      const pids = (cur.pids ?? []).filter((p) => p !== pid);
      const next = { ...cur, pids };
      // 오퍼레이터의 pid가 없고 남은 워커도 없으면 이 기록은 끝난 것이다.
      if (pids.length === 0 && (cur.pid === undefined || cur.pid === null) && !cur.endedAt) next.endedAt = now().toISOString();
      return next;
    }, (d) => !d?.pids?.includes(pid));
  } catch { /* 기록 실패는 결과를 바꾸지 않는다 */ }
}

// ---- 워커 기록(결정 8-29): handoffs/h<N>/workers.jsonl에 워커 호출마다 start·end 한 줄씩 덧붙인다. 관제탑 상세 창이 읽는다. ----
// handoffs/ 아래라 오퍼레이터·코디네이터 훅이 쓰기를 막는다. 쓰기 실패는 워커 결과를 바꾸지 않는다.
export const workersFile = (run, handoff) => `${run}/handoffs/${handoff}/workers.jsonl`;
export function logWorker(run, handoff, entry, now) {
  try { appendFileSync(workersFile(run, handoff), `${JSON.stringify({ ...entry, time: now().toISOString() })}\n`); } catch { /* 기록 실패는 결과를 바꾸지 않는다 */ }
}

// ---- 워크트리 ----
function ensureWorktreeParents(run, handoff) {
  const runReal = realpathSync.native(run);
  const wt = `${run}/worktrees`;
  const root = `${wt}/${handoff}`;
  const check = () => {
    assertPlain(wt, `${runReal}/worktrees`, 'worktrees');
    assertPlain(root, `${runReal}/worktrees/${handoff}`, `worktrees/${handoff}`);
  };
  check();
  mkdirSync(root, { recursive: true });
  check();
}

// 대상 저장소의 공유 info/exclude는 건드리지 않는다. 워커별 파일을 만들어 GIT_CONFIG_* env로 core.excludesFile에 건다.
// 사용자의 실제 ignore(대상 저장소 info/exclude, core.excludesFile 또는 기본 전역 ignore)를 읽기 전용으로 앞에 붙인다.
// env의 core.excludesFile이 사용자 설정을 덮어쓰므로 이를 빼면 사용자가 무시하던 파일(secret.env 등)이 커밋된다. 우리 규칙은 뒤에 두어 부정 패턴(!)보다 이긴다.
const MAX_IGNORE_BYTES = 1024 * 1024;
function readCapped(file) {
  try {
    if (statSync(file).size > MAX_IGNORE_BYTES) return '';
    return readFileSync(file, 'utf8');
  } catch { return ''; }
}
function userIgnoreText(git, memo, env) {
  const parts = [];
  const tryGit = (args) => { try { return git(memo, args).trim(); } catch { return ''; } };
  const repoExclude = tryGit(['rev-parse', '--path-format=absolute', '--git-path', 'info/exclude']);
  if (repoExclude) parts.push(readCapped(repoExclude));
  let global = tryGit(['config', '--path', '--get', 'core.excludesFile']);
  if (!global) {
    const home = env.HOME || env.USERPROFILE;
    const xdg = env.XDG_CONFIG_HOME || (home ? `${home}/.config` : '');
    if (xdg) global = `${xdg}/git/ignore`;
  }
  if (global) parts.push(readCapped(global));
  return parts.join('\n');
}
function writeExcludeFile(file, userText) {
  writeFileSync(file, `${userText}${userText === '' || userText.endsWith('\n') ? '' : '\n'}${EXCLUDE.join('\n')}\n`);
}
function withExcludeEnv(base, file) {
  const n = /^\d{1,3}$/.test(base.GIT_CONFIG_COUNT ?? '') ? Number(base.GIT_CONFIG_COUNT) : 0;
  return { ...base, GIT_CONFIG_COUNT: String(n + 1), [`GIT_CONFIG_KEY_${n}`]: 'core.excludesFile', [`GIT_CONFIG_VALUE_${n}`]: file };
}
function verifyExcludes(gitW, worktree) {
  // 실제로 무시되는지 확인한다(인덱스에 있는 파일 여부와 무관하게 패턴만 본다).
  for (const probe of ['.claude/probe', 'CLAUDE.md', 'AGENTS.md', 'CLAUDE.local.md', '.mcp.json', '.harness/probe']) {
    try { gitW(worktree, ['check-ignore', '-q', '--no-index', '--', probe]); } catch { throw new Error(`git exclude가 ${probe}을(를) 무시하지 않습니다. 시작하지 않습니다.`); }
  }
}

// 워커가 바꾸면 안 되는 경로(어느 깊이든): .claude .harness .git .gitmodules .gitattributes 구성 요소, CLAUDE.md AGENTS.md CLAUDE.local.md .mcp.json 파일, 8.3 ~N 이름.
const DENY_SEGMENTS = new Set(['.claude', '.harness', '.git', '.gitmodules', '.gitattributes']);
const DENY_FILES = new Set(['claude.md', 'agents.md', 'claude.local.md', '.mcp.json']);
// 걸린 규칙 이름을 돌려준다(없으면 null). 경로 자체는 워커가 고른 문자열이라 실패 이유에 쓰지 않는다.
function forbiddenRule(path) {
  const segs = path.split(/[\\/]/).map((s) => s.split(':')[0].replace(/[.\s]+$/, '').toLowerCase());
  for (let i = 0; i < segs.length; i++) {
    const s = segs[i];
    if (DENY_SEGMENTS.has(s)) return s;
    if (/~\d/.test(s)) return '8.3 짧은 이름(~숫자)';
    if (i === segs.length - 1 && DENY_FILES.has(s)) return { 'claude.md': 'CLAUDE.md', 'agents.md': 'AGENTS.md', 'claude.local.md': 'CLAUDE.local.md', '.mcp.json': '.mcp.json' }[s];
  }
  return null;
}

// ---- 입력·결과 ----
// 워커 규칙의 기준은 harness/worker/AGENT.md 하나다. 이 이슈의 정보만 코드가 뒤에 붙인다.
export const WORKER_DOC = harnessUrl('worker/AGENT.md');
// 워커 스킬(이슈 하나 끝내기 점검표). 워커 모델은 Claude Code가 아닐 수 있어 스킬 도구 대신 규칙 뒤에 글로 붙인다.
export const WORKER_SKILL = harnessUrl('worker/skills/worker-issue/SKILL.md');
const dropFrontmatter = (t) => t.replace(/^---\r?\n[\s\S]*?\r?\n---\r?\n(?:\r?\n)?/, '');
export const workerDoc = () => `${readFileSync(WORKER_DOC, 'utf8').trimEnd()}\n\n${dropFrontmatter(readFileSync(WORKER_SKILL, 'utf8')).trimEnd()}`;
// 사용자 결정(결정 8-44): 이슈의 `## 사용자 결정` 댓글만 워커에게 넘긴다(loop가 옮긴 것. 오퍼레이터 세션은 이 머리의 댓글을 올릴 수 없다).
export const ownerDecisionsOf = (comments) => (Array.isArray(comments) ? comments : [])
  .map((c) => c?.body).filter((b) => typeof b === 'string' && b.startsWith(OWNER_DECISION_HEAD))
  .map((b) => b.slice(OWNER_DECISION_HEAD.length).trim()).filter(Boolean);

export function inputText({ issue, worktree, body, failures, decisions = [], ownerDecisions = [] }, doc = workerDoc()) {
  const parts = [
    doc.trimEnd(),
    '',
    `# 워커 입력 (이슈 #${issue})`,
    '',
    '## 이슈 번호',
    String(issue),
    '',
    '## 워크트리',
    worktree,
    '',
    '## 이슈 본문',
    body,
  ];
  if (ownerDecisions.length) parts.push('', '## 소유자 결정', '이 이슈의 소유자가 정한 것이다. 본문과 어긋나면 이 결정을 따른다.', ...ownerDecisions.flatMap((d) => ['', d]));
  for (const d of decisions) parts.push('', '## 앞서 한 질문', d.question, '', '## 오퍼레이터 결정', d.answer);
  if (failures.length) parts.push('', '## 이전 실패 이유', ...failures.map((f) => `- ${f}`));
  parts.push('');
  return parts.join('\n');
}

function checkResult({ worktree, issue, baseCommit, branchRef, git }) {
  const file = `${worktree}/.harness/worker-result.md`;
  let st;
  try { st = lstatSync(file); } catch { return '결과 파일(.harness/worker-result.md)이 없습니다.'; }
  if (!st.isFile() || st.size > MAX_RESULT_BYTES) return '결과 파일(.harness/worker-result.md)이 일반 파일이 아니거나 너무 큽니다.';
  const sections = {};
  let name = null;
  for (const line of readFileSync(file, 'utf8').split(/\r?\n/)) {
    const m = /^##\s+(.+?)\s*$/.exec(line);
    if (m) { name = m[1]; sections[name] = ''; } else if (name !== null) sections[name] += `${line}\n`;
  }
  const missing = RESULT_FIELDS.filter((f) => !sections[f]?.trim());
  if (missing.length) return `결과 파일에 칸이 없거나 비어 있습니다: ${missing.join(', ')}`;
  if (sections[RESULT_FIELDS[0]].trim().replace(/^#/, '') !== String(issue)) return `결과 파일의 이슈 번호가 이 이슈(${issue})와 다릅니다.`;
  const hash = sections[RESULT_FIELDS[3]].trim().split(/\s+/)[0];
  if (!/^[0-9a-f]{7,40}$/i.test(hash)) return '결과 파일의 커밋 해시 모양이 올바르지 않습니다.';
  let full;
  let fresh;
  try {
    full = git(worktree, ['rev-parse', '--verify', `${hash}^{commit}`]).trim();
    fresh = git(worktree, ['rev-list', `${baseCommit}..${branchRef}`]).split('\n').map((s) => s.trim()).filter(Boolean);
  } catch { return '결과 파일의 커밋 해시가 이 저장소의 커밋이 아닙니다.'; }
  // 이슈 브랜치(HEAD가 아님)에 기준 커밋 이후 새로 생긴 커밋이어야 한다.
  if (fresh.length === 0) return '이슈 브랜치에 기준 커밋 이후의 새 커밋이 없습니다.';
  if (!fresh.includes(full)) return '결과 파일의 커밋 해시가 이슈 브랜치의 새 커밋이 아닙니다(옛 커밋이거나 다른 브랜치의 커밋).';
  try {
    const rules = new Set();
    for (const tip of [full, branchRef]) {
      const out = git(worktree, ['diff', '--name-only', '--no-renames', '-z', baseCommit, tip]);
      for (const f of out.split('\0').filter(Boolean)) { const rule = forbiddenRule(f); if (rule) rules.add(rule); }
    }
    if (rules.size) return `금지 경로를 바꿨습니다(규칙: ${[...rules].join(', ')})`;
  } catch { return '변경 파일 목록을 확인하지 못했습니다.'; }
  return null;
}

// ---- 러너 실행 ----
function runRunner({ bin, args, cwd, env, prompt, timeoutMs, stallMs = 0, spawn, kill, onPid, observer, paused = () => false }) {
  return new Promise((done) => {
    let finished = false;
    let timedOut = false;
    let timer;
    let idle;
    let stalled = false;
    let child;
    const finish = (r) => { if (finished) return; finished = true; clearTimeout(timer); clearTimeout(idle); done(r); };
    // 출력이 stallMs 동안 없으면 멈춘 것으로 본다(Pi는 제공사 503을 출력 없이 계속 다시 시도한다, 2026-11-19 run-7).
    const armIdle = () => {
      if (!(stallMs > 0) || finished) return;
      clearTimeout(idle);
      idle = setTimeout(() => {
        // 워커가 오퍼레이터의 답을 기다리는 중이면(질문 파일이 있음) 출력이 없는 것이 정상이다: 다시 잰다(결정 8-39).
        if (paused()) { armIdle(); return; }
        stalled = true; killChild(); setTimeout(() => finish({ code: 1, stalled: true }), 2000).unref();
      }, stallMs);
    };
    const killChild = () => {
      if (process.platform === 'win32' && child.pid) { try { kill(child.pid); } catch { /* 이미 끝남 */ } }
      try { child.kill(process.platform === 'win32' ? undefined : 'SIGKILL'); } catch { /* 이미 끝남 */ }
    };
    try {
      // detached가 아니므로 러너가 띄운 프로세스는 러너의 자손이다(트리 종료가 닿는다).
      child = spawn(bin, args, { cwd, env, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
    } catch (e) { finish({ spawnError: e.message }); return; }
    child.stdout?.setEncoding?.('utf8');
    child.stdout?.on('data', (c) => { armIdle(); try { observer?.write(String(c)); } catch { /* 관찰 실패는 실행을 막지 않는다 */ } });
    child.stderr?.resume();
    child.on('error', (e) => { if (child.pid === undefined) finish({ spawnError: e.message }); });
    child.on('close', (code, signal) => finish({ code: code ?? (signal ? 1 : -1), timedOut, stalled }));
    armIdle();
    child.stdin.on('error', () => {});
    child.stdin.end(prompt);
    try { onPid(child.pid, killChild); } catch (e) { killChild(); finish({ spawnError: ONE_LINE(e.message) }); return; }
    if (timeoutMs > 0) {
      timer = setTimeout(() => {
        timedOut = true;
        killChild();
        setTimeout(() => finish({ code: 1, timedOut: true }), 2000).unref();
      }, timeoutMs);
    }
  });
}

export async function main(argv, env = process.env, deps = {}) {
  const write = deps.write ?? ((line) => console.log(line));
  const writeErr = deps.writeErr ?? ((line) => console.error(line));
  let logEnd = null; // 워커 기록에 start를 쓴 뒤에만: 실패로 끝나도 end 한 줄을 남긴다
  const fail = (reason) => {
    if (undo) { try { undo(); } catch { /* 지우지 못해도 오류 보고는 한다 */ } undo = null; }
    if (logEnd) { logEnd({ status: '실패' }); logEnd = null; }
    writeErr(`오류: ${ONE_LINE(reason)}`);
    return 2;
  };
  const now = deps.now ?? (() => new Date());
  const spawn = deps.spawn ?? nodeSpawn;
  const git = deps.git ?? ((cwd, args, genv) => execFileSync('git', ['-C', cwd, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], env: genv ?? process.env }));
  let undo = null; // 이번 호출이 만든 워크트리·브랜치를 지우는 함수(실패 때 쓴다)
  let agyHome = null; // agy 워커의 가짜 홈(끝나면 지운다)
  let slot = null; // 동시 실행 한도의 자리(worker-slots.mjs). 끝나면 놓고, 돌던 동안의 자원 사용을 학습 기록에 남긴다
  let sampler = null;
  let slotRun = null;
  let samplerTimer = null;
  try {
    const { handoff, issue, model: requested, base: baseArg, answer: resume } = parseArgs(argv);
    let base = baseArg;
    const run = fwd(resolvePath(env.HARNESS_RUN_DIR || process.cwd()));
    const configFile = `${run}/harness.json`;
    if (!existsSync(configFile)) return fail(`실행 폴더에 harness.json이 없습니다: ${run}`);
    const config = JSON.parse(readFileSync(configFile, 'utf8'));
    const harnessDir = fwd(config.harnessDir);
    const cfg = loadOperatorConfig(`${harnessDir}/operator/operator.config.json`, { run });
    if (!existsSync(`${run}/handoffs/${handoff}`)) return fail(`하달 ${handoff} 폴더가 없습니다.`);
    const stopped = 3;
    if (isStopped(run, handoff)) return stopped;

    // 동시 실행 한도: 자동(기본)이거나 사용자가 정한 값. 한도에 닿으면 실패하지 않고 자리가 날 때까지 기다린다. deps.slots: null이면 쓰지 않음(시험), 객체면 덮어쓰기.
    if (deps.slots !== null) {
      slot = await acquireSlot({
        run, isStopped: () => isStopped(run, handoff), limit: (running) => currentLimit(run, running),
        onWait: ({ ahead, limit }) => writeErr(`대기: 워커 한도(${limit}개)에 닿아 자리가 날 때까지 기다립니다(앞 ${ahead}개).`),
        ...(deps.slots ?? {}),
      });
      if (!slot) return stopped;
      slotRun = run;
      sampler = createSampler({ runningAtStart: slot.running, runningNow: () => claimCount(run) });
      samplerTimer = setInterval(() => { try { sampler.tick(); } catch { /* 잴 수 없으면 학습만 건너뛴다 */ } }, deps.slots?.sampleMs ?? 5000);
      samplerTimer.unref?.();
    }

    const memo = fwd(config.targetProject);
    const names = handoffNames(handoff, issue, run);
    const sessionFile = names.sessionFile;
    readSessionFile(sessionFile); // 망가진 기록이면 pid를 남길 수 없으므로 시작하지 않는다
    const mainHash = () => git(memo, ['rev-parse', '--verify', 'refs/heads/main']).trim();
    let mainBefore;
    try { mainBefore = mainHash(); } catch { return fail(`대상 프로젝트의 main 브랜치를 읽을 수 없습니다: ${memo}`); }
    // 이어 하기(--answer yes): 질문 기록과 오퍼레이터의 답이 있어야 한다. 시작점·모델은 질문 기록을 따른다.
    const recordFile = questionRecordFile(run, handoff, issue);
    let record = null;
    // 앞선 질문과 오퍼레이터 결정 쌍(차례대로). 워커는 매번 새 맥락이라 앞 결정을 모두 다시 넘긴다.
    let decisions = [];
    const aFile = answerFile(config.issuesClone, handoff, issue);
    if (resume) {
      record = readQuestionRecord(recordFile, issue);
      if (!record) return fail(`이슈 #${issue}의 질문 기록이 없습니다. --answer yes는 워커가 물은 이슈(종료 코드 ${QUESTION_EXIT})에만 씁니다.`);
      if (record.requestedModel !== requested) return fail(`이어 하기는 처음 부른 모델(${record.requestedModel})로 부릅니다. --model ${record.requestedModel}`);
      let ast;
      try { ast = lstatSync(aFile); } catch { return fail(`오퍼레이터 결정 파일이 없습니다: ${aFile}`); }
      if (!ast.isFile() || ast.size > MAX_ANSWER_BYTES) return fail(`오퍼레이터 결정 파일이 일반 파일이 아니거나 너무 큽니다: ${aFile}`);
      const text = readFileSync(aFile, 'utf8').trim();
      if (!text) return fail(`오퍼레이터 결정 파일이 비어 있습니다: ${aFile}`);
      const earlier = Array.isArray(record.decisions) ? record.decisions.filter((d) => typeof d?.question === 'string' && typeof d?.answer === 'string') : [];
      decisions = [...earlier, { question: record.question ?? '(기록 없음)', answer: text }];
      base = record.base;
    }
    let baseCommit;
    if (record) baseCommit = record.baseCommit;
    else { try { baseCommit = git(memo, ['rev-parse', '--verify', `${base}^{commit}`]).trim(); } catch { return fail(`기준 브랜치 ${base}를 찾을 수 없습니다.`); } }

    // 이슈 본문은 신뢰하지 않는 데이터다: 파일로만 쓰고 명령줄·설정에 넣지 않는다.
    let issueView = null;
    const view = (n) => (issueView ??= JSON.parse(defaultExec(env)('gh', ['issue', 'view', String(n), '--repo', config.designatedRepo, '--json', 'body,comments'])));
    const fetchBody = deps.fetchIssueBody ?? (async (n) => view(n).body);
    const body = await fetchBody(issue);
    const fetchComments = deps.fetchIssueComments ?? (deps.fetchIssueBody ? async () => [] : async (n) => view(n).comments);
    const ownerDecisions = ownerDecisionsOf(await fetchComments(issue));
    if (Buffer.byteLength(ownerDecisions.join('\n')) > MAX_BODY_BYTES) return fail(`이슈 #${issue}의 사용자 결정 댓글이 너무 큽니다.`);
    if (typeof body !== 'string' || Buffer.byteLength(body) > MAX_BODY_BYTES) return fail(`이슈 #${issue}의 본문을 가져오지 못했거나 너무 큽니다.`);

    // 모델 선택(대체 표 순환). 공개 가능 표시(`공개 가능: 예`)는 publicOnly 모델(muse)로 대체할 때만 본다. 본문을 읽은 뒤에 고른다.
    const installed = deps.available ?? defaultAvailable(env, cfg, { run, harnessDir });
    // 저장소가 agy 설정 폴더를 갖고 있으면 agy로 띄우지 않는다(계획의 결정 2): 대체 표의 다음 모델로 넘긴다.
    const repoAgyDirs = git(memo, ['ls-tree', '--name-only', baseCommit, '--', ...AGY_DIRS]).split('\n').map((x) => x.trim()).filter(Boolean);
    // 진짜 agy(설정의 명령이 agy)는 이 컴퓨터에서 확인한 버전일 때만 띄운다(결정 3). 시험용 가짜 러너는 보지 않는다.
    const realAgy = (m) => cliOf(cfg, m) === 'agy' && cfg.runners[m]?.command?.[0] === 'agy';
    let agyNo;
    const agyBlocked = () => (agyNo === undefined ? (agyNo = agyRefusal(run, { ...process.env, ...env })) : agyNo);
    const availableFn = (m) => !(repoAgyDirs.length && cliOf(cfg, m) === 'agy') && installed(m) && !(realAgy(m) && agyBlocked() !== null);
    const why = deps.available ? undefined : (m) => missingSecrets(cfg, m, { env, run, harnessDir });
    let chosen;
    try {
      chosen = resolveModel(requested, cfg, availableFn, { publicOk: publicOkOf(body), why });
      if (chosen.replacedFrom && repoAgyDirs.length && cliOf(cfg, requested) === 'agy') chosen.reason = `대상 저장소에 ${repoAgyDirs.join(', ')} 폴더가 있어 agy로 띄우지 않습니다`;
      else if (chosen.replacedFrom && realAgy(requested) && agyNo) chosen.reason = agyNo;
    } catch (e) {
      if (!(e instanceof ModelBlockedError)) throw e;
      // 쓸 모델이 공개 가능 표시 때문에 남지 않았다: 설정 오류가 아니라 이 이슈의 막힘이다. 워크트리를 만들지 않는다.
      write(JSON.stringify({ handoff, issue, requestedModel: requested, model: null, status: '막힘', attempts: 0, failures: [ONE_LINE(e.message)], mainBefore, mainAfter: mainBefore, commit: null }));
      // 워크트리도 러너도 없었으므로 end만 남긴다(관제탑은 start가 있는 이슈만 워커로 센다).
      logWorker(run, handoff, { event: 'end', issue, status: '막힘', attempts: 0, model: null }, now);
      return 1;
    }
    // 워크트리 만들기 전에 러너 명령·설정·exclude 파일을 모두 검증해 만든다(검증 실패로 워크트리를 남기지 않는다).
    const worktree = names.worktree;
    const harnessFolder = `${worktree}/.harness`;
    const promptFile = `${harnessFolder}/worker-input.md`;
    const resultFile = `${harnessFolder}/worker-result.md`;
    const logFile = `${harnessFolder}/runner.log`;
    const difficulty = difficultyOf(body); // 이슈 본문의 `난이도:`(라우팅이 정함). 러너가 tiers를 두면 그 모델로 띄운다
    const excludeFile = `${run}/handoffs/${handoff}/worker-${issue}.exclude`;
    const askFile = `${harnessFolder}/${ASKING_REL.slice('.harness/'.length)}`;
    const answerPrefix = `${fwd(config.issuesClone)}/.drafts/answer-${issue}-${handoff}-q`;
    const askEnv = {
      HARNESS_ASK_FILE: askFile, HARNESS_ANSWER_PREFIX: answerPrefix, HARNESS_WORKER_ISSUE: String(issue),
      ...(/^\d+$/.test(env.HARNESS_ASK_WAIT_MS ?? '') ? { HARNESS_ASK_WAIT_MS: env.HARNESS_ASK_WAIT_MS } : {}),
    };
    let liveAsked = 0;
    try { mkdirSync(`${fwd(config.issuesClone)}/.drafts`, { recursive: true }); } catch { /* 클론이 없으면 답을 받지 못하고 확장이 질문 파일 경로로 넘어간다 */ }
    // 모델 하나의 실행 준비. 러너가 멈추면(출력 없음) 대체 모델로 다시 준비한다.
    const prepare = (ch) => {
      const { model } = ch;
      const cli = cliOf(cfg, model);
      const runnerCfg = cfg.runners[model];
      const sandbox = SANDBOX_BY_CLI[cli];
      // 하네스 훅은 Claude Code(cli claude)에서만 건다. 모델이 claude여도 Pi로 띄우면 훅이 없다(이슈 #26): 분기는 모델이 아니라 CLI로 한다.
      if (cli !== 'claude' && !sandbox) throw new ConfigError(`${model}(${cli})의 샌드박스 옵션을 확인하지 못해 실행하지 않습니다.`);

      const { bin: cfgBin, args: cfgArgs, modelId: chosenModelId } = runnerCommand(model, { worktree, promptFile, logFile, difficulty }, cfg);
      let bin = cfgBin;
      let args = [...cfgArgs];
      // 설정의 명령이 CLI 이름 그대로(pi, agy, claude)이면 이 컴퓨터의 실제 실행 파일로 푼다(HARNESS_<이름>_BIN, PATH, Windows의 npm 셔틀). 시험용 가짜 러너는 그대로 쓴다.
      const named = cli !== null && cfgBin === cli;
      if (named && !(cli === 'claude' && env.HARNESS_CLAUDE_BIN)) {
        const l = launcher(cli, { ...process.env, ...env });
        if (l) { bin = l.bin; args = [...l.args, ...args]; }
      }
      const childEnv = withExcludeEnv(workerEnv({ ...process.env, ...env }), excludeFile);
      // 묻기 통로(pi-ask.js가 읽는다). workerEnv는 HARNESS_*를 넘기지 않으므로 여기서 정해 준다.
      Object.assign(childEnv, askEnv);
      const secrets = secretsFor(cfg, model, { env, run, harnessDir });
      if (secrets === null) throw new ConfigError(`${model}에 필요한 비밀값(${(runnerCfg.secretEnv ?? []).join(', ')})이 없습니다. 환경 변수나 실행 폴더의 .env에 넣으세요.`);
      Object.assign(childEnv, secrets);
      if (cli === 'claude') {
        const settings = sessionSettings({ mode: 'worker', handoff, run, harnessDir, issue, worktree });
        const settingsFile = `${run}/handoffs/${handoff}/settings-worker-${issue}.json`;
        writeFileSync(settingsFile, JSON.stringify(settings, null, 2));
        const configured = env.HARNESS_CLAUDE_BIN;
        if (configured) {
          const script = /\.(mjs|js)$/i.test(configured);
          bin = script ? process.execPath : configured;
          args = script ? [configured, ...args] : args;
        }
        // 끝에만 출력하는 설정(옛 --output-format json)은 멈춤 판정에 죽는다. claude -p의 stream-json은 --verbose가 있어야 뜬다.
        args = asStreamJson(args);
        if (!args.includes('--verbose')) args.push('--verbose');
        // 워크트리의 프로젝트·로컬 설정은 믿지 않는다: 명시한 설정 파일과 사용자 설정만 쓴다.
        args.push('--settings', settingsFile,'--setting-sources', 'user', '--allowedTools', TOOLS, '--strict-mcp-config', '--no-session-persistence');
        Object.assign(childEnv, settings.env);
      } else {
        args.push(...sandbox(worktree));
        if (cli === 'pi') {
          args.push('--tools', 'read,bash,edit,write,grep,find,ls,ask_operator', '-e', PI_ASK_EXT);
          childEnv.HARNESS_PI_GUARD = JSON.stringify([process.execPath, fwd(harnessPath('guard.mjs')), '--config', `${run}/harness.json`, '--role', 'worker', '--handoff', handoff, '--issue', String(issue), '--worktree', worktree]);
        }
        // agy의 가짜 홈·실행 설정·--print는 워크트리가 생긴 뒤 시도마다 붙인다(아래 agyLaunch).
        Object.assign(childEnv, { GIT_AUTHOR_NAME: 'terrarium-worker', GIT_AUTHOR_EMAIL: 'worker@localhost', GIT_COMMITTER_NAME: 'terrarium-worker', GIT_COMMITTER_EMAIL: 'worker@localhost' });
      }
      const prompt = cli === 'agy' ? '' : `${promptFile} 파일을 읽고 그 지시대로 작업하세요.\n`;
      return { chosen: ch, model, cli, runnerCfg, bin, args, childEnv, chosenModelId, prompt };
    };
    let P = prepare(chosen);
    // agy 워커 한 번의 실행: 가짜 홈을 새로 만들고(질문 횟수도 새로) 인자와 환경 변수를 정한다.
    const agyLaunch = () => {
      const gitPath = (flag) => fwd(git(worktree, ['rev-parse', '--path-format=absolute', flag], P.childEnv).trim());
      agyHome = `${run}/handoffs/${handoff}/agy-home-${issue}`;
      const made = buildAgyHome({
        home: agyHome, worktree, gitCommonDir: gitPath('--git-common-dir'), gitDir: gitPath('--git-dir'), branch: names.issueBranch,
        harnessDir: fwd(harnessPath('.')), answersDir: `${fwd(config.issuesClone)}/.drafts`, excludeFile, askEnv,
      });
      return {
        args: [...asStreamJson(P.args), '--settings', made.settingsFile, '--print', `${promptFile} 파일을 읽고 그 지시대로 작업하세요.`],
        env: { ...P.childEnv, ...made.env },
        guard: () => made.guardFiles.map((f) => { try { return createHash('sha256').update(readFileSync(f)).digest('hex'); } catch { return '없음'; } }).join(),
      };
    };
    writeExcludeFile(excludeFile, userIgnoreText(git, memo, { ...process.env, ...env }));
    const gitW = (cwd, args) => git(cwd, args, P.childEnv);

    if (resume) {
      // 이어 하기: 질문 때 남긴 워크트리·브랜치를 그대로 쓴다. 실패해도 지우지 않는다(undo 없음).
      if (!git(memo, ['branch', '--list', names.issueBranch]).trim()) return fail(`이어 할 브랜치 ${names.issueBranch}가 없습니다.`);
      try { if (!lstatSync(worktree).isDirectory()) return fail(`이어 할 워크트리가 폴더가 아닙니다: ${worktree}`); } catch { return fail(`이어 할 워크트리가 없습니다: ${worktree}`); }
      if (isStopped(run, handoff)) return stopped;
    } else {
      if (git(memo, ['branch', '--list', names.issueBranch]).trim()) return fail(`브랜치 ${names.issueBranch}가 이미 있습니다.`);
      ensureWorktreeParents(run, handoff);
      try { lstatSync(worktree); return fail(`워크트리가 이미 있습니다: ${worktree}`); } catch (e) { if (e.code !== 'ENOENT') throw e; }
      if (isStopped(run, handoff)) return stopped;
      git(memo, ['worktree', 'add', '-b', names.issueBranch, '--', worktree, baseCommit]);
      undo = () => {
        try { git(memo, ['worktree', 'remove', '--force', worktree]); } catch { /* 아래에서 폴더를 직접 지운다 */ }
        try { assertPlain(worktree, `${realpathSync.native(run)}/worktrees/${handoff}/issue-${issue}`, 'worktree'); rmSync(worktree, { recursive: true, force: true }); } catch { /* 링크면 건드리지 않는다 */ }
        try { git(memo, ['worktree', 'prune']); } catch { /* 무시 */ }
        git(memo, ['branch', '-D', names.issueBranch]);
      };
    }
    assertPlain(worktree, `${realpathSync.native(run)}/worktrees/${handoff}/issue-${issue}`, `worktrees/${handoff}/issue-${issue}`);
    verifyExcludes(gitW, worktree);
    mkdirSync(harnessFolder, { recursive: true });
    if (lstatSync(harnessFolder).isSymbolicLink()) return fail('.harness가 링크입니다.');

    const attemptsMax = cfg.workerRetries + 1;
    const failures = [];
    let attempts = 0;
    let ok = false;
    // 지정 모델(requestedModel)과 실제 모델(actualModel): 실제 모델은 러너 출력에서 읽은 값이다(없으면 null = 확인하지 못함). 요청한 값을 옮겨 적지 않는다.
    let observed = { model: null, trace: null };
    const result = (extra) => ({
      handoff, issue, model: P.model, requestedModel: requested,
      ...(P.chosen.replacedFrom ? { replacedFrom: P.chosen.replacedFrom, replacedReason: P.chosen.reason, ...(P.chosen.skipped ? { skipped: P.chosen.skipped } : {}) } : {}),
      modelId: P.chosenModelId ?? P.runnerCfg.modelId ?? null, ...(P.runnerCfg.tiers ? { difficulty: difficulty ?? '모름(기본 모델)' } : {}), via: P.runnerCfg.via ?? 'direct', cli: P.cli,
      ...(P.runnerCfg.temporary ? { temporary: P.runnerCfg.temporary } : {}),
      isolation: ISOLATION[P.cli] ?? null,
      worktree: `worktrees/${handoff}/issue-${issue}`, liveQuestions: liveAsked, ...extra,
    });
    const snapshot = () => protectedSnapshot({ run, harnessDir, memo, git });
    const guardBefore = snapshot();
    const stalledModels = new Set();
    let targetChanged = false;
    let breach = null;
    // 러너를 띄우기 직전에 start 한 줄. base·baseCommit은 반영 순서 검사(결정 8-31)가 쓴다.
    // mainBefore·replacedReason은 결과 보고서 초안(result-draft)이 사실 칸을 채울 때 읽는다(결정 8-42).
    logWorker(run, handoff, { event: 'start', issue, requestedModel: requested, model: P.model, base, baseCommit, mainBefore, ...(P.chosen.replacedFrom ? { replacedFrom: P.chosen.replacedFrom, replacedReason: P.chosen.reason } : {}) }, now);
    logEnd = (extra) => logWorker(run, handoff, { event: 'end', issue, attempts, model: P.model, ...extra }, now);
    let asked = null; // 워커가 물었으면 { text }. 질문은 실패가 아니다: 시도를 더 쓰지 않고 멈춘다.
    while (attempts < attemptsMax && !ok && breach === null && asked === null) {
      if (isStopped(run, handoff)) return stopped;
      attempts++;
      rmSync(resultFile, { force: true });
      rmSync(`${worktree}/${QUESTION_REL}`, { force: true }); // 앞 시도·앞 질문의 파일은 이번 시도의 질문이 아니다
      rmSync(askFile, { force: true });
      writeFileSync(promptFile, inputText({ issue, worktree, body, failures, decisions, ownerDecisions }));
      let launch = { args: P.args, env: P.childEnv, guard: null };
      if (P.cli === 'agy') {
        // 앞 시도나 앞 질문 때 심긴 설정 폴더가 있으면 띄우지 않는다: agy는 그 안의 훅을 샌드박스 밖에서 실행할 수 있다.
        const planted = agyDirsIn(worktree);
        if (planted.length) { breach = planted; failures.push(ONE_LINE(`시도 ${attempts} 실패: 워크트리에 ${planted.join(', ')} 폴더가 있어 agy를 띄우지 않았습니다. 다시 시도하지 않습니다.`)); break; }
        // 시도 사이에 agy가 스스로 올라갈 수 있다: 띄우기 직전에 다시 본다.
        const stale = realAgy(P.model) ? agyRefusal(run, { ...process.env, ...env }) : null;
        if (stale) { failures.push(ONE_LINE(`시도 ${attempts} 실패: ${stale}`)); break; }
        launch = agyLaunch();
      }
      const guardHash = launch.guard?.();
      let pid;
      let onSignal = null;
      let r;
      const observer = createObserver(P.cli);
      // 살아 있는 질문(결정 8-39): 확장이 질문 파일을 쓰면 오퍼레이터에게 알리고(onAsk, 분리 실행이면 대기 기록에 남는다), 지워지면 끝을 알린다.
      let announced = null;
      const notify = (fn, arg) => { try { fn?.(arg); } catch { /* 알림 실패는 워커를 막지 않는다 */ } };
      const watchAsk = () => {
        const a = readAsking(askFile);
        if (a && a.id !== announced) {
          announced = a.id;
          liveAsked++;
          notify(deps.onAsk, { id: a.id, kind: a.kind, issue, question: `worktrees/${handoff}/issue-${issue}/${ASKING_REL}`, answer: `${answerPrefix}${a.id}.md` });
        } else if (!a && announced !== null) { announced = null; notify(deps.onAnswered); }
      };
      const watcher = setInterval(watchAsk, deps.askPollMs ?? 500);
      try {
        r = await runRunner({
          paused: () => existsSync(askFile),
          bin: P.bin, args: launch.args, cwd: worktree, env: launch.env, prompt: P.prompt, spawn, observer, kill: deps.killTree ?? killTree,
          timeoutMs: deps.timeoutMs ?? DEFAULT_TIMEOUT_MS, stallMs: deps.stallMs ?? DEFAULT_STALL_MS,
          onPid: (p, killChild) => {
            if (p === undefined) return;
            pid = p;
            // 이 프로세스가 신호로 끝나도 러너를 죽이고 pid 기록을 지운다.
            onSignal = () => { killChild(); releasePid(sessionFile, p, now); process.exit(130); };
            process.once('SIGINT', onSignal);
            process.once('SIGTERM', onSignal);
            registerPid(sessionFile, p, now, deps.probe);
            // stop-operator가 방금 표시를 썼다면(시작 틈) 새 pid가 기록된 지금 스스로 종료한다.
            if (isStopped(run, handoff)) killChild();
          },
        });
      } finally {
        clearInterval(watcher);
        rmSync(askFile, { force: true });
        if (announced !== null) notify(deps.onAnswered); // 러너가 답을 받기 전에 끝났다: 대기 기록의 질문을 지운다
        if (onSignal) { process.removeListener('SIGINT', onSignal); process.removeListener('SIGTERM', onSignal); }
        if (pid !== undefined) releasePid(sessionFile, pid, now);
      }
      if (r.spawnError !== undefined) return fail(`러너를 시작할 수 없습니다: ${r.spawnError}. HARNESS_CLAUDE_BIN(.exe 또는 .js/.mjs)이나 runners 설정을 확인하세요.`);
      if (isStopped(run, handoff)) return stopped;
      let logText = '';
      if (P.cli === 'agy') { try { logText = readCapped(logFile); } catch { /* 로그가 없으면 모델을 읽지 못한 것이다 */ } }
      const o = observer.finish({ logText });
      observed = { model: o.model, trace: o.trace };
      let reason = null;
      const allChanged = protectedChanges(guardBefore, snapshot());
      // 사용자가 하달 중에 자기 저장소에서 일하는 것은 정상이다: 본 폴더 변화는 실패가 아니라 경고로 남긴다(fable 조언 2).
      if (allChanged.includes(TARGET_STATUS)) targetChanged = true;
      const changed = allChanged.filter((c) => c !== TARGET_STATUS);
      if (P.cli === 'agy') {
        // 설정 폴더가 생겼거나(남아 있거나 커밋에 들어갔거나) 안전장치 파일이 바뀌면 위반이다.
        let committed = [];
        try { committed = git(worktree, ['log', '--name-only', '--pretty=format:', `${baseCommit}..refs/heads/${names.issueBranch}`], P.childEnv).split('\n').flatMap((f) => f.trim().toLowerCase().split('/')).filter((s) => AGY_DIRS.includes(s)); } catch { /* 커밋 검사는 checkResult도 한다 */ }
        changed.push(...new Set([...agyDirsIn(worktree), ...committed]));
        if (launch.guard() !== guardHash) changed.push('agy 안전장치 파일');
        removeEmptyAgyDirs(worktree);
      }
      if (changed.length) { breach = changed; reason = `작업 폴더 밖의 보호 대상이 바뀌었습니다(${changed.slice(0, 5).join(', ')}${changed.length > 5 ? ` 외 ${changed.length - 5}개` : ''}). 다시 시도하지 않습니다.`; }
      else if (r.stalled) reason = `러너가 ${Math.round((deps.stallMs ?? DEFAULT_STALL_MS) / 60000)}분 동안 아무것도 출력하지 않아 종료했습니다(제공사 혼잡·응답 없음일 수 있음, 모델 ${P.model}).`;
      else if (o.model !== null && !modelMatches(P.model, o.model)) reason = `실제 모델(${ONE_LINE(o.model)})이 지정한 모델(${P.model})과 다릅니다.`;
      else if (r.timedOut) reason = '시간 초과로 러너를 종료했습니다.';
      else if (r.code !== 0) reason = `러너가 종료 코드 ${r.code}로 끝났습니다.`;
      else {
        // 질문 파일이 있으면 결과 파일보다 먼저 본다(둘 다 있으면 질문이 이긴다: 고른 결과를 받아들이지 않는다).
        const q = readQuestion(worktree, issue);
        if (q?.text) asked = q;
        else if (q) reason = q.reason;
        else reason = checkResult({ worktree, issue, baseCommit, branchRef: `refs/heads/${names.issueBranch}`, git: (cwd, a) => git(cwd, a, { ...P.childEnv, GIT_NO_REPLACE_OBJECTS: '1' }) });
      }
      if (reason !== null && o.denied?.length) reason = `${reason} agy가 권한이 없는 도구를 거부했습니다(${ONE_LINE(o.denied.join(', ')).slice(0, 80)}). 안전장치 훅이 답하지 못했을 수 있습니다.`;
      // 러너가 제공사 오류를 내고 끝났으면(예: Google 503을 다시 시도하다 포기, run-8) 그 오류를 이유에 붙인다.
      const providerError = reason !== null && !r.stalled && o.error ? ONE_LINE(o.error).slice(0, 160) : null;
      if (providerError) reason = `${reason} 제공사 오류: ${providerError}`;
      if (asked) break;
      if (reason === null) ok = true;
      else failures.push(ONE_LINE(`시도 ${attempts} 실패: ${reason}`));
      // 멈추거나 제공사 오류로 실패한 모델은 이번 호출에서 다시 쓰지 않고 대체 표의 다음 모델로 넘긴다. 남은 모델이 없으면 같은 모델로 다시 시도한다.
      if ((r.stalled || providerError) && breach === null) {
        stalledModels.add(P.model);
        try {
          const next = resolveModel(requested, cfg, (m) => !stalledModels.has(m) && availableFn(m), { publicOk: publicOkOf(body), why });
          if (next.model !== P.model) P = prepare({ ...next, replacedFrom: requested, reason: `${[...stalledModels].join(', ')} 응답 없음·제공사 오류` });
        } catch (e) { if (!(e instanceof ModelBlockedError) && !(e instanceof ConfigError)) throw e; }
      }
    }
    let mainAfter = null;
    try { mainAfter = mainHash(); } catch { /* 기록하지 못한 값은 null */ }
    // 쓴 답은 지운다: 다음 질문에 옛 답이 그대로 쓰이지 않게(결정은 질문 기록의 decisions에 남는다).
    if (resume) rmSync(aFile, { force: true });
    if (asked) {
      const round = (record?.rounds ?? 0) + 1;
      if (round <= MAX_QUESTIONS) {
        // 질문 기록은 handoffs/ 아래(오퍼레이터·코디네이터가 쓰지 못하는 곳)에 둔다. 질문 본문은 출력하지 않고 경로만 낸다.
        writeFileSync(recordFile, JSON.stringify({ issue, requestedModel: requested, base, baseCommit, rounds: round, question: asked.text.slice(0, MAX_QUESTION_BYTES), decisions, at: now().toISOString() }, null, 2));
        write(JSON.stringify(result({ status: '결정필요', attempts, failures, question: `worktrees/${handoff}/issue-${issue}/${QUESTION_REL}`, round, mainBefore, mainAfter, commit: null, actualModel: observed.model })));
        logEnd({ status: '결정필요', actualModel: observed.model, mainAfter });
        logEnd = null;
        return QUESTION_EXIT;
      }
      failures.push(ONE_LINE(`시도 ${attempts}: 질문 한도(${MAX_QUESTIONS}번)를 넘어 더 묻지 않습니다. 이슈의 목표·기준을 고쳐 새 하달로 다시 시켜야 합니다.`));
    }
    rmSync(recordFile, { force: true }); // 끝났거나 막혔으면 이어 할 질문이 없다
    let commit = null;
    if (ok) { try { commit = git(memo, ['rev-parse', '--verify', `refs/heads/${names.issueBranch}`]).trim(); } catch { /* 기록하지 못한 값은 null */ } }
    write(JSON.stringify(result({ status: ok ? '완료' : '막힘', attempts, failures, mainBefore, mainAfter, commit, actualModel: observed.model, modelTrace: observed.trace, ...(breach ? { outsideChanges: breach } : {}), ...(targetChanged ? { targetProjectChanged: true } : {}) })));
    logEnd({ status: ok ? '완료' : '막힘', actualModel: observed.model, mainAfter });
    logEnd = null;
    return ok ? 0 : 1;
  } catch (e) {
    if (e instanceof UsageError) return fail(`인자 오류: ${e.message}`);
    if (e instanceof ConfigError) return fail(`설정 오류: ${e.message}`);
    return fail(e?.message ?? String(e));
  } finally {
    if (samplerTimer) clearInterval(samplerTimer);
    if (sampler) { try { const s = sampler.stop(); if (s) recordSample(slotRun, s); } catch { /* 학습 기록 실패는 결과를 바꾸지 않는다 */ } }
    if (slot) slot.release();
    // 가짜 홈에는 agy의 대화 기록과 질문 상태만 있다. 남기지 않는다.
    if (agyHome) { try { rmSync(agyHome, { recursive: true, force: true, maxRetries: 3 }); } catch { /* 잠긴 파일은 다음 실행이 덮어쓴다 */ } }
  }
}


// ---- 워커 환경 변수와 작업 폴더 밖 보호 파일 (A3, ADR 0009의 위험) ----
// 워커에 넘기는 환경 변수의 허용 목록은 worker-env.mjs에 있다(agy 확인 명령도 같은 것을 쓴다). 여기서는 옛 이름으로도 내보낸다.
export { workerEnv };

// 워커 실행 전후로 작업 폴더 밖의 보호 대상을 비교한다. 막지는 못하지만, 바뀌면 그 하달을 실패로 끝낸다(다시 시도하지 않는다).
// 대상: 실행 폴더의 설정·비밀값·역할 문서, 하네스 폴더 전체(훅·스크립트), 대상 프로젝트 본 폴더의 커밋 안 된 변경.
const RUN_FILES = ['harness.json', 'operator.local.json', 'models.local.json', VERIFIED_FILE, '.env', 'CLAUDE.md', '.claude', 'advice-log.jsonl', 'handoffs/no-report.json'];
export const TARGET_STATUS = '대상 프로젝트 본 폴더(git status)';
function hashTree(path, out, label, depth = 0) {
  let st;
  try { st = lstatSync(path); } catch { out.set(label, '없음'); return; }
  if (st.isSymbolicLink()) { out.set(label, `링크`); return; }
  if (st.isDirectory()) {
    if (depth > 8) return;
    for (const name of readdirSync(path).sort()) {
      if (name === '.git' || name === 'node_modules') continue;
      hashTree(`${path}/${name}`, out, `${label}/${name}`, depth + 1);
    }
    return;
  }
  out.set(label, createHash('sha256').update(readFileSync(path)).digest('hex'));
}
export function protectedSnapshot({ run, harnessDir, memo, git }) {
  const out = new Map();
  for (const f of RUN_FILES) hashTree(`${run}/${f}`, out, `실행 폴더/${f}`);
  if (harnessDir) hashTree(harnessDir, out, '하네스');
  try { out.set(TARGET_STATUS, git(memo, ['status', '--porcelain=v1', '--untracked-files=all']).trim()); } catch { out.set(TARGET_STATUS, '읽지 못함'); }
  return out;
}
export function protectedChanges(before, after) {
  const names = new Set([...before.keys(), ...after.keys()]);
  return [...names].filter((k) => before.get(k) !== after.get(k)).sort();
}

