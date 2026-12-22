// 3단계의 순수한 부분(runners, 출력 관찰기, jev, 세션 설정, 분리 실행의 보고)의 무작위 대조.
//   node scripts/parity/fuzz-run.mjs <씨앗> <건수> <출력 파일>
import { writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';
import { harnessModule } from './module-path.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const load = (m) => import(pathToFileURL(harnessModule(root, m)).href);
const runners = await load('operator/runners.mjs');
const exec = await load('operator/model-exec.mjs');
const jev = await load('operator/jev.mjs');
const launch = await load('operator/launch.mjs');
const bg = await load('operator/background.mjs');
const config = JSON.parse((await import('node:fs')).readFileSync(join(root, 'harness/operator/operator.config.json'), 'utf8'));
const [seedArg = '1', countArg = '1000', out = 'fuzz-run.jsonl'] = process.argv.slice(2);
let seed = Number(seedArg) >>> 0 || 1;
const rand = (n) => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed % n; };
const pick = (a) => a[rand(a.length)];
const many = (n, f) => Array.from({ length: rand(n) }, f);
const rows = [];
const push = (fn, args, result) => rows.push(JSON.stringify({ module: 'run', fn, args: encode(args), result: encode(result) }));
const add = (fn, impl, args, recorded = args) => push(fn, recorded, impl(...args));
const outcome = (f) => { try { return { value: f() }; } catch (e) { return { error: String(e.message) }; } };

const PIECES = ['공개 가능', '난이도', ':', ': ', ' ', '  ', '\t', '- ', '* ', '-', '예', '`예`', '아니오', '쉬움', '어려움', '보통', '(', ')', 'x', '\n', '\r\n', '\r', ' ', ''];
const lineText = () => many(8, () => pick(['- 공개 가능: 예', '공개 가능 : `예`  ', '- 공개 가능: 아니오', '- 난이도: 쉬움', '난이도: 어려움(이유)', '- 난이도: 어려움x', ...PIECES])).join(pick(['', '\n', '\n']));
const MODELS = ['claude', 'gemini', 'muse', 'codex', 'nope', '', 'opus'];
const mutated = () => {
  const c = structuredClone(config);
  if (rand(3) === 0) c.allowedModels = MODELS.slice(0, 3).filter(() => rand(2));
  if (rand(3) === 0) c.fallback = Object.fromEntries(MODELS.slice(0, 5).filter(() => rand(2)).map((m) => [m, pick(MODELS.slice(0, 5))]));
  for (const r of Object.values(c.runners)) {
    if (rand(3) === 0) r.publicOnly = pick([true, false]);
    if (rand(4) === 0) delete r.tiers;
    if (rand(5) === 0) r.tiers = { 쉬움: pick(['m-easy', '']) };
    if (rand(8) === 0) delete r.modelId;
    if (rand(10) === 0) r.command = [];
  }
  return c;
};
const chunked = (s) => { const parts = []; let i = 0; while (i < s.length) { const n = 1 + rand(60); parts.push(s.slice(i, i + n)); i += n; } return parts; };
const J = JSON.stringify;
const msg = () => ({ role: pick(['assistant', 'assistant', 'user']), model: pick(['gemini-x', '', undefined, 3, 'meta/muse']), provider: pick(['google', '', undefined]), stopReason: pick(['stop', 'error', undefined]), errorMessage: pick([undefined, undefined, '', 'boom', 0, 5]), content: pick([undefined, 'x', [{ type: 'text', text: '답 ' }, { type: 'text', text: '끝' }, { type: 'x' }, null], [], [{ type: 'text', text: 3 }]]) });
const piLine = () => pick([J({ type: pick(['message_start', 'message_end', 'turn_end']), message: msg() }), J({ type: 'other', message: msg() }), 'noise', '{"type":"message_"role":"assistant"', J({ type: 'message_end', message: null })]);
const claudeLine = () => pick([
  J({ type: 'system', subtype: 'init', model: pick(['claude-sonnet-5', '', 3]) }),
  J({ type: 'result', subtype: pick(['success', 'error_max_turns', undefined]), is_error: pick([true, false, undefined]), result: pick(['답', '', undefined, 'x'.repeat(400)]), errors: pick([undefined, ['a', null, 'b'], []]), modelUsage: pick([undefined, {}, { 'claude-a': {} }, { 'claude-a': {}, 'claude-b': {} }, 'x']) }),
  J({ result: '옛 모양', modelUsage: { 'claude-old': {} } }), '{"type":"result","result":"a\\ud83d b\\\\ud800 c\\ud83d\\ude00 \\udc00"}', J({ type: 'assistant', text: 'x' }), J([1]), J(5), 'not json', '',
]);
const agyLine = () => pick([J({ event: 'init', init: { model: pick(['gemini-4', '', undefined]) } }), J({ event: 'result', result: pick([null, undefined, { status: 'SUCCESS', conversation_id: pick(['c1', '', 3]), response: '답', denied_actions: pick([undefined, [{ action: 'write' }, {}, null]]) }, { status: 'ERROR', error: pick(['x'.repeat(400), undefined, null]) }, { status: pick(['TIMEOUT', undefined]) }]) }), J({ event: 'other' }), 'noise']);
const LOG = () => pick([undefined, '', 'Print mode: starting (x=1 model="gemini-4-h") done', 'Print mode: starting xmodel="no"', 'Print mode: starting a model="a" b model="b"', 'Print mode: starting\nmodel="n"']);

