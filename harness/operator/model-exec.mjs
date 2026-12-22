// 워커·리뷰어 실행의 공통 모듈(ADR 0004). 모델 값(claude, gemini, muse, opencode)마다 "어떤 CLI로 어떻게 부르는가"를 한 곳에 둔다.
// - 실행 경로는 operator.config.json의 runners.<모델>에 있다: command(기본 명령), cli(pi | agy | claude), via(pi | direct), modelId, temporary.
//   기본 설정: claude는 Claude Code(cli:"claude", via:"direct", ADR 0015), gemini·muse·opencode는 Pi(ADR 0009). 관찰기(observer)는 cli별로 있다.
// - claude CLI로 띄우면 하네스 훅이 걸린다. agy 직접 호출과 Pi 경유 claude는 설정으로 쓸 수 있다.
import { existsSync, readFileSync } from 'node:fs';
import { delimiter, dirname, isAbsolute, resolve as resolvePath } from 'node:path';
import { spawn as nodeSpawn } from 'node:child_process';
import { killTree } from './kill-tree.mjs';

export const WORKER_TYPES = ['claude', 'gemini', 'muse', 'opencode'];
export const CLIS = ['pi', 'agy', 'claude'];

const MAX_OUT = 4 * 1024 * 1024;
const MAX_ERR = 64 * 1024;

// ---- 실행 파일 찾기 ----
// 셸 없이 띄우므로 Windows의 npm 셔틀(.cmd)은 직접 실행할 수 없다. .cmd 안의 실제 대상(.js 또는 .exe)을 읽어 푼다.
function unwrapCmdShim(file) {
  let text;
  try { text = readFileSync(file, 'utf8'); } catch { return null; }
  const all = [...text.matchAll(/"%dp0%\\([^"\r\n]+)"/gi)].map((m) => m[1]).filter((p) => /\.(js|mjs|exe)$/i.test(p));
  const target = all.at(-1);
  if (!target) return null;
  const abs = resolvePath(dirname(file), target.replace(/\\/g, '/'));
  if (!existsSync(abs)) return null;
  return /\.exe$/i.test(abs) ? { bin: abs, args: [] } : { bin: process.execPath, args: [abs] };
}

// name: 'pi' | 'agy' | 'claude'. 돌려주는 값: { bin, args }(앞에 붙일 인자) 또는 null(없음).
// 우선순위: HARNESS_<NAME>_BIN(.js/.mjs면 node로 실행) → PATH의 실행 파일 → (Windows) PATH의 .cmd 셔틀을 풀어서.
export function launcher(name, env = process.env) {
  const override = env[`HARNESS_${name.toUpperCase()}_BIN`];
  if (override) {
    if (!existsSync(override)) return null;
    if (/\.(mjs|js)$/i.test(override)) return { bin: process.execPath, args: [override] };
    return { bin: override, args: [] };
  }
  const path = env.PATH ?? env.Path ?? process.env.PATH ?? process.env.Path ?? '';
  const win = process.platform === 'win32';
  if (isAbsolute(name) || /[\\/]/.test(name)) return existsSync(name) ? { bin: name, args: [] } : null;
  for (const dir of path.split(delimiter).filter(Boolean)) {
    if (win) {
      if (existsSync(`${dir}/${name}.exe`)) return { bin: `${dir}/${name}.exe`, args: [] };
      if (existsSync(`${dir}/${name}.cmd`)) { const r = unwrapCmdShim(`${dir}/${name}.cmd`); if (r) return r; }
    } else if (existsSync(`${dir}/${name}`)) return { bin: `${dir}/${name}`, args: [] };
  }
  return null;
}

