// docs/checks/rust/node-removal-inventory.md의 파일 표가 저장소의 JavaScript 파일과 정확히 같은지 본다(결정 8-77, 8-78).
// 대상: harness/ 아래 전부(시험·시험 자료는 글롭 행)와 scripts/parity/oracle/ 전부. 모든 파일이 정확히 한 행에 들어가야 하고 모든 행이 한 파일 이상을 가리켜야 한다.
// 파일을 더하거나 지우면 그 표(분류와 이유)를 같이 고쳐야 통과한다. 진입 파일이 실행 파일 없이 Node로 도는 길을 몰래 되살리는 일,
// 기준 구현이 harness/로 되돌아오는 일, 설치 파일에 실리는 파일이 실리지 않는 파일을 불러 쓰는 일을 막는 그물이기도 하다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const doc = readFileSync(join(repo, 'docs', 'checks', 'rust', 'node-removal-inventory.md'), 'utf8').replace(/\r\n/g, '\n');
const CLASSES = new Set(['진입', '기준', '연결', '시험 도구', '시험', 'Pi']);
const ORACLE = 'scripts/parity/oracle/';
const isJs = (f) => /\.(mjs|js|cjs)$/.test(f);

function tableRows() {
  const start = doc.indexOf('<!-- inventory:start -->');
  const end = doc.indexOf('<!-- inventory:end -->');
  assert.ok(start >= 0 && end > start, '표 표지(inventory:start/end)가 없다');
  return doc.slice(start, end).split('\n').filter((l) => /^\| `(harness|scripts)\//.test(l)).map((l) => {
    const [, file, cls, why] = l.split('|').map((c) => c.trim());
    return { file: file.replace(/`/g, ''), cls, why };
  });
}
// 글롭: ** = 폴더 경계 없이, * = 폴더 경계 안에서
const globRe = (g) => new RegExp(`^${g.replace(/[.+^${}()|[\]\\]/g, '\\$&').replace(/\*\*/g, '\u0000').replace(/\*/g, '[^/]*').replace(/\u0000/g, '.*')}$`);
const matches = (row, f) => (row.file.includes('*') ? globRe(row.file).test(f) : row.file === f);
const tracked = () => execFileSync('git', ['ls-files', 'harness', ORACLE], { cwd: repo, encoding: 'utf8' }).split('\n').filter((f) => f && isJs(f));

test('인벤토리 표는 harness/ 아래와 scripts/parity/oracle/ 아래 JavaScript 파일과 정확히 같다(모든 파일이 정확히 한 행, 모든 행이 한 파일 이상)', () => {
  const rows = tableRows();
  const files = tracked();
  const uncovered = files.filter((f) => !rows.some((r) => matches(r, f)));
  assert.deepEqual(uncovered, [], '저장소에는 있는데 표에 없는 파일(docs/checks/rust/node-removal-inventory.md에 분류와 이유를 적는다)');
  const doubled = files.filter((f) => rows.filter((r) => matches(r, f)).length > 1);
  assert.deepEqual(doubled, [], '표의 두 행 이상에 걸리는 파일');
  const empty = rows.filter((r) => !files.some((f) => matches(r, f))).map((r) => r.file);
  assert.deepEqual(empty, [], '표에는 있는데 저장소에 없는 파일(행)');
});

test('인벤토리 표의 분류는 정해진 여섯 가지이고 이유가 비어 있지 않다', () => {
  for (const r of tableRows()) {
    assert.ok(CLASSES.has(r.cls), `${r.file}: 알 수 없는 분류 "${r.cls}"`);
    assert.ok(r.why.length >= 10, `${r.file}: 이유가 없다`);
  }
});

test('Node 구현(기준)은 harness/ 밖 scripts/parity/oracle/에만 있고, harness/ 파일은 기준이 아니다', () => {
  for (const r of tableRows()) {
    if (r.cls === '기준') assert.ok(r.file.startsWith(ORACLE), `${r.file}: 기준 구현이 harness/에 있다`);
    else if (r.file.startsWith(ORACLE)) assert.equal(r.cls, '시험 도구', `${r.file}: 기준 폴더에 ${r.cls} 파일이 있다`);
    else assert.ok(r.file.startsWith('harness/'), `${r.file}: 위치가 harness/도 기준 폴더도 아니다`);
  }
});