const HOME = homedir();
const envArg = { USERPROFILE: HOME, TEMP: process.env.TEMP, TMP: process.env.TMP ?? '', SystemRoot: process.env.SystemRoot };
for (let i = 0; i < Number(countArg); i += 1) {
  add('publicOkOf', runners.publicOkOf, [lineText()]);
  add('difficultyOf', runners.difficultyOf, [lineText()]);
  const cfg = mutated();
  const requested = pick([...MODELS, 3, null]);
  const available = MODELS.filter(() => rand(3) !== 0);
  const publicOk = pick([true, false]);
  push('resolveModel', [requested, cfg, available, publicOk], (() => { try { return { value: runners.resolveModel(requested, cfg, (m) => available.includes(m), { publicOk }) }; } catch (e) { return { error: e.message, blocked: e.name === 'ModelBlockedError' }; } })());
  const model = pick(['claude', 'gemini', 'muse', 'nope']);
  const difficulty = pick([null, '쉬움', '어려움', '']);
  add('modelIdFor', runners.modelIdFor, [cfg, model, difficulty]);
  const vars = { worktree: 'C:/w', promptFile: 'C:/p.md', ...(rand(2) ? { logFile: 'C:/l.log' } : {}), difficulty };
  push('runnerCommand', [model, vars, cfg], outcome(() => runners.runnerCommand(model, vars, cfg)));

  const cli = pick(['pi', 'claude', 'agy', 'none']);
  const line = cli === 'pi' ? piLine : cli === 'claude' ? claudeLine : agyLine;
  const chunks = chunked(many(8, line).join(pick(['\n', '\r\n'])) + pick(['', '\n']));
  const log = LOG();
  push('observe', [cli, chunks, log ?? null], (() => { const o = exec.createObserver(cli); for (const c of chunks) o.write(c); return o.finish({ logText: log }); })());
  add('modelMatches', exec.modelMatches, [pick(['claude', 'gemini', 'muse', 'x']), pick(['Claude-4', 'google/GEMINI', 'meta-muse', 'gpt', '', null])]);
  add('agyLogModel', exec.agyLogModel, [LOG() ?? '']);

  add('readNoul', jev.readNoul, [pick([0, 0.29, 0.3, 0.31, 0.5, 0.7, 0.71, 1]), { yes: 0.7, no: 0.3 }]);
  const questions = { q1: { type: 'noul' }, q2: { type: 'choice', criteria: { a: 'x', b: 'y' } } };
  const good = () => ({ q1: { type: 'noul', noul: rand(100) / 100 }, q2: { type: 'choice', choice: pick(['a', 'b']), probabilities: { a: 0.5 } } });
  const answer = () => pick([undefined, null, 3, { type: 'noul', noul: pick([0, 1, 0.5, 1.1, -1, '1', null]) }, { type: 'choice', choice: pick(['a', 'c', 3]), probabilities: pick([{}, null, 1]) }]);
  const body = pick([null, 3, {}, { model: pick(['m', '']), answers: { q1: rand(2) ? { type: 'noul', noul: 0.5 } : answer(), q2: rand(2) ? { type: 'choice', choice: 'a', probabilities: {} } : answer() } }]);
  const checked = rand(2) ? { model: 'm', answers: good() } : body;
  push('checkAnswers', [questions, checked], outcome(() => { jev.checkAnswers(questions, checked); return true; }));

  const run = pick(['C:/run', 'C:\\Run\\', 'C:/한 글/run', '/c/run', 'C:/a$b', 'C:/a"b', 'C:/run/']);
  const harnessDir = pick(['C:/harness', 'C:\\h\\', 'C:/h`x', 'D:/']);
  const o = { mode: pick(['work', 'research', 'reflect', 'worker', 'advise', 'x', 3]), handoff: pick(['h1', 'h12', 'h01', 'H1', 'h', 3, null]), run, harnessDir };
  if (rand(2)) o.issue = pick([7, 1, 0, -1, 1.5, 1000000000, '7', null]);
  if (rand(3) === 0 || (o.mode === 'worker' && rand(4) !== 0)) o.worktree = pick(['C:/run/worktrees/h1/issue-7', 'rel/path', '/c/w', 'C:/w$', null]);
  if (rand(4) === 0) o.baseHandoff = pick(['h1', 'h2', 'x', null]);
  // 절반은 모든 값이 올바른 입력(성공 갈래)
  if (rand(2)) {
    Object.assign(o, { mode: pick(['work', 'research', 'reflect', 'worker', 'advise']), handoff: pick(['h1', 'h2', 'h13']), run: pick(['C:/run', 'C:\\Run\\', 'C:/한 글/run', '/c/run']), harnessDir: pick(['C:/harness', 'C:\\h\\']) });
    delete o.worktree; delete o.baseHandoff;
    if (o.mode === 'worker') { o.issue = pick([1, 7, 999999999]); o.worktree = pick(['C:/run/worktrees/h1/issue-7', '/c/w', 'D:\\w\\']); } else if (rand(2)) o.issue = pick([1, 7, null]); else delete o.issue;
    if (o.mode === 'work' && rand(2)) o.baseHandoff = pick(['h7', null]);
  }
  const guard = rand(4) === 0 ? pick([process.execPath, 'C:/no/such.exe', '']) : undefined;
  if (guard === undefined) delete process.env.HARNESS_GUARD_BIN; else process.env.HARNESS_GUARD_BIN = guard;
  push('sessionSettings', [o, { ...envArg, ...(guard === undefined ? {} : { HARNESS_GUARD_BIN: guard }) }], outcome(() => launch.sessionSettings(o)));
  delete process.env.HARNESS_GUARD_BIN;
  add('claudeMdExcludes', launch.claudeMdExcludes, [pick(['C:/run/worktrees/h1', 'C:\\', 'C:/a/../b/', `${HOME}\\x`, '/c/x', 'C:/Run/']), pick([HOME, 'C:\\Users\\x\\', 'D:/h/'])]);
  const cwdArgs = [run, pick(['h1', 'h2', 'x', 'h1\n'])];
  push('sessionCwd', [...cwdArgs, envArg], outcome(() => launch.sessionCwd(...cwdArgs)));
  add('stripFrontmatter', launch.stripFrontmatter, [many(6, () => pick(['---', '---\n', '---\r\n', 'name: x', '\n', '\r\n', '본문', ' ---', ''])).join('')]);
  const opEnv = pick([{}, { HARNESS_OPERATOR_MODEL: pick(['opus', 'claude-x[1m]', '-x', 'a b', '', 'a:b.c_d', 'é']) }]);
  add('operatorModel', launch.operatorModel, [opEnv]);
  add('waitMsOf', bg.waitMsOf, [pick([{}, { HARNESS_BG_WAIT_MS: pick(['0', '10', ' 5 ', '', '-1', 'x', '2.5', '1e3', 'Infinity']) }])]);
  const token = '0123456789ab';
  const r = pick([{ done: true, lines: ['a', 'b'], errLines: pick([[], ['e']]), code: pick([0, 1, 2, 8]) }, { dead: true }, { done: false }, { asking: { issue: 7, kind: pick(['허용 여부', '결정']), question: pick(['C:/q.md', '/q', 'logs/q.md']), answer: 'C:/a.md' } }]);
  const rdir = pick(['C:/run', 'C:\\run\\', null]);
  push('report', [r, token, harnessDir, rdir], (() => { const lines = []; const err = []; const code = bg.report(r, { token, harnessDir, run: rdir ?? undefined, write: (l) => lines.push(l), writeErr: (l) => err.push(l) }); return { code, out: lines, err }; })());
}
writeFileSync(out, rows.join('\n') + '\n');
process.stdout.write(`${rows.length}건\n`);
