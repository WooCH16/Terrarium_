// 기록 폴더의 fn-*.jsonl을 모아 중복을 없앤 함수 코퍼스를 만든다. 임시 폴더·사용자 홈 경로는 가짜 경로로 바꾼다. 상수 내보내기도 함께 싣는다.
//   node scripts/parity/build-fn-corpus.mjs <기록 폴더> <출력 파일>
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir, homedir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';
import { envPassRows } from './env-pass-rows.mjs';
import { harnessModule } from './module-path.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const [dir, out] = process.argv.slice(2);
const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const variants = (p) => [p, p.replace(/\\/g, '/'), p.replace(/\\/g, '\\\\')];
const swaps = [[tmpdir(), 'C:/corpus/tmp'], [homedir(), 'C:/Users/tester'], [root, 'C:/corpus/repo']].flatMap(([from, to]) => variants(from).map((v) => [new RegExp(esc(v), 'gi'), to]));
const clean = (line) => swaps.reduce((s, [re, to]) => s.replace(re, (m) => (m === m.toLowerCase() ? to.toLowerCase() : to)), line);

const seen = new Set();
for (const [module, names] of Object.entries({ 'operator/protocol.mjs': null, 'operator/report.mjs': null, 'operator/issue-body.mjs': null })) {
  const mod = await import(pathToFileURL(harnessModule(root, module)).href);
  for (const name of Object.keys(mod).sort()) {
    if (typeof mod[name] === 'function' || mod[name] instanceof RegExp || names) continue;
    seen.add(JSON.stringify({ module, fn: `const:${name}`, args: [], result: encode(mod[name]) }));
  }
}
// JSON으로 옮길 수 없는 값(NaN·Infinity, 배열 안의 undefined)이 든 호출은 뺀다: JSON에서 읽는 구현에는 올 수 없는 입력이다.
const notJson = (v, inArray = false) => v !== null && typeof v === 'object' && (v.$n !== undefined || (inArray && v.$u === 1) || (Array.isArray(v) ? v.some((x) => notJson(x, true)) : Object.values(v).some((x) => notJson(x))));
let skipped = 0;
for (const f of readdirSync(dir).filter((n) => /^fn-\d+\.jsonl$/.test(n))) {
  for (const line of readFileSync(join(dir, f), 'utf8').split('\n')) {
    if (!line) continue;
    if (JSON.parse(line).args.some((a) => notJson(a))) { skipped++; continue; }
    seen.add(clean(line));
  }
}
// worker-env는 실제 환경을 기록하지 않는다. 가짜 환경만 Node 원본에 넣어 만든다.
const { workerEnv } = await import(pathToFileURL(join(root, 'scripts/parity/oracle/operator/worker-env.mjs')).href);
const names = ['PATH', 'Path', 'pathext', 'SystemRoot', 'TEMP', 'HOME', 'USERPROFILE', 'PROGRAMFILES(X86)', 'LC_ALL', 'PI_X', 'GIT_CONFIG_COUNT', 'TYPESAFE_API_KEY', 'ANTHROPIC_API_KEY', 'GH_TOKEN', 'NODE_OPTIONS', 'HARNESS_RUN_DIR', 'HARNESS_CLI_TRAP_LOG', 'FAKE_DIR', 'FAKE_X', 'MY_KEY', ''];
for (const pass of [undefined, '', 'FAKE_DIR', 'fake_*', ' MY_KEY , FAKE_DIR ', '*']) {
  for (let k = 0; k <= names.length; k += 1) {
    const env = Object.fromEntries(names.slice(0, k).map((n, i) => [n, `v${i}`]));
    if (pass !== undefined) env.HARNESS_WORKER_PASS_ENV = pass;
    seen.add(JSON.stringify({ module: 'operator/worker-env.mjs', fn: 'workerEnv', args: encode([env]), result: encode(workerEnv(env)) }));
  }
}
for (const row of envPassRows(root)) seen.add(row);
const lines = [...seen].sort();
writeFileSync(out, lines.join('\n') + '\n');
const byFn = {};
for (const l of lines) { const r = JSON.parse(l); byFn[r.fn] = (byFn[r.fn] ?? 0) + 1; }
process.stdout.write(`${lines.length}건: ${Object.entries(byFn).filter(([k]) => !k.startsWith('const:')).map(([k, v]) => `${k} ${v}`).join(', ')}, 상수 ${Object.keys(byFn).filter((k) => k.startsWith('const:')).length}개, JSON으로 옮길 수 없어 뺌 ${skipped}건\n`);