test('진입 분류 파일에는 Node 실행 본문이 없다: 실행 파일만 부른다(runNative·runNativeGuard 말고 실행 로직이 없어야 한다)', () => {
  for (const r of tableRows().filter((x) => x.cls === '진입')) {
    const src = readFileSync(join(repo, r.file), 'utf8');
    const code = src.split(/\r?\n/).filter((l) => l.trim() && !l.trim().startsWith('//'));
    assert.ok(code.length <= 12, `${r.file}: 진입 파일이 ${code.length}줄이다(얇아야 한다)`);
    assert.match(src, /runNative(Guard)?\(/, `${r.file}: 실행 파일을 부르지 않는다`);
  }
});

// ---- 설치 파일 ----
// 설치 파일(scripts/build-shell.mjs의 skipped)이 거르는 것과 같은 규칙.
const shipped = (f) => {
  const parts = f.slice('harness/'.length).split('/');
  const name = parts.at(-1);
  return !(parts[0] === 'test' || parts[0] === 'bin' || parts[0] === 'e2e' || (parts[0] === 'stubs' && name.endsWith('.mjs')) || parts.includes('node_modules') || name === '.env' || name.startsWith('.env.') || name.endsWith('.log'));
};

test('설치 파일의 거르기 규칙이 시험의 규칙(test/·bin/·e2e/·stubs/*.mjs 제외)과 같다', () => {
  const shell = readFileSync(join(repo, 'scripts', 'build-shell.mjs'), 'utf8');
  for (const s of ["parts[0] === 'test'", "parts[0] === 'bin'", "parts[0] === 'e2e'", "parts[0] === 'stubs' && name.endsWith('.mjs')"]) assert.ok(shell.includes(s), `Rust 설치 파일 빌드가 (${s})를 거르지 않는다`);
});

test('설치 파일에 실리는 JavaScript의 상대 가져오기는 모두 설치 파일에 실리는 파일을 가리킨다(기준 구현·시험 도구가 설치 폴더에서 없는 파일을 찾는 일이 없다)', () => {
  const SPEC = /(?:\bfrom\s*|\bimport\s*\(\s*|\bimport\s+|\brequire\s*\(\s*)(['"])(\.{1,2}\/[^'"\n]*)\1/g;
  const bad = [];
  for (const f of tracked().filter((x) => x.startsWith('harness/') && shipped(x))) {
    const src = readFileSync(join(repo, f), 'utf8');
    for (const m of src.matchAll(SPEC)) {
      const t = normalize(join(dirname(f), m[2])).replace(/\\/g, '/');
      if (!t.startsWith('harness/')) { bad.push(`${f} -> ${t} (harness/ 밖)`); continue; }
      if (!existsSync(join(repo, t))) continue; // 동적으로 만든 경로 등은 여기서 판단하지 않는다
      if (!shipped(t)) bad.push(`${f} -> ${t} (설치 파일에 실리지 않는다)`);
    }
  }
  assert.deepEqual(bad, []);
});

test('진입 파일은 정션을 거친 경로로 불러도 실행 파일을 부른다(아무것도 하지 않고 0으로 끝나지 않는다)', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'entry-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const entries = tableRows().filter((x) => x.cls === '진입').map((r) => r.file);
  for (const f of entries) {
    mkdirSync(join(dir, 'real', dirname(f)), { recursive: true });
    copyFileSync(join(repo, f), join(dir, 'real', f));
  }
  // 실행 파일 대신 부른 명령만 적는 대역
  writeFileSync(join(dir, 'real', 'harness', 'native.mjs'), "import { writeSync } from 'node:fs';\nconst called = () => { writeSync(1, 'called'); return 7; };\nexport const runNative = called;\nexport const runNativeGuard = () => ({ kind: 'exit', code: called() });\n");
  symlinkSync(join(dir, 'real'), join(dir, 'link'), 'junction');
  assert.ok(entries.length >= 19, `${entries.length}`);
  const silent = entries.filter((f) => { const r = spawnSync(process.execPath, [join(dir, 'link', f)], { encoding: 'utf8' }); return r.stdout !== 'called' || r.status !== 7; });
  assert.deepEqual(silent, []);
});