// ---- 출력 관찰기: 실행 출력에서 "실제 모델 이름"과 응답 본문을 읽는다 ----
// write(chunk)로 stdout을 흘려 넣고 finish()로 결과를 받는다. 결과: { text, model, trace, error }
// model은 출력에서 읽은 값이다(없으면 null). 요청한 값을 그대로 옮겨 적지 않는다.
function piObserver() {
  let buf = '';
  let model = null;
  let provider = null;
  let text = '';
  let error = null;
  const line = (l) => {
    // 시스템 메시지 등 큰 줄은 건너뛰고, 어시스턴트 메시지 줄만 읽는다.
    if (!l.startsWith('{"type":"message_') && !l.startsWith('{"type":"turn_end"')) return;
    if (!l.includes('"role":"assistant"')) return;
    let ev;
    try { ev = JSON.parse(l); } catch { return; }
    const m = ev.message;
    if (!m || m.role !== 'assistant') return;
    if (typeof m.model === 'string' && m.model) { model = m.model; provider = typeof m.provider === 'string' ? m.provider : provider; }
    if (m.stopReason === 'error' || m.errorMessage) error = String(m.errorMessage ?? 'Pi 오류');
    if (ev.type === 'message_end' && Array.isArray(m.content)) {
      const t = m.content.filter((c) => c?.type === 'text' && typeof c.text === 'string').map((c) => c.text).join('');
      if (t !== '') text = t;
    }
  };
  return {
    write(chunk) {
      buf += chunk;
      let i;
      while ((i = buf.indexOf('\n')) >= 0) { line(buf.slice(0, i).replace(/\r$/, '')); buf = buf.slice(i + 1); }
      if (buf.length > MAX_OUT) buf = '';
    },
    finish() {
      if (buf) line(buf.replace(/\r$/, ''));
      const full = model ? (provider ? `${provider}/${model}` : model) : null;
      return { text, model: full, trace: full ? `pi: message.provider/model=${full}` : null, error };
    },
  };
}

// claude: stream-json을 줄 단위로 읽는다. init 줄에 모델, 마지막 result 줄에 결과가 있다. 훅 출력 줄에는 아무 글이나 담기므로 줄마다 JSON으로 풀어 type 칸으로 가른다.
// 옛 --output-format json(한 덩어리, type 칸이 없을 수 있음)은 결과 줄 하나로 본다.
function claudeObserver() {
  let buf = '';
  let initModel = null;
  let result = null;
  const line = (l) => {
    let ev;
    try { ev = JSON.parse(l); } catch { return; }
    if (!ev || typeof ev !== 'object') return;
    if (ev.type === 'system' && ev.subtype === 'init') { if (typeof ev.model === 'string' && ev.model) initModel = ev.model; }
    else if (ev.type === 'result' || (ev.type === undefined && ('result' in ev || 'modelUsage' in ev))) result = ev;
  };
  return {
    write(chunk) {
      buf += chunk;
      let i;
      while ((i = buf.indexOf('\n')) >= 0) { line(buf.slice(0, i)); buf = buf.slice(i + 1); }
      if (buf.length > MAX_OUT) buf = '';
    },
    finish() {
      if (buf) line(buf);
      buf = '';
      const keys = result?.modelUsage && typeof result.modelUsage === 'object' ? Object.keys(result.modelUsage) : [];
      const used = keys.length ? keys.join(',') : null;
      const failed = result && (result.is_error || String(result.subtype ?? '').startsWith('error'));
      let error = null;
      if (!result) error = 'claude가 결과 줄 없이 끝났습니다.';
      else if (failed) error = String(result.result || result.errors?.join('; ') || result.subtype || 'claude 오류').slice(0, 300);
      return {
        text: typeof result?.result === 'string' ? result.result : '',
        model: used ?? initModel,
        trace: used ? `claude: modelUsage=${used}` : initModel ? `claude: init.model=${initModel}` : null,
        error,
      };
    },
  };
}

