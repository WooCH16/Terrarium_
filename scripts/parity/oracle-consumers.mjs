// 기준 구현(scripts/parity/oracle/) 중 "남는 소비자"가 닿는 묶음과 닿지 않는 묶음(삭제 후보)을 가른다(결정 8-78, docs/checks/rust/node-removal-inventory.md).
//   node scripts/parity/oracle-consumers.mjs
// 남는 소비자 = 명령 시험(command-tests.mjs의 PORTED 시험 파일) + harness/test 밖의 모든 JS(대조 스크립트·앱·e2e·stubs·진입 파일) + 시험 도우미.
// 닿는다 = 소비자에서 상대 가져오기를 따라가거나 따옴표로 둘러싼 모듈 경로(예: load('operator/x.mjs'))를 쓰는 곳이 있다.
// 닿지 않는 기준 구현은 자기 함수 시험(harness/test/*.test.mjs)만 불러 쓴다. 그 시험에 대응하는 Rust 시험이 생기기 전에는 지우지 않는다.
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const ORACLE = 'scripts/parity/oracle/';
const git = (...a) => execFileSync('git', a, { cwd: repo, encoding: 'utf8', maxBuffer: 1 << 28 }).split('\n').filter(Boolean);
const files = git('ls-files').filter((f) => /\.(mjs|js|cjs)$/.test(f) && !f.startsWith('rust/target') && !/(^|\/)node_modules\//.test(f));
const cmd = readFileSync(join(repo, 'scripts/parity/command-tests.mjs'), 'utf8');
const ported = [...new Set([...cmd.matchAll(/'([A-Za-z0-9_.-]+\.test\.mjs)'/g)].map((m) => `harness/test/${m[1]}`))].filter((f) => files.includes(f));
const oracle = files.filter((f) => f.startsWith(ORACLE));
const SPEC = /(?:\bfrom\s*|\bimport\s*\(\s*|\bimport\s+)(['"])(\.{1,2}\/[^'"\n]*)\1/g;
const tails = new Map(oracle.map((f) => [f, f.slice(ORACLE.length)]));
const roots = files.filter((f) => !f.startsWith(ORACLE) && f !== 'scripts/parity/oracle-consumers.mjs' && (!/^harness\/test\/[^/]+\.test\.mjs$/.test(f) || ported.includes(f)));
const importsOf = (f) => {
  const src = readFileSync(join(repo, f), 'utf8');
  const out = new Set();
  for (const m of src.matchAll(SPEC)) { const t = normalize(join(dirname(f), m[2])).replace(/\\/g, '/'); if (existsSync(join(repo, t))) out.add(t); }
  for (const [o, tail] of tails) if (src.includes(`'${tail}'`) || src.includes(`"${tail}"`)) out.add(o);
  return out;
};
const seen = new Set();
const queue = [];
const via = new Map();
for (const r of roots) for (const t of importsOf(r)) if (tails.has(t) && !seen.has(t)) { seen.add(t); queue.push(t); via.set(t, r); }
while (queue.length) { const f = queue.shift(); for (const t of importsOf(f)) if (tails.has(t) && !seen.has(t)) { seen.add(t); queue.push(t); via.set(t, f); } }
const cand = oracle.filter((f) => !seen.has(f));
console.log(`명령 시험 파일 ${ported.length}개, 소비자 뿌리 ${roots.length}개`);
console.log(`기준 구현 ${oracle.length}개 중 남는 소비자가 닿는 것 ${seen.size}개, 닿지 않는 것(삭제 후보) ${cand.length}개`);
for (const c of cand) console.log(`후보: ${c.slice(ORACLE.length)}`);
// --who: 기준 구현마다 직접 가져오는 파일을 모두 보인다(--reached의 "<-"는 처음 닿은 한 곳뿐이다). 소비자가 비는 묶음이 삭제 차례다.
if (process.argv.includes('--who')) {
  const direct = new Map(oracle.map((f) => [f, []]));
  // 명령 시험이 아닌 함수 시험(harness/test/*.test.mjs)도 소비자로 센다: 모듈을 지우면 그 시험도 함께 고쳐야 한다(8-79: config·evidence-names 시험이 run-reviewer를 불러 CI가 깨졌다).
  const everyone = files.filter((f) => !f.startsWith(ORACLE) && f !== 'scripts/parity/oracle-consumers.mjs');
  for (const f of [...everyone, ...oracle]) for (const t of importsOf(f)) if (direct.has(t) && t !== f) direct.get(t).push(f.startsWith(ORACLE) ? `oracle:${f.slice(ORACLE.length)}` : f);
  for (const [f, who] of direct) console.log(`${f.slice(ORACLE.length)}: ${who.length ? who.join(', ') : '(없음)'}`);
}
if (process.argv.includes('--reached')) for (const f of [...seen].sort()) console.log(`닿음: ${f.slice(ORACLE.length)}  <- ${via.get(f)}`);
