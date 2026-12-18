// 설정·비밀값 파일 읽기의 대조: 무작위로 바꾼 파일을 임시 폴더에 만들고 Node 원본의 결과를 함수 코퍼스 모양으로 낸다.
//   node scripts/parity/fuzz-config.mjs <씨앗> <건수> <작업 폴더> <출력 파일>
// 파일 읽기·JSON 오류의 괄호 안 설명은 구현마다 다르므로 오류 문장에서 지우고 비교한다(replay-fn.mjs --loose).
import { writeFileSync, mkdirSync, readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';
import { harnessModule } from './module-path.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const load = (m) => import(pathToFileURL(harnessModule(root, m)).href);
const { loadOperatorConfig } = await load('operator/config.mjs');
const { readSecret } = await load('operator/env-file.mjs');
const [seedArg = '1', countArg = '500', dir = 'fuzz-config', out = 'fuzz-config.jsonl'] = process.argv.slice(2);
let seed = Number(seedArg) >>> 0 || 1;
const rand = (n) => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed % n; };
const pick = (a) => a[rand(a.length)];
const base = JSON.parse(readFileSync(join(root, 'harness/operator/operator.config.json'), 'utf8'));
const VALUES = [null, true, false, 0, 1, -1, 1.5, 0.5, '', ' ', 'x', 'pi', 'agy', 'claude', 'direct', 'local', 'github', 'https://a.b/c', 'http://a', 'gemini', 'ABC_1', 'abc', [], ['x'], ['gemini'], [1], {}, { 쉬움: 'm' }, { x: 'y' }, { runners: {} }];
const KEYS = ['extra', 'allowedModels', 'runners', 'jev', 'ci', 'command', 'cli', 'via', 'modelId', 'temporary', 'publicOnly', 'secretEnv', 'tiers', 'endpoint', 'model', 'timeoutMs', 'yes', 'no', 'routing', 'workerModels', 'types', 'difficulty', 'mergeQueue', 'cacheKey', 'excludeTests', '작업', '쉬움', 'gemini', 'muse', 'fallback'];
const paths = (v, p = []) => (v && typeof v === 'object' ? [p, ...Object.keys(v).flatMap((k) => paths(v[k], [...p, k]))] : [p]);
function mutate(obj) {
  const c = structuredClone(obj);
  for (let i = 0; i < 1 + rand(2); i += 1) {
    const all = paths(c).filter((p) => p.length);
    if (!all.length) break;
    const p = pick(all);
    let at = c;
    for (const k of p.slice(0, -1)) at = at?.[k];
    if (!at || typeof at !== 'object') continue;
    const k = p[p.length - 1];
    const what = rand(4);
    if (what === 0) { if (Array.isArray(at)) at.splice(Number(k), 1); else delete at[k]; } else if (what === 1) { if (Array.isArray(at)) at.push(pick(VALUES)); else at[pick(KEYS)] = structuredClone(pick(VALUES)); } else at[k] = structuredClone(pick(VALUES));
  }
  return c;
}
const rows = [];
const add = (module, fn, impl, args) => {
  try { rows.push(JSON.stringify({ module, fn, args: encode(args), result: encode(impl(...args)) })); } catch (e) { rows.push(JSON.stringify({ module, fn, args: encode(args), error: String(e?.message ?? e) })); }
};
const work = dir.replace(/\\/g, '/');
for (let i = 0; i < Number(countArg); i += 1) {
  const d = `${work}/c${seedArg}-${i}`;
  mkdirSync(`${d}/run`, { recursive: true });
  const file = `${d}/operator.config.json`;
  writeFileSync(file, rand(30) === 0 ? '{not json' : JSON.stringify(rand(6) === 0 ? base : mutate(base)));
  const withRun = rand(2) === 0;
  if (withRun && rand(5) !== 0) {
    const local = { runners: { [pick(['gemini', 'muse', 'sonnet', 'nope', 'opus'])]: pick([{ publicOnly: false }, { cli: 'agy' }, { cli: 'pi', publicOnly: true }, { cli: 'x' }, { command: [] }, 3, {}]) } };
    writeFileSync(`${d}/run/operator.local.json`, rand(10) === 0 ? '[]' : JSON.stringify(rand(4) === 0 ? mutate(local) : local));
  }
  add('operator/config.mjs', 'loadOperatorConfig', loadOperatorConfig, [file, withRun ? { run: `${d}/run` } : {}]);
  const name = pick(['TYPESAFE_API_KEY', 'A', 'bad', '1A', 'K_2']);
  const line = () => `${pick(['', ' ', 'export ', '# '])}${pick([name, name, 'OTHER', `${name}X`])}${pick(['=', ' = ', ':'])}${pick(['v', '"q v"', "'s'", '""', '', 'a b ', '"x\'', ' "'])}`;
  writeFileSync(`${d}/run/.env`, Array.from({ length: rand(4) }, line).join(pick(['\n', '\r\n'])));
  writeFileSync(`${work}/.env`, Array.from({ length: rand(3) }, line).join('\n'));
  const env = rand(4) === 0 ? { [name]: pick(['', '  ', ' v ', 'z']) } : {};
  add('operator/env-file.mjs', 'readSecret', (n, o) => readSecret(n, o), [name, { env, run: `${d}/run`, harnessDir: `/harness` }]);
}
writeFileSync(out, rows.join('\n') + '\n');
process.stdout.write(`${rows.length}건\n`);