// agy: stream-json을 줄 단위로 읽는다(긴 작업의 중간 출력이 있어야 멈춤 판정에 걸리지 않는다). init 줄에 모델, 마지막 result 줄에 결과가 있다.
// --log-file의 `Print mode: starting (... model="...")` 줄은 agy를 실제로 거친 흔적이다.
export function agyLogModel(logText) {
  const m = /Print mode: starting[^\n]*\bmodel="([^"]+)"/.exec(logText ?? '');
  return m ? m[1] : null;
}
function agyObserver() {
  let buf = '';
  let model = null;
  let result = null;
  const line = (l) => {
    if (!l.startsWith('{"event":"init"') && !l.startsWith('{"event":"result"')) return;
    let ev;
    try { ev = JSON.parse(l); } catch { return; }
    if (ev.event === 'init' && typeof ev.init?.model === 'string' && ev.init.model) model = ev.init.model;
    else if (ev.event === 'result') result = ev.result ?? {};
  };
  return {
    write(chunk) {
      buf += chunk;
      let i;
      while ((i = buf.indexOf('\n')) >= 0) { line(buf.slice(0, i).replace(/\r$/, '')); buf = buf.slice(i + 1); }
      if (buf.length > MAX_OUT) buf = '';
    },
    finish({ logText } = {}) {
      if (buf) line(buf.replace(/\r$/, ''));
      buf = '';
      const logged = agyLogModel(logText);
      const actual = model ?? logged;
      const ok = result?.status === 'SUCCESS';
      const conv = typeof result?.conversation_id === 'string' && result.conversation_id !== '' ? result.conversation_id : null;
      return {
        text: typeof result?.response === 'string' ? result.response : '',
        model: actual,
        // 흔적: agy가 돌려준 대화 ID와 agy 로그의 모델 줄. 둘 다 있어야 agy를 실제로 거친 것으로 본다.
        trace: logged && conv && ok ? `agy: conversation_id=${conv}, log model="${logged}"` : null,
        error: ok ? null : String(result?.error ?? result?.status ?? 'agy가 결과 줄 없이 끝났습니다.').slice(0, 300),
        // 권한 자동 거부는 SUCCESS로 끝난다. 훅의 deny는 여기에 들지 않는다(docs/checks/T9).
        denied: Array.isArray(result?.denied_actions) ? result.denied_actions.map((d) => String(d?.action ?? '?')) : [],
      };
    },
  };
}
export function createObserver(cli) {
  if (cli === 'pi') return piObserver();
  if (cli === 'claude') return claudeObserver();
  if (cli === 'agy') return agyObserver();
  return { write() {}, finish() { return { text: '', model: null, trace: null, error: null }; } };
}

// 요청한 모델 값과 출력에서 읽은 실제 모델 이름이 맞는지(대소문자 무시, 이름 안에 모델 값이 들어 있는지).
const FAMILY = { claude: /claude/i, gemini: /gemini/i, muse: /muse/i, opencode: /opencode/i };
export function modelMatches(type, actual) {
  return typeof actual === 'string' && actual !== '' && Boolean(FAMILY[type]?.test(actual));
}

// ---- 실행 ----
// 자식 프로세스를 띄워 stdout을 관찰기에 흘리고 끝나면 { code, stderr, timedOut, spawnError }를 돌려준다.
export function runCapture({ bin, args, cwd, env, stdin, timeoutMs = 0, spawn = nodeSpawn, kill = killTree, observer, onPid }) {
  return new Promise((done) => {
    let finished = false;
    let timedOut = false;
    let timer;
    let child;
    let stderr = '';
    const finish = (r) => { if (finished) return; finished = true; clearTimeout(timer); done({ stderr, ...r }); };
    const killChild = () => {
      if (process.platform === 'win32' && child?.pid) { try { kill(child.pid); } catch { /* 이미 끝남 */ } }
      try { child?.kill(process.platform === 'win32' ? undefined : 'SIGKILL'); } catch { /* 이미 끝남 */ }
    };
    try {
      child = spawn(bin, args, { cwd, env, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
    } catch (e) { finish({ spawnError: e.message }); return; }
    child.stdout?.setEncoding?.('utf8');
    child.stdout?.on('data', (c) => { try { observer?.write(String(c)); } catch { /* 관찰 실패는 실행을 막지 않는다 */ } });
    child.stderr?.on('data', (c) => { if (stderr.length < MAX_ERR) stderr += String(c); });
    child.on('error', (e) => { if (child.pid === undefined) finish({ spawnError: e.message }); });
    child.on('close', (code, signal) => finish({ code: code ?? (signal ? 1 : -1), timedOut }));
    child.stdin?.on('error', () => {});
    child.stdin?.end(stdin ?? '');
    if (onPid) { try { onPid(child.pid, killChild); } catch (e) { killChild(); finish({ spawnError: String(e.message).slice(0, 200) }); return; } }
    if (timeoutMs > 0) {
      timer = setTimeout(() => { timedOut = true; killChild(); setTimeout(() => finish({ code: 1, timedOut: true }), 2000).unref(); }, timeoutMs);
    }
  });
}
