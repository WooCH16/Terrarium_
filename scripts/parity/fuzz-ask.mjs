// pi-ask.js의 판별 함수를 무작위 입력으로 불러 함수 코퍼스 형식으로 낸다. Rust(port/ask.rs)와 두 벌이 어긋나면 여기서 걸린다.
//   node scripts/parity/fuzz-ask.mjs <출력 파일> [건수]
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const ask = await import(pathToFileURL(join(root, 'harness/worker/pi-ask.js')).href);
const out = process.argv[2];
const count = Number(process.argv[3] ?? 30000);

let seed = 9973;
const rand = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
const pick = (a) => a[rand(a.length)];
const some = (a, max) => Array.from({ length: rand(max) }, () => pick(a));

const BINS = ['npm', 'NPM.cmd', 'pnpm', 'bun', 'yarn', 'cargo', 'poetry', 'gem', 'composer', 'conda', 'go', 'pip', 'pip3', 'Pip.exe', 'python', 'python3', 'py', 'uv', 'dotnet', 'rm', 'del', 'erase', 'rmdir', 'rd', 'unlink', 'Remove-Item', 'ri', 'git', 'ls', 'echo', 'node', 'constructor', 'toString', '__proto__',
  'C:\\tools\\npm.cmd', '/usr/bin/pip', './yarn', 'C:npm', 'npm/', 'npm\\', '"npm"', "'npm'", '"C:\\Program Files\\nodejs\\npm.cmd"', 'npm.bat', 'npm.ps1', 'npm.sh', 'npm.exe.exe', 'ＮＰＭ'];
const WORDS = ['"a;b"', "'x | y'", '"a\nb"', '"a\\";b"', '"a`";b"', 'c\\;d', 'e`|f', '"', "'", '"C:\\d;\\"', '한;글', '"a&b"', 'a&b', "'x & y'", 'install', 'i', 'add', 'isntall', 'get', 'require', 'rm', 'package', 'test', '-m', 'pip', '-r', 'req.txt', '-e', '.', '-t', '--target', '-D', '--save-dev', 'lodash', '"a b"', "'x'", '""', '-', 'tests/a.js', 'test', 'src\\__tests__\\x.ts', 'spec', 'a.test.mjs', 'A.SPEC.TS', 'x_test.go', 'test_x.py', 'TEST_X.PY', 'testing/a', 'latest', 'contest.js', '__TESTS__', 'ſpecs/a', 'x.ｔest.js', 'VAR=1', 'run', 'build', '\\', 'a\r', 'b\u2028c'];
const PRE = ['', '', '', 'sudo ', '& ', 'CI=1 ', 'A=b B="c d" ', 'sudo sudo ', '1X=2 '];
const GAP = [' ', ' ', ' ', '  ', '\t', '\u00a0', '\ufeff', '\u0085', '\u3000', '\u2028', '\r', '\v', '\f', '\u180e', '\u200b'];
const JOIN = [' && ', ' || ', '; ', ' | ', '\n', ' & ', '&&', '\r\n', ' ; ; ', '&', ' 2>&1 ', ' &> ', '>&', '&&& '];
const segment = () => pick(PRE) + pick(BINS) + some(WORDS, 6).map((w) => pick(GAP) + w).join('');
const plain = () => Array.from({ length: 1 + rand(3) }, segment).join(pick(JOIN));
// 다른 셸에 통째로 넘기거나 묶은 명령. 겹쳐서도 만든다
const WRAP = [['bash -c "', '"'], ["sh -lc '", "'"], ['bash -c -l "', '"'], ['bash run.sh ', ''], ['powershell -NoProfile -Command "', '"'], ['pwsh -ExecutionPolicy Bypass ', ''], ['powershell -File a.ps1 ', ''], ['PowerShell.exe -c "& { ', ' }"'], ['cmd /c ', ''], ['cmd.exe /d /s /c "', '"'], ['cmd //K"', '"'], ['cmd /s/c ', ''], ['wsl -- ', ''], ['env A=1 ', ''], ['eval "', '"'], ['iex \'', '\''], ['Invoke-Expression ', ''], ['(', ')'], ['$(', ')'], ['{ ', '; }'], ['echo `', '`'], ['bash -c "', '" _ tests/a.js']];
const command = (deep = 0) => { if (deep > 4 || rand(3) > 0) return plain(); const [a, b] = pick(WRAP); return `${rand(4) === 0 ? `${segment()}${pick(JOIN)}` : ''}${a}${command(deep + 1)}${b}`; };

