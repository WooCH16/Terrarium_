// Node 판이 만든 무작위 대조 입력과 기대값을 저장소에 얼려 둔다(rust/tests/golden/). cargo test가 Node 없이 재생한다.
//   node scripts/parity/freeze-golden.mjs [--check] [--only <파일 이름>]
// --only는 그 파일만 만들고(또는 대조하고) manifest의 다른 항목은 그대로 둔다.
// fn-app.jsonl은 app/lib(Electron 판)를 원본으로 만든다. app/lib를 지운 뒤에는 다시 만들 수 없고, 얼린 것이 기준이다.
// 만들 때만 Node가 필요하다(기대값은 Node 원본이 계산한다). --check는 저장된 파일이 지금 Node 원본이 만든 것과 같은지 대조만 한다.
// --check는 파일을 만든 컴퓨터에서만 의미가 있다(함수 무작위 입력 일부가 그 컴퓨터의 환경 변수를 담아, 다른 컴퓨터에서는 다르게 만들어진다). CI에는 넣지 않는다.
// 얼리는 것: 판정 변형 전부(16,565건, 시드 1), 함수 무작위 가운데 함수마다 같은 간격으로 뽑은 표본(함수당 150건 이하).
// 얼리지 못한 것(실행 폴더 파일이나 임시 경로가 입력에 들어 있어 옮길 수 없음): 설정·흐름·파일·프로세스·사전 점검 무작위. 이들은 Node 기준 그대로 run-all이 돌린다.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import os, { tmpdir } from 'node:os';
import { dirname, join, parse } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const out = join(root, 'rust', 'tests', 'golden');
const data = join(here, 'data');
const PER_FN = 150;
const check = process.argv.includes('--check');
const only = process.argv.includes('--only') ? process.argv[process.argv.indexOf('--only') + 1] : null;

// 작업 폴더는 드라이브 루트(C:\)로 고정한다. "/c" 같은 경로가 현재 드라이브에 따라 C:/c 또는 D:/c로 풀려서, 다른 컴퓨터(CI 러너는 D:)에서 재생하면 달라진다.
// cargo 시험(rust/tests/golden.rs)도 같은 루트에서 구현을 띄운다.
const run = (script, ...argv) => execFileSync(process.execPath, [join(here, script), ...argv], { cwd: parse(root).root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
// 일부 입력은 이 컴퓨터의 환경 변수(사용자 이름·컴퓨터 이름이 든 경로)를 그대로 담는다. 공개 저장소에 둘 파일이라 가린다.
// 입력과 기대값을 같은 글자로 바꾸므로 재생 결과는 그대로이고, 아래 줄 수·해시와 Node 원본 대조(--check)가 그것을 지킨다.
const PRIVATE = [[os.userInfo().username, 'tester'], [os.hostname(), 'testhost']].filter(([s]) => s && s.length >= 4);
const scrub = (text) => PRIVATE.reduce((t, [s, to]) => t.replace(new RegExp(s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'gi'), to), text);
const lines = (file) => scrub(readFileSync(file, 'utf8')).split('\n').filter(Boolean);

// 함수마다 같은 간격으로 뽑는다(처음·끝을 포함해 입력 모양이 한쪽으로 치우치지 않게).
function sample(rows) {
  const groups = new Map();
  rows.forEach((line, i) => {
    const r = JSON.parse(line);
    const key = `${r.module}:${r.fn}`;
    (groups.get(key) ?? groups.set(key, []).get(key)).push(i);
  });
  const keep = new Set();
  for (const idx of groups.values()) {
    if (idx.length <= PER_FN) { idx.forEach((i) => keep.add(i)); continue; }
    for (let k = 0; k < PER_FN; k += 1) keep.add(idx[Math.round((k * (idx.length - 1)) / (PER_FN - 1))]);
  }
  return rows.filter((_, i) => keep.has(i));
}

const work = mkdtempSync(join(tmpdir(), 'golden-'));
try {
  const file = (n) => join(work, n);
  // run-all.mjs와 같은 시드·개수(전체 모드)
  const makers = {
    'policy-variants.jsonl': ['policy', () => { run('fuzz-policy.mjs', join(data, 'policy-corpus.jsonl'), '--n', '20000', '--out', file('p.jsonl')); return lines(file('p.jsonl')); }],
    'fn-leaf.jsonl': ['fn', () => { run('fuzz-fn.mjs', '1', '3000', file('f.jsonl')); return sample(lines(file('f.jsonl'))); }],
    'fn-ask.jsonl': ['fn', () => { run('fuzz-ask.mjs', file('a.jsonl'), '30000'); return sample(lines(file('a.jsonl'))); }],
    'fn-merge.jsonl': ['fn', () => { run('fuzz-merge.mjs', file('m.jsonl'), '6000'); return sample(lines(file('m.jsonl'))); }],
    'fn-run.jsonl': ['fn', () => { run('fuzz-run.mjs', '1', '1500', file('r.jsonl')); return sample(lines(file('r.jsonl'))); }],
    'fn-app.jsonl': ['fn', () => { run('fuzz-app.mjs', file('app.jsonl'), '2000'); return sample(lines(file('app.jsonl'))); }],
  };
  if (only && !makers[only]) throw new Error(`--only: 모르는 파일 ${only}`);
  // 원본(app/lib)을 지운 뒤의 fn-app.jsonl은 다시 만들 수 없다: 파일과 manifest 항목을 그대로 둔다.
  const gone = existsSync(join(root, 'app', 'lib')) ? [] : ['fn-app.jsonl'];
  if (gone.includes(only)) throw new Error(`--only ${only}: 원본 app/lib가 없다(얼린 것이 기준)`);
  const manifest = only || gone.length ? JSON.parse(readFileSync(join(out, 'manifest.json'), 'utf8')) : {};
  mkdirSync(out, { recursive: true });
  for (const [name, [kind, make]] of Object.entries(makers)) {
    if (only && name !== only) continue;
    if (gone.includes(name)) { process.stdout.write(`건너뜀: ${name}(원본 app/lib가 없다)\n`); continue; }
    const rows = make();
    const text = `${rows.join('\n')}\n`;
    manifest[name] = { kind, rows: rows.length, sha256: createHash('sha256').update(text).digest('hex') };
    if (check) {
      const have = readFileSync(join(out, name), 'utf8');
      if (have !== text) { process.stderr.write(`다름: ${name}(저장된 것과 지금 Node 원본이 만든 것)\n`); process.exitCode = 1; }
    } else writeFileSync(join(out, name), text);
  }
  if (!check) writeFileSync(join(out, 'manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`);
  process.stdout.write(`${check ? '대조' : '저장'}: ${Object.entries(manifest).map(([n, m]) => `${n} ${m.rows}건`).join(', ')}\n`);
} finally {
  rmSync(work, { recursive: true, force: true });
}
