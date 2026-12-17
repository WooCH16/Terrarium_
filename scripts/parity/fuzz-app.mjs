// app/lib의 판단을 무작위 입력으로 돌려 함수 코퍼스 형식으로 낸다. Rust 쪽은 rust/src/app/ 가 같은 입력을 받는다(fn-replay, module "app").
//   node scripts/parity/fuzz-app.mjs <출력 파일> [건수]
// 링크 검사는 따로 센다: 원본이 거르는 주소를 Rust가 여는 것은 어떤 경우에도 실패다(같은 대조에서 다름으로 잡힌다).
import { writeFileSync, appendFileSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';

process.env.TZ = 'UTC'; // 한도 창의 시각 글: Rust 재생도 UTC로 셈한다
const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const lib = (name) => import(pathToFileURL(join(root, 'app', 'lib', name)).href);
const { typedLines, scanTestgo, testgoTimeline } = await lib('testgo.mjs');
const { safeLink } = await lib('links.mjs');
const { preflightState } = await lib('prefs.mjs');
const { buildLimits } = await lib('limits.mjs');
const { FlowTracker, readFlowSnapshot } = await lib('flow.mjs');
const { readHandoffs, readAdvice, readGuard } = await lib('status.mjs');
const { checkInstallInput, githubRepoFromUrl, install, originRepo } = await lib('install.mjs');
const { workerLimitText } = await lib('workerlimit.mjs');
const { appDetail } = await lib('gemini.mjs');

const out = process.argv[2];
const count = Number(process.argv[3] ?? 2000);
let seed = 31337;
const rand = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
const pick = (a) => a[rand(a.length)];
const chance = (n) => rand(n) === 0;
const many = (n, f) => Array.from({ length: rand(n + 1) }, (_, i) => f(i));
const word = (parts, n) => many(n, () => pick(parts)).join('');

const rows = [];
const add = (fn, args, run) => {
  const row = { module: 'app', fn, args: encode(JSON.parse(JSON.stringify(args))) };
  try { row.result = encode(JSON.parse(JSON.stringify(run() ?? null))); } catch (e) { row.error = String(e?.message ?? e); }
  rows.push(JSON.stringify(row));
};

// ---- 터미널 입력 ----
const KEYS = ['a', 'b', ' ', '/', 't', 'p', 'r', 'e', 'v', 'i', 'w', 'e', 's', 'g', 'o', '한', '😀', '\r', '\n', '\t', '\x7f', '\b', '\x03', '\x15', '\x1b', '[', ']', 'O', 'M', '<', ';', '1', '5', 'A', 'm', '~', '\x07', '\\', 'I', '200', '201',
  '/tpreview', '/testgo', ' /tpreview ', '\x1b[A', '\x1b[<35;74;15M', '\x1b[<0;1;1m', '\x1b[M abc', '\x1b[I', '\x1b[O', '\x1b[200~', '\x1b[201~', '\x1b]0;t\x07', '\x1b]8;;u\x1b\\', '\x1bOP', '\x1bx', '\x1b[?25h', '\x1b[1 q', '\x1bP1\x1b\\'];
for (let i = 0; i < count * 4; i++) {
  const typed = chance(3) ? word(KEYS.filter((k) => !k.startsWith('\x1b')), 6) : pick(['', '/tpreview', '/testgo', ' /testgo ', 'x'.repeat(299), '한'.repeat(300)]);
  const data = word(KEYS, 8);
  add('app:typedLines', [typed, data], () => typedLines(typed, data));
  add('app:scanTestgo', [typed, data], () => scanTestgo(typed, data));
}

// ---- 링크 ----
const URL_PARTS = ['http', 'https', 'HTTP', 'ftp', 'file', 'javascript', 'data', ':', '//', '/', '\\', '\\\\', '?', '#', '@', 'user', ':pw', 'a', 'b.com', '127.0.0.1', 'localhost', '[::1]', '0x7f.1', '2130706433', ':80', ':443', ':3000', ':99999', ':', '%', '%2e', '%41', '%zz', '..', '.', ' ', '\t', '\n', '\r', '\u0000', '\u007f', '한글', 'ex ample', '😀', '<', '>', '"', '`', '{', '}', '|', '^', 'xn--', 'ß', '．', '。', '\u200b', '\u00a0', '\u3000', '\ufeff', '*', '[', ']', "'", ';', '=', '&', '-', '_', '~', '!', '$', '(', ')', '+', ','];
for (let i = 0; i < count * 6; i++) {
  const raw = chance(2) ? `${pick(['http://', 'https://', 'http:', 'https:\\\\', 'hTtPs://', 'http:/', 'http:////'])}${word(URL_PARTS, 7)}` : word(URL_PARTS, 9);
  // punycode(xn--)는 url 크레이트가 더 엄하다. 그런 주소는 'Rust가 원본과 같거나 거른다'만 본다(원본이 거르는 것을 열면 다름)
  if (/xn--/i.test(raw)) add('app:safeLinkStrict', [raw, safeLink(raw)], () => safeLink(raw));
  else add('app:safeLink', [raw], () => safeLink(raw));
}
for (const raw of [null, 5, {}, [], '', `http://a.com/${'a'.repeat(2040)}`, `http://a.com/${'한'.repeat(2000)}`]) add('app:safeLink', [raw], () => safeLink(raw));

// ---- 미리보기 시간표, 사전 점검 기록 ----
for (let i = 0; i < Math.min(count, 300); i++) {
  const d = pick([60000, 15000, 3000, 1500, 0, 100000, 1234, 7777, 500 + rand(90000)]);
  const opts = { runId: `testgo-${rand(9)}`, durationMs: d, stepMs: Math.min(800, d / 30), jevEveryMs: Math.min(6000, d / 6), jevMs: Math.min(3000, d / 12) };
  if (d === 0) continue; // jevEveryMs 0은 앱에서 나오지 않는다(원본도 끝나지 않음)
  add('app:timeline', [opts], () => testgoTimeline(opts));
}
for (let i = 0; i < 200; i++) {
  const prefs = { ...(chance(3) ? {} : { preflightOk: pick([true, false, 'true', 1, null]) }), ...(chance(3) ? {} : { preflightApp: pick(['0.3.15', '0.3.14', '', null]) }) };
  add('app:preflightState', [prefs, '0.3.15'], () => preflightState(prefs, '0.3.15'));
}

// ---- 한도 창 ----
const NOW = Date.parse('2026-12-17T03:00:00.000Z');
const sec = () => pick([null, 0, NOW / 1000 - 100, NOW / 1000 + rand(30), NOW / 1000 + rand(90000), NOW / 1000 + rand(900000)]);
for (let i = 0; i < count * 2; i++) {
  const win = () => ({ pct: rand(101), resetsAt: sec() });
  const status = chance(4) ? null : { ...(chance(2) ? { fiveHour: chance(4) ? null : win() } : {}), ...(chance(2) ? { sevenDay: win() } : {}), context: chance(3) ? null : rand(101) };
  const gh = chance(3) ? null : { limit: pick([5000, 0, 60, -1]), remaining: rand(5001), reset: sec() };
  const keys = { TYPESAFE_API_KEY: chance(2), GEMINI_API_KEY: chance(2) };
  const iso = () => pick([null, '', 'x', '1970-01-01T00:00:00Z', new Date(NOW + rand(900000000) - 1000000).toISOString().replace(/\.\d+Z/, 'Z')]);
  const agy = chance(2) ? null : { rows: chance(4) ? null : many(3, () => ({ window: pick(['Five Hour', 'Weekly', 'Daily']), remaining: rand(130) - 10, resetsAt: iso() })) };
  const input = { status, gh, keys, agy, now: NOW };
  add('app:buildLimits', [input], () => buildLimits(input));
}

// ---- 설치 입력, 워커 수 글, 안내 글 ----
const NAME = ['a', 'Z', '0', '.', '_', '-', '/', ' ', '한', '\n', ':', '..', 'o/r', 'x'.repeat(64), 'y'.repeat(101)];
for (let i = 0; i < count; i++) {
  const input = { repo: chance(9) ? null : word(NAME, 4), runName: chance(9) ? undefined : word(NAME, 4), ...(chance(3) ? { project: pick(['', null, 'C:/p', 5, {}, false]) } : {}) };
  add('app:checkInstall', [input], () => checkInstallInput(input));
  const url = `${pick(['', ' ', 'https://github.com/', 'git@github.com:', 'ssh://git@github.com/', 'http://github.com/', 'https://gitlab.com/', 'https://github.com:443/'])}${word(NAME, 4)}${pick(['', '.git', '/', '.git/', '\n', ' '])}`;
  add('app:githubRepo', [url], () => githubRepoFromUrl(url));
}
for (let i = 0; i < 300; i++) {
  const st = { setting: chance(2) ? 'auto' : rand(7), auto: rand(7), needed: 5, learned: { count: rand(12), memGb: pick([1.5, 2, 0.3, 12.3]), cpuPct: rand(100) } };
  add('app:workerLimitText', [st], () => workerLimitText(st));
  const detail = pick([null, '', 'agy 1.0', 'node harness/agy-verify.mjs --run <실행 폴더>를 돌려 확인하세요', '먼저 node harness/agy-verify.mjs --run <실행 폴더>를 돌려 주세요 node harness/agy-verify.mjs --run <실행 폴더>를 돌려']);
  add('app:appDetail', [detail], () => appDetail(detail));
}

// ---- 관제탑 흐름 ----
const TIME = (t) => new Date(t).toISOString();
function guardRow(now) {
  if (chance(25)) return pick([null, 'x', 3, []]);
  const agent = chance(3) ? pick(['advisor', 'advisor', 'worker']) : undefined;
  const tool = pick(['Agent', 'Task', 'Bash', 'Bash', 'Read', 'Write', 'Edit', 'Glob', 'Grep', 'TodoWrite']);
  const summary = pick(['', '  조언 구해 줘  ', 'node H/operator/run-reviewer.mjs --issue 11', 'node H/operator/run-reviewer.mjs --advice C:/r/a.md', 'node H/operator/run-operator.mjs --issues 11,12', 'node run-research.mjs --topic x', 'node run-train.mjs', 'gh issue create --repo o/r', 'C:\\a\\b\\proposal-very-long-name-that-goes-past-forty-characters.md', 'run-reviewer.mjs\u00a0--issue\t7', 'x'.repeat(120), '한'.repeat(100)]);
  return { time: chance(10) ? 'bad' : TIME(now - rand(5000)), ...(agent ? { agent_type: agent } : {}), tool_name: tool, ...(chance(8) ? {} : { summary }), ...(chance(8) ? { allow: false } : { allow: true }) };
}
const adviceRow = () => (chance(20) ? null : { verdict: pick(['허용', '허용', '거부', undefined]), adviceId: pick(['adv-1', 'a'.repeat(50), undefined]) });
function newHandoff(n) {
  const team = pick(['dev', 'design', 'tester', 'plan', 'sec', null, null]);
  const requested = many(3, (i) => 10 + i);
  return { name: `h${n}`, issues: chance(2) ? requested : [], mode: pick(['work', 'research', null]), team, dispatch: chance(5) ? null : { team, mode: pick(['work', 'research']), requested, live: chance(2) ? null : requested.slice(1), excluded: chance(4) ? [{ issue: 9, reason: '막힘' }] : [], endedAt: null, sessionOk: null }, workers: chance(3) ? null : [], endedAt: null, running: chance(2), stopped: false, orphaned: false };
}
function evolve(state, now) {
  const n = 1 + rand(3);
  for (let k = 0; k < n; k++) {
    const what = rand(10);
    if (what < 3) state.guard.push(...many(3, () => guardRow(now)));
    else if (what === 3) state.advice.push(adviceRow());
    else if (what === 4) state.handoffs.unshift(newHandoff(state.next++));
    else if (what === 5 && chance(4)) { if (chance(2)) state.guard = state.guard.slice(0, rand(state.guard.length + 1)); else state.advice = []; }
    else if (state.handoffs.length) {
      const h = pick(state.handoffs);
      if (h.skipped) continue;
      const change = rand(8);
      if (change === 0) { h.running = false; h.endedAt = TIME(now); if (h.dispatch) h.dispatch.sessionOk = pick([true, true, false, null]); }
      else if (change === 1) { h.running = false; if (chance(2)) h.stopped = true; else h.orphaned = true; }
      else if (change === 2) h.running = true;
      else if (change < 5) { h.workers ??= []; h.workers.push({ issue: 20 + rand(5), started: true, done: false, model: pick(['claude', 'gemini', null]), attempts: null, status: null }); h.workers = [...new Map(h.workers.map((w) => [w.issue, w])).values()]; }
      else if (change === 5 && h.workers?.length) { const w = pick(h.workers); w.done = true; w.status = pick(['완료', '완료', '미완료', '결정필요', null]); w.attempts = pick([1, 2, 0, null]); }
      else if (change === 6 && h.dispatch) h.dispatch.live = many(3, (i) => 30 + i);
      else if (change === 7 && !h.running) Object.assign(h, { skipped: true, workers: undefined, dispatch: undefined });
    }
  }
}
for (let i = 0; i < count; i++) {
  const options = { quietMs: pick([3000, 20000, 0]), lingerMs: pick([0, 2000, 5000]) };
  const state = { guard: [], advice: [], handoffs: [], next: 1 };
  let now = NOW;
  const ops = [];
  const snap = () => structuredClone({ guard: state.guard, advice: state.advice, handoffs: state.handoffs });
  if (chance(2)) evolve(state, now);
  if (!chance(6)) ops.push({ op: 'reset', now, snapshot: snap() });
  const steps = 3 + rand(14);
  for (let s = 0; s < steps; s++) {
    now += pick([100, 1000, 1000, 2500, 5000, 30000]);
    const what = rand(12);
    if (what === 0) ops.push({ op: 'userLine', now, text: pick(['정렬 하달해줘', '  ', '', 'x'.repeat(200), '한'.repeat(130), '\u3000지시\u00a0']) });
    else if (what === 1) ops.push({ op: 'replay', now });
    else if (what === 2 && chance(3)) ops.push({ op: 'reset', now, snapshot: snap() });
    else { evolve(state, now); ops.push({ op: 'update', now, snapshot: snap() }); }
  }
  add('app:flow', [options, ops], () => {
    const events = [];
    let at = NOW;
    const flow = new FlowTracker({ emit: (e) => events.push(structuredClone(e)), now: () => at, ...options });
    const trace = [];
    for (const o of structuredClone(ops)) {
      at = o.now;
      if (o.op === 'userLine') flow.userLine(o.text);
      else if (o.op === 'replay') flow.replay();
      else flow[o.op](o.snapshot);
      trace.push({ status: flow.status, busy: flow.busyCount(), done: [...(flow.mark?.done ?? [])].sort(), events: events.splice(0) });
    }
    return trace;
  });
}

// ---- 설치: 바깥 명령(gh, git, node)의 답을 바꿔 가며 결과와 부른 명령줄을 본다 ----
const answer = () => {
  const timedOut = chance(8);
  return {
    status: timedOut ? null : pick([0, 0, 0, 1, null]),
    stdout: pick(['PRIVATE\n', 'PRIVATE\n', 'PUBLIC', 'INTERNAL', '', 'ok\n', ' git@github.com:o/r.git\n', 'https://github.com/a/b\n', 'https://example.com/a/b', '한글']),
    stderr: pick(['', '', 'GraphQL: Could not resolve to a Repository with the name', 'HTTP 401\n', '긴 글 '.repeat(80)]),
    ...(timedOut ? { error: '시간 초과(300초)', timedOut } : pick([{}, { error: 'spawn gh ENOENT' }, { error: '' }])),
  };
};
for (let i = 0; i < count; i++) {
  const table = { gh: answer(), git: answer(), node: answer() };
  const calls = [];
  const exec = async (bin, args) => { calls.push([bin, ...args]); return table[bin]; };
  const input = { harnessDir: 'C:/h', runsDir: pick(['C:/d/runs', 'C:\\d\\runs']), repo: pick(['o/r', 'o/r', 'o/r', 'bad', '', 'a/b/c']), runName: pick(['run1', 'run1', 'run1', '-x', '', 'a'.repeat(65)]), project: pick([undefined, null, '', 'C:/p', 'C:/p q', 5]), createRepo: chance(2), targetRepo: pick([null, null, 'o/t', 'bad repo']), addWorkflows: chance(2) };
  const result = await install({ ...input, exec });
  add('app:install', [input, table], () => ({ result, calls: calls.splice(0) }));
  const project = pick(['C:/p', '', null]);
  const found = await originRepo(project, exec);
  add('app:originRepo', [project, table], () => ({ result: found, calls }));
}

// ---- 실행 폴더 읽기(파일 → 하달·조언·안전장치 기록) ----
const temp = mkdtempSync(join(tmpdir(), 'fuzz-app-'));
const alive = (p) => Number.isInteger(p) && p > 0 && p % 2 === 0;
const iso = () => TIME(NOW - rand(1000000));
const json = (v) => (chance(12) ? pick(['', '{', 'null', '5', '[]', '"x"']) : JSON.stringify(v));
const lines = (f) => many(5, () => (chance(8) ? pick(['', '  ', '{', 'null', '7']) : JSON.stringify(f()))).join(chance(3) ? '\r\n' : '\n') + (chance(2) ? '\n' : '');
function files() {
  const out = {};
  for (const name of many(3, () => pick(['h1', 'h2', 'h10', 'h03', 'x1', 'h9']))) {
    const d = `handoffs/${name}`;
    out[`${d}/.keep`] = '';
    if (!chance(5)) out[`${d}/session.json`] = json({ ...(chance(2) ? { pid: rand(9) - 1 } : {}), ...(chance(3) ? { driverPid: rand(9) } : {}), ...(chance(3) ? { pids: pick([[2, 3], [null, 5], 'x', []]) } : {}), ...(chance(2) ? { endedAt: pick([iso(), null, '']) } : {}), ...(chance(2) ? { issues: pick([[1, 2], null, []]) } : {}), ...(chance(2) ? { mode: pick(['work', null]) } : {}), ...(chance(2) ? { startedAt: iso() } : {}), ...(chance(4) ? { stoppedAt: iso() } : {}) });
    if (!chance(3)) out[`${d}/dispatch.json`] = json({ team: pick(['dev', 'x', null, 5]), mode: pick(['work', 'research', 'z']), requested: pick([[1, 2, -1, 1.5, '3'], null, 'x']), live: pick([null, [], [4]]), excluded: pick([[{ issue: 7, reason: '사유'.repeat(20) }, { issue: 'x' }, null, { issue: 8 }], 'no', []]), base: pick(['h1', 'h0', 'h12', 'x', null]), startedAt: pick([iso(), 5]), endedAt: pick([null, iso()]), sessionOk: pick([true, false, 'x', null]) });
    if (!chance(3)) out[`${d}/workers.jsonl`] = lines(() => ({ event: pick(['start', 'end', 'other']), issue: pick([1, 2, 3, 'x', 1.5, undefined]), model: pick(['claude', 'gemini', 5, undefined]), actualModel: pick(['claude-x', undefined]), status: pick(['완료', 3, undefined]), attempts: pick([1, 2.5, 'x', undefined]) }));
    if (chance(6)) out[`${d}/stopped.json`] = '{}';
  }
  if (!chance(3)) out['advice-log.jsonl'] = lines(() => ({ time: iso(), adviceId: pick(['a1', 5, undefined]), verdict: pick(['허용', '거부', null]), sha256: pick(['0123456789abcdef', undefined, null, 12345678901]), attempt: pick([1, undefined]) }));
  if (!chance(3)) out['guard.log'] = lines(() => pick([{ time: iso(), agent_type: pick(['advisor', undefined, null]), tool_name: pick(['Bash', undefined]), allow: pick([true, false, false, 'false']), reason: pick(['이유'.repeat(150), 'x', undefined, 5]) }, {}, { allow: false }]));
  return out;
}
const write = (dir, map) => { for (const [path, text] of Object.entries(map)) { mkdirSync(dirname(join(dir, path)), { recursive: true }); writeFileSync(join(dir, path), text); } };
for (let i = 0; i < count / 2; i++) {
  const map = files();
  const dir = join(temp, `r${i}`);
  write(dir, map);
  const skip = chance(4) ? ['h1'] : [];
  add('app:readRun', [map, skip], () => ({
    handoffs: readHandoffs(dir, alive, { skip: new Set(skip) }).map(({ modified, ...h }) => h),
    advice: readAdvice(dir, 10),
    guard: readGuard(dir, 200),
  }));
}
// 덧붙는 기록을 여러 번 읽기(쓰는 중인 반쪽 줄, 줄어든 파일)
const PIECES = ['{"a":1}', '{"b":', '2}', '\n', '\n', '\r\n', ' ', 'x', 'null', '"한글"', '😀'];
for (let i = 0; i < count / 2; i++) {
  const steps = many(6, () => ({ write: chance(5), text: word(PIECES, 4) }));
  const dir = join(temp, `g${i}`);
  mkdirSync(dir, { recursive: true });
  add('app:lines', [steps], () => steps.map((s) => {
    if (s.write) writeFileSync(join(dir, 'guard.log'), s.text); else appendFileSync(join(dir, 'guard.log'), s.text);
    return structuredClone(readFlowSnapshot(dir.replace(/\\/g, '/')).guard); // 캐시가 같은 배열에 덧붙이므로 그때의 모습을 뜬다
  }));
}
rmSync(temp, { recursive: true, force: true });

writeFileSync(out, rows.join('\n') + '\n');
process.stdout.write(`${rows.length}건\n`);
