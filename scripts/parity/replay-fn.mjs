// 함수 코퍼스(한 줄에 {module,fn,args,result|error})를 구현에 재생해 같은지 본다.
//   node scripts/parity/replay-fn.mjs <코퍼스> [--cmd "<실행 파일>"]   (cmd가 없으면 Node 원본으로 재생해 코퍼스를 검증한다)
// cmd 프로토콜: 표준입력에 코퍼스 줄, 표준출력에 {"result":…} 또는 {"error":"…"} 한 줄씩.
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { join, dirname } from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { encode } from './fn-encode.mjs';
import { harnessModule } from './module-path.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const [file, ...rest] = process.argv.slice(2);
const cmd = rest[0] === '--cmd' ? rest[1] : null;
// --loose: 오류 문장 끝의 괄호 설명(운영체제·JSON 파서가 쓴 말)은 구현마다 다르므로 지우고 비교한다.
const loose = rest.includes('--loose');
const trim = (o) => (loose && typeof o?.error === 'string' ? { error: o.error.replace(/ ?\([^()]*(\([^()]*\))?[^()]*\)\.?$/, '') } : o);
const lines = readFileSync(file, 'utf8').split('\n').filter(Boolean);
const rows = lines.map((l) => JSON.parse(l));
const decode = (v) => {
  if (v === null || typeof v !== 'object') return v;
  if (v.$u) return undefined;
  if (v.$n) return Number(v.$n);
  return Array.isArray(v) ? v.map(decode) : Object.fromEntries(Object.entries(v).map(([k, x]) => [k, decode(x)]));
};

let outputs;
if (cmd) {
  const r = spawnSync(cmd, [], { input: lines.join('\n') + '\n', encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
  if (r.status !== 0) { process.stderr.write(`구현이 실패했다: ${r.status} ${r.stderr.slice(0, 500)}\n`); process.exit(2); }
  outputs = r.stdout.split('\n').filter(Boolean).map((l) => JSON.parse(l));
} else {
  outputs = [];
  for (const row of rows) {
    const mod = await import(pathToFileURL(harnessModule(root, row.module)).href);
    if (row.fn.startsWith('const:')) { outputs.push({ result: encode(mod[row.fn.slice(6)]) }); continue; }
    try { outputs.push({ result: encode(mod[row.fn](...decode(row.args))) }); } catch (e) { outputs.push({ error: String(e?.message ?? e) }); }
  }
}
// Rust 문자열에는 짝 없는 서로게이트가 있을 수 없어 U+FFFD가 된다. 비교할 때 양쪽을 같게 맞춘다.
const wellFormed = (v) => (typeof v === 'string' ? v.toWellFormed() : Array.isArray(v) ? v.map(wellFormed) : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, wellFormed(x)])) : v);
let bad = 0;
const byFn = {};
rows.forEach((row, i) => {
  const want = 'error' in row ? { error: row.error } : { result: row.result };
  const k = `${row.module}:${row.fn}`;
  byFn[k] = (byFn[k] ?? 0) + 1;
  if (!isDeepStrictEqual(wellFormed(trim(outputs[i])), wellFormed(trim(want)))) {
    if (bad++ < 8) process.stdout.write(`다름 ${k} 인자=${JSON.stringify(row.args).slice(0, 160)}\n  원본 ${JSON.stringify(want).slice(0, 200)}\n  구현 ${JSON.stringify(outputs[i]).slice(0, 200)}\n`);
  }
});
process.stdout.write(`함수 코퍼스 ${rows.length}건 중 같음 ${rows.length - bad}, 다름 ${bad} (함수 ${Object.keys(byFn).length}개)\n`);
if (bad) process.exitCode = 1;
