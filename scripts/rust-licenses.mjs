// 배포 파일에 정적으로 들어가는 Rust 크레이트의 라이선스 고지(rust/THIRD_PARTY_LICENSES.txt)를 만든다.
// Cargo.lock이 바뀌면 다시 만든다(harness/test/rust-licenses.test.mjs가 잡는다). cargo가 PATH에 있어야 한다.
//   node scripts/rust-licenses.mjs
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..');
const TARGET = 'x86_64-pc-windows-gnu';
// 소스를 고치지 않고 써도 조건 없이 함께 배포할 수 있는 것들. 이 밖의 라이선스만 있는 크레이트가 생기면 멈춘다.
const PERMISSIVE = new Set(['MIT', 'MIT-0', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', 'Unicode-3.0', 'Unicode-DFS-2016', '0BSD', 'Unlicense', 'CC0-1.0', 'BSL-1.0']);
const read = (path) => readFileSync(path, 'utf8').replace(/\r\n/g, '\n').trim();
export const lockHash = (path) => createHash('sha256').update(read(path)).digest('hex');
export const LOCKS = ['rust/Cargo.lock', 'rust/shell/Cargo.lock'];

// SPDX 식이 허용 목록만으로 만족되는가: OR는 하나, AND는 모두
const allowed = (expression) => expression.replace(/\//g, ' OR ').split(/\s+AND\s+/).every((part) => part.replace(/[()]/g, '').split(/\s+OR\s+/).some((id) => PERMISSIVE.has(id.replace(/ WITH .*/, ''))));

function shipped(dir) {
  const meta = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--locked', '--filter-platform', TARGET], { cwd: join(repo, dir), encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set();
  const visit = (id) => {
    if (seen.has(id)) return;
    seen.add(id);
    // 빌드 때만 쓰는 것(build-dependencies, dev-dependencies)은 배포 파일에 들어가지 않는다
    for (const dep of nodes.get(id).deps) if (dep.dep_kinds.some((k) => k.kind === null)) visit(dep.pkg);
  };
  visit(meta.resolve.root);
  return meta.packages.filter((p) => seen.has(p.id) && p.source !== null);
}

function main() {
  const crates = new Map();
  for (const dir of ['rust', 'rust/shell']) for (const p of shipped(dir)) crates.set(`${p.name} ${p.version}`, p);
  const texts = new Map();
  const rows = [];
  const bare = [];
  for (const [name, p] of [...crates].sort(([a], [b]) => a.localeCompare(b))) {
    const license = p.license ?? `(파일) ${p.license_file}`;
    if (!p.license || !allowed(p.license)) throw new Error(`허용 목록에 없는 라이선스: ${name} ${license}. 확인하고 PERMISSIVE를 고치거나 크레이트를 빼세요.`);
    rows.push(`${name} — ${license} — ${p.repository ?? ''}`.trimEnd());
    const dir = dirname(p.manifest_path);
    const files = readdirSync(dir).filter((f) => /^(licen[cs]e|copying|copyright|notice|unlicense)/i.test(f) && statSync(join(dir, f)).isFile()).sort();
    if (!files.length) bare.push(`${name} — ${license} — ${p.authors.join(', ')}`);
    for (const file of files) {
      const body = read(join(dir, file));
      const key = createHash('sha256').update(body.replace(/\s+/g, ' ')).digest('hex');
      if (!texts.has(key)) texts.set(key, { body, users: [] });
      texts.get(key).users.push(`${name} (${file})`);
    }
  }
  // 크레이트 밖의 것: Rust 표준 라이브러리, MinGW-w64 런타임, WebView2Loader.dll(SDK 버전이 바뀌면 rust/licenses/webview2.txt도 바꾼다)
  const others = readdirSync(join(repo, 'rust', 'licenses')).sort().map((f) => read(join(repo, 'rust', 'licenses', f)));
  const rule = '='.repeat(80);
  const out = [
    'Terrarium의 실행 파일(Terrarium.exe, terrarium-harness.exe)에 함께 들어간 Rust 라이브러리와 WebView2Loader.dll의 라이선스.',
    'Licenses of the Rust libraries built into Terrarium.exe and terrarium-harness.exe, and of WebView2Loader.dll.',
    'scripts/rust-licenses.mjs가 만든 파일입니다. 손으로 고치지 않습니다.',
    ...LOCKS.map((l) => `${l} sha256 ${lockHash(join(repo, l))}`),
    '', rule, `크레이트 ${rows.length}개`, rule, ...rows,
    ...(bare.length ? ['', rule, '배포 꾸러미에 라이선스 파일이 없는 크레이트(위의 식별자에 따른 표준 문구가 아래에 있음)', rule, ...bare] : []),
    ...[...texts.values()].flatMap((t) => ['', rule, ...t.users, rule, t.body]),
    ...others.flatMap((body) => ['', rule, body]),
    '',
  ];
  writeFileSync(join(repo, 'rust', 'THIRD_PARTY_LICENSES.txt'), out.join('\n'));
  console.log(`rust/THIRD_PARTY_LICENSES.txt: 크레이트 ${rows.length}개, 글 ${texts.size}개, 라이선스 파일 없는 것 ${bare.length}개`);
  for (const b of bare) console.log(`  ${b}`);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === join(process.argv[1])) main();
