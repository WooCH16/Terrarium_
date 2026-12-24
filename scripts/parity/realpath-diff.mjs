// guard의 realpath(링크·정션 우회 방지용 실제 경로 풀이)를 Node 판과 Rust 판에 같은 경로로 돌려 대조한다.
//   node scripts/parity/realpath-diff.mjs <realpath-probe 실행 파일>
// Node 판은 harness/guard.mjs의 realpath 함수를 그대로 옮긴 것이다(guard.mjs는 불러오면 바로 실행돼 가져올 수 없다).
import { mkdtempSync, mkdirSync, writeFileSync, symlinkSync, rmSync, existsSync, realpathSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve, dirname, basename } from 'node:path';
import { spawnSync } from 'node:child_process';

function realpath(p) {
  let cur = resolve(String(p));
  const rest = [];
  while (!existsSync(cur)) {
    const parent = dirname(cur);
    if (parent === cur) return String(p);
    rest.unshift(basename(cur));
    cur = parent;
  }
  return join(realpathSync.native(cur), ...rest);
}

const probe = process.argv[2];
if (!probe) { process.stderr.write('쓰임: node scripts/parity/realpath-diff.mjs <realpath-probe 실행 파일>\n'); process.exit(2); }

const root = mkdtempSync(join(tmpdir(), 'rp-'));
try {
  mkdirSync(join(root, 'Real', 'Sub'), { recursive: true });
  writeFileSync(join(root, 'Real', 'a.txt'), 'x');
  try { symlinkSync(join(root, 'Real'), join(root, 'link-junction'), 'junction'); } catch { /* 정션을 못 만들면 그 경우만 빠진다 */ }
  const r = root;
  const swapSlash = (s) => s.replace(/\\/g, '/');
  const cases = [
    r, join(r, 'Real'), join(r, 'REAL'), join(r, 'real', 'SUB'), join(r, 'Real', 'a.txt'), join(r, 'Real', 'nope.txt'), join(r, 'Real', 'nope', 'deeper', 'x.md'),
    join(r, 'link-junction'), join(r, 'link-junction', 'a.txt'), join(r, 'link-junction', 'new', 'file.md'), join(r, 'LINK-JUNCTION', 'sub'),
    join(r, 'Real', '..', 'Real', 'a.txt'), join(r, 'Real', 'Sub', '..', '..', 'Real'), join(r, 'Real', '.', 'a.txt'),
    swapSlash(join(r, 'Real', 'a.txt')), swapSlash(join(r, 'link-junction', 'zzz')), join(r, 'Real') + '\\', join(r, 'Real') + '/',
    join(r, 'Real', 'a.txt') + '.', join(r, 'Real', 'a.txt') + ' ', join(r, 'Real', 'a.txt') + ':stream',
    'relative/file.txt', './x', '../y', 'C:', 'C:foo', 'C:\\', 'C:/', '\\x', '/x', '\\\\server\\share\\x', '//server/share/x',
    'C:\\Windows\\..\\Windows\\System32', 'c:\\windows\\system32\\drivers\\etc\\hosts', 'C:\\nonexistent\\a\\b', 'undefined', '', '.',
  ];
  const got = spawnSync(probe, [], { input: cases.join('\n') + '\n', encoding: 'utf8' });
  if (got.status !== 0) { process.stderr.write(`probe 실패: ${got.stderr}\n`); process.exit(3); }
  const rustOut = got.stdout.split('\n');
  let bad = 0;
  cases.forEach((c, i) => {
    const want = realpath(c);
    const have = rustOut[i];
    // 정책은 이 값을 normPath(소문자·슬래시·정규화)한 뒤 쓴다. 두 가지를 다 본다.
    const norm = (s) => s.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
    const same = want === have;
    const sameNorm = norm(want) === norm(have);
    // 알려진 차이(정책 결과에 영향이 없다고 확인함, docs/checks/rust/rust-harness-after.md):
    //  - 점·공백으로 끝나는 이름: Windows는 같은 파일로 보지만 Node는 없는 파일로 보고 그대로 둔다. Rust는 실제 파일로 풀어 점·공백이 사라진다.
    //    정책(워커 보호 이름 검사)은 끝의 점·공백을 어차피 떼고 비교한다.
    //  - 드라이브 상대 경로('C:', 'C:foo'): Node는 환경 변수 '=C:'에 남은 옛 작업 폴더를 쓰고 Rust는 실제 현재 폴더를 쓴다.
    const known = /[. ]$/.test(c) || /^[a-zA-Z]:(?![\\/])/.test(c);
    if (!same && known) { process.stdout.write(`알려진 차이  입력=${JSON.stringify(c)}\n`); return; }
    if (!same) { bad += sameNorm ? 0 : 1; process.stdout.write(`${sameNorm ? '표기만 다름' : '다름'}  입력=${JSON.stringify(c)}\n    Node=${JSON.stringify(want)}\n    Rust=${JSON.stringify(have)}\n`); }
  });
  process.stdout.write(`경로 ${cases.length}개 중 정규화한 값이 다른 것 ${bad}개\n`);
  if (bad) process.exitCode = 1;
} finally { rmSync(root, { recursive: true, force: true }); }
