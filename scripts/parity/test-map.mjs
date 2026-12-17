// 시험 파일마다 "Rust로 바꿀 때 어떻게 다룰지"를 분류해 표(마크다운)로 낸다. 대응표의 뼈대다.
//   node scripts/parity/test-map.mjs [--json]
// 분류(한 파일에 하나, 위에서 먼저 맞는 것):
//   앱      app/test: Electron 앱 시험. 2-a에서는 하네스 실행 파일만 바뀌므로 그대로 두고 앱 시험이 계속 통과하는지만 본다.
//   남김    저장소 도구·문서·구조를 보는 시험(하네스의 동작이 아님). Node 그대로 둔다.
//   판정    안전장치 판정(policy·profiles)을 부르는 시험. 판정 호출은 코퍼스 재생으로 Rust와 대조하고, 나머지 단언은 Rust 단위 시험으로 옮긴다.
//   명령    스크립트를 명령으로 실행해 종료 코드·출력을 보는 시험. 실행 파일 경로만 바꿔 같은 시험을 Rust에도 돌린다.
//   함수    모듈 함수를 직접 가져와 부르는 시험. Rust 단위 시험으로 다시 쓴다.
import { readdirSync, readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');

const KEEP = new Set([
  'bench-run-timing', 'changed-tests', 'links', 'operator-docs', 'reviewer-doc', 'worker-doc', 'skills', 'third-party', 'rust-licenses',
  'merge-queue', 'bundle-pr', 'issue-flow-skill', 'test-runner', 'claude-md-excludes', 'evidence-names', 'setup-workflows', 'workflows',
]);

export function classify(dir, name, src) {
  const base = name.replace(/\.test\.(mjs|js|cjs)$/, '');
  if (dir === 'app/test') return '앱';
  if (KEEP.has(base)) return '남김';
  if (/from '\.\.\/(operator\/profiles|policy)\.mjs'/.test(src)) return '판정';
  if (/(spawnSync|execFileSync)\([^)]*(guard|setup|preflight|verify|stub)[\w-]*\.mjs/.test(src) || /'(guard|setup|preflight|verify|advisor-stub|operator-stub)\.mjs'/.test(src)) return '명령';
  return '함수';
}

export function inventory() {
  const rows = [];
  for (const d of ['harness/test', 'app/test']) {
    let files = [];
    try { files = readdirSync(join(root, d)).filter((f) => /\.test\.(mjs|js|cjs)$/.test(f)); } catch { continue; }
    for (const f of files.sort()) {
      const src = readFileSync(join(root, d, f), 'utf8');
      rows.push({
        dir: d, file: f, lines: src.split('\n').length, tests: (src.match(/^\s*test\(/gm) ?? []).length,
        kind: classify(d, f, src),
        modules: [...new Set([...src.matchAll(/from\s+'(\.\.?\/[^']+)'/g)].map((m) => m[1].replace(/^(\.\.\/)+/, '').replace(/^\.\//, '')))].filter((m) => !/^test\/helpers|^node:/.test(m)),
      });
    }
  }
  return rows;
}

function main() {
  const rows = inventory();
  if (process.argv.includes('--json')) { process.stdout.write(JSON.stringify(rows, null, 1) + '\n'); return; }
  const kinds = ['판정', '명령', '함수', '남김', '앱'];
  const sum = (k, f) => rows.filter((r) => r.kind === k).reduce((a, r) => a + r[f], 0);
  const out = ['| 분류 | 파일 | 시험 | 줄 |', '|---|---|---|---|'];
  for (const k of kinds) out.push(`| ${k} | ${rows.filter((r) => r.kind === k).length} | ${sum(k, 'tests')} | ${sum(k, 'lines')} |`);
  out.push(`| **합계** | ${rows.length} | ${rows.reduce((a, r) => a + r.tests, 0)} | ${rows.reduce((a, r) => a + r.lines, 0)} |`, '');
  for (const k of kinds) {
    out.push(`### ${k}`, '', '| 파일 | 시험 | 줄 | 부르는 모듈 |', '|---|---|---|---|');
    for (const r of rows.filter((x) => x.kind === k).sort((a, b) => b.lines - a.lines)) out.push(`| \`${r.dir}/${r.file}\` | ${r.tests} | ${r.lines} | ${r.modules.map((m) => `\`${m}\``).join(', ') || '-'} |`);
    out.push('');
  }
  process.stdout.write(out.join('\n'));
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
