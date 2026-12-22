// preflight의 판단을 가짜 실행 결과(어느 도구가 있고 무엇을 답하는가)로 흔들어 함수 코퍼스 형식으로 낸다.
// 진짜 도구를 부르지 않는다. Rust 쪽은 같은 가짜 표로 run_preflight를 부른다(fn-replay).
//   node scripts/parity/fuzz-preflight.mjs <출력 파일> [건수]
import { writeFileSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const { runPreflight, formatReport } = await import(pathToFileURL(join(root, 'scripts/parity/oracle/preflight.mjs')).href);
const baseCfg = JSON.parse(readFileSync(join(root, 'harness/operator/operator.config.json'), 'utf8'));
const out = process.argv[2];
const count = Number(process.argv[3] ?? 3000);

let seed = 24601;
const rand = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
const pick = (a) => a[rand(a.length)];
const chance = (n) => rand(n) === 0;

const ran = (stdout = '', status = 0, stderr = '') => ({ status, stdout, stderr });
const failure = () => pick([ran('', 1, 'boom\nsecond'), ran('out line', 2, ''), ran('', 1, ''), { status: -1, stdout: '', stderr: '', error: 'spawnSync x ENOENT' }, { status: -1, stdout: '', stderr: '', error: 'spawnSync x ETIMEDOUT' }, ran('', null, '')]);
const answer = (good) => (chance(5) ? failure() : good);

function cfg() {
  const c = structuredClone(baseCfg);
  if (chance(3)) c.allowedModels = [pick(c.allowedModels)];
  if (chance(8)) c.allowedModels = [...c.allowedModels, 'ghost'];
  for (const [name, r] of Object.entries(c.runners)) {
    if (chance(6)) c.runners[name] = pick([{}, { command: [] }, { cli: '' , command: ['x'] }, { cli: 'pi', modelId: 'm1', tiers: { easy: 'm2', hard: 'm1' }, secretEnv: ['GEMINI_API_KEY'] }, { command: ['agy', '--x'], cli: 'agy' }, { cli: 'agy', command: ['node'] }, { cli: 'claude' }]);
    else if (chance(6)) r.secretEnv = ['GEMINI_API_KEY', 'OTHER_KEY'];
  }
  return c;
}

function fixture() {
  const launchers = {};
  for (const name of ['git', 'gh', 'claude', 'pi', 'agy', 'x', 'node', 'meta']) launchers[name] = chance(6) ? null : { bin: `C:/bin/${name}.exe`, args: chance(4) ? [`C:/lib/${name}.js`] : [] };
  const exec = {};
  const on = (name, args, result) => { const l = launchers[name]; if (l) exec[JSON.stringify([l.bin, ...l.args, ...args])] = result; };
  on('git', ['--version'], answer(ran('git version 2.50.0.windows.1\n')));
  on('gh', ['--version'], answer(ran(pick(['gh version 2.80.0 (2026)\r\nhttps://x\r\n', '\n\n  gh\n']))));
  on('gh', ['auth', 'status'], answer(ran(pick(['', 'Logged in']))));
  on('claude', ['--version'], answer(ran(pick(['2.1.295 (Claude Code)\n', '2.1.294 (Claude Code)', '3.0.0', '2.2.0', '1.9.999', 'no version', '2.1.1000', 'claude 10.0.1 2.0.0', '']))));
  for (const name of ['pi', 'agy', 'x', 'node', 'meta']) on(name, ['--version'], answer(ran(pick(['1.2.3\n', '', 'v9']))));
  for (const repo of ['o/r', 'owner/app']) on('gh', ['repo', 'view', repo, '--json', 'visibility', '-q', '.visibility'], answer(ran(pick(['PRIVATE\n', 'PUBLIC\n', 'INTERNAL', '']))));
  for (const f of ['harness-issue-pr.yml', 'harness-handoff-pr.yml', 'harness-train.yml']) on('gh', ['api', `repos/owner/app/contents/.github/workflows/${f}?ref=main`, '--jq', '.path'], chance(3) ? failure() : ran('.github/workflows/x\n'));
  on('gh', ['api', 'repos/owner/app/actions/permissions/workflow'], answer(ran(pick(['{"can_approve_pull_request_reviews":true,"default_workflow_permissions":"read"}', '{"can_approve_pull_request_reviews":false}', '{}', 'null', '0', 'x', '[1]', '{"can_approve_pull_request_reviews":"true","default_workflow_permissions":null}']))));
  for (const id of ['m1', 'm2', ...Object.values(baseCfg.runners).flatMap((r) => [r.modelId, ...Object.values(r.tiers ?? {})]).filter(Boolean)]) {
    on('pi', ['auth', 'check', '--model', id], answer(ran('ok')));
    on('pi', ['-p', '--model', id, '--no-session', '--no-tools', '--no-extensions', '--no-skills', '--no-mcp', '--no-context-files', '--no-prompt-templates', '--no-themes', '--no-approve', 'Reply with OK.'], chance(2) ? ran('OK\n') : pick([
      ran('', 1, 'meta API error (404): {"code":"model_not_found"}'), ran('', 1, 'API error (403)'), ran('error (401)\n', 1), ran('', 1, '{"error":{"code": 404,"status":"NOT_FOUND"}}'), ran('', 1, '"reason":"API_KEY_INVALID"'),
      ran('', 1, 'API error (429)'), ran('', 1, 'API error (503): request 404123'), ran('', 1, 'code: 4040'), ran('', 1, '가code: 404'), ran('', 1, 'XNOT_FOUND'), ran('', 1, 'getaddrinfo ENOTFOUND'), failure()]));
  }
  const env = {};
  if (chance(5)) env.HARNESS_CLAUDE_BIN = pick(['C:/x/claude.cmd', 'C:/x/claude.exe', 'C:/x/c.BAT', 'c.js', '']);
  return {
    env, launchers, exec, cfg: cfg(), nodeVersion: pick(['22.0.0', '24.1.2', '21.9.0', '18.0.0', '26.7.0']),
    jev: chance(3) ? null : { key: 'x', source: pick(['환경 변수 TYPESAFE_API_KEY', 'C:/r/.env']) },
    secrets: chance(3) ? {} : { GEMINI_API_KEY: 'g', ...(chance(2) ? { OTHER_KEY: 'o' } : {}) },
    agyRefusal: chance(3) ? '확인 기록이 없습니다' : null,
    agyUsage: chance(3) ? null : '5h 80%, week 20%',
  };
}

const rows = [];
for (let i = 0; i < count; i++) {
  const f = fixture();
  const opts = {};
  if (chance(2)) opts.repo = pick(['o/r', 'owner/app']);
  if (chance(2)) opts.targetRepo = 'owner/app';
  if (chance(4)) opts.run = 'C:/run';
  const deps = {
    env: f.env, cfg: f.cfg, nodeVersion: f.nodeVersion,
    exec: (bin, args) => f.exec[JSON.stringify([bin, ...args])] ?? { status: 1, stdout: '', stderr: '모르는 호출' },
    launcher: (name) => f.launchers[name] ?? null,
    findJevKey: () => f.jev, readSecret: (name) => (f.secrets[name] ? { value: f.secrets[name] } : null),
    agyRefusal: () => f.agyRefusal, agyUsage: () => f.agyUsage,
  };
  const res = runPreflight(opts, deps);
  rows.push(JSON.stringify({ module: 'preflight.mjs', fn: 'preflight', args: encode(JSON.parse(JSON.stringify([opts, f]))), result: encode({ json: JSON.stringify(res, null, 2), text: formatReport(res) }) }));
}
writeFileSync(out, rows.join('\n') + '\n');
const passed = rows.filter((r) => r.includes('사전 점검 통과')).length;
process.stdout.write(`${rows.length}건(통과 ${passed})\n`);