const rows = [];
const add = (fn, args) => {
  const sent = JSON.parse(JSON.stringify(args));
  try { rows.push(JSON.stringify({ module: 'worker/pi-ask.js', fn, args: encode(sent), result: encode(ask[fn](...structuredClone(sent))) })); } catch (e) { rows.push(JSON.stringify({ module: 'worker/pi-ask.js', fn, args: encode(sent), error: String(e?.message ?? e) })); }
};

const KEYS = ['dependencies', 'devDependencies', 'peerDependencies', 'optionalDependencies', 'name', 'scripts', 'Dependencies', 'depend\\u0065ncies', '__proto__'];
const NAMES = ['a', 'b', 'lodash', '0', '1', '01', '10', '2', '4294967295', '-1', '한글', '__proto__', 'constructor', '\\u0061'];
const SCALARS = ['1', '-0', '1e400', '1E+2', '0.5', 'true', 'null', '"x"', '""', '"\\ud800"', '"\\"q"', '[]', '{}', '[1,2]', '"ab"', 'NaN', '01', '1.', '.5', '+1', "'x'", 'undefined'];
const ws = () => pick(['', '', ' ', '\n', '\t', '\r\n', '\u00a0', '\ufeff']).replace(/[\u00a0\ufeff]/, (c) => (rand(20) === 0 ? c : ''));
const object = (entries) => `{${ws()}${entries.map(([k, v]) => `"${k}"${ws()}:${ws()}${v}`).join(`,${ws()}`)}${rand(40) === 0 ? ',' : ''}${ws()}}`;
const depValue = () => (rand(6) === 0 ? pick(SCALARS) : object(some(NAMES, 4).map((n) => [n, pick(SCALARS.slice(0, 9))])));
const manifest = () => {
  if (rand(25) === 0) return pick(['', 'x', '[]', '1', '"abc"', 'null', '{', '{}{}', '\ufeff{}', `{"a":${'['.repeat(300)}${']'.repeat(300)},"dependencies":{"deep":"1"}}`, '/*c*/{}']);
  const text = object(Array.from({ length: rand(5) }, () => { const k = pick(KEYS); return [k, depValue()]; }));
  return rand(30) === 0 ? text.slice(0, rand(text.length + 1)) : text;
};

for (let i = 0; i < count; i++) {
  add('classifyCommand', [rand(50) === 0 ? pick([null, 5, true, ['npm i x'], {}]) : command()]);
  if (i % 3 === 0) add('addedDependencies', [pick(['package.json', 'C:\\a\\package.json', 'a/Package.JSON', 'package.json.', 'package.json::$DATA', 'x.json', 'package.json\\', 'C:package.json']), rand(8) === 0 ? null : manifest(), manifest()]);
}
const answers = [{}, { none: true }, { limit: true }, { answer: '허용' }, { answer: '\n\n  허용: 된다' }, { answer: '거부\n허용' }, { answer: '불허용' }, { answer: '\ufeff허용' }, { answer: '\u0085허용' }, { answer: '' }, { answer: ' ' }, { answer: '\r\n허용' }, { answer: '\r허용' }];
for (const r of answers) {
  add('allowed', [r]);
  add('toolText', [r, 3]);
  for (const found of ['새 외부 패키지 설치: 워커가 x', '콜론 없음', ':']) add('refusal', [found, r]);
}
add('permissionQuestion', ['기존 시험 지우기: rm a.test.js']);
add('commandFound', [{ category: '새 외부 패키지 설치', command: 'npm i a' }]);
add('dependencyFound', ['package.json', ['a', 'b']]);
writeFileSync(out, rows.join('\n') + '\n');
process.stdout.write(`${rows.length}건\n`);
