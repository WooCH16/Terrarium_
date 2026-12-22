// statusline 명령: Terrarium.exe --statusline <파일>의 터미널 줄과 파일(시각 `at` 제외)이 statusline-golden.json과 같은가.
// 창 프로그램이 파이프로 표준 출력을 내는지도 함께 본다. 기대값은 Electron 판(app/lib/statusline.mjs)이 낸 것이고,
// 그 파일이 있는 동안에는 지금도 같은지 함께 본다.
//   node rust/shell/test/statusline.mjs <Terrarium.exe>
//   node rust/shell/test/statusline.mjs --freeze   (app/lib/statusline.mjs에서 기대값을 다시 만든다)
import { mkdtempSync, readFileSync, rmSync, existsSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const freeze = process.argv.includes('--freeze');
const exe = resolve(process.argv[2] ?? '').replace(/\\/g, '/');
const script = join(root, 'app', 'lib', 'statusline.mjs').replace(/\\/g, '/');
const goldenFile = join(here, 'statusline-golden.json');
const dir = mkdtempSync(join(tmpdir(), 'terrarium-status-')).replace(/\\/g, '/');
const inputs = [
  // 'null'은 넣지 않는다: 원본이 j.model에서 죽는다(Rust는 기본 줄을 낸다). Claude Code는 객체만 보낸다
  '', '{', '{}', '[]',
  JSON.stringify({ model: { display_name: 'Claude 모델' }, version: '2.1.295', rate_limits: { five_hour: { used_percentage: 12.5, resets_at: 1797500000 }, seven_day: { used_percentage: 0.49 } }, context_window: { used_percentage: 33.5 } }),
  JSON.stringify({ model: { display_name: 5 }, version: null, rate_limits: { five_hour: { used_percentage: '1' }, seven_day: { used_percentage: 99.5, resets_at: 'x' } }, context_window: {} }),
];
// Claude Code가 부르는 것처럼 셸을 거쳐 부른다(Git bash, cmd)
const shells = [['cmd', (c) => ['cmd.exe', ['/d', '/s', '/c', `"${c}"`], { windowsVerbatimArguments: true }]], ['bash', (c) => ['C:/Program Files/Git/bin/bash.exe', ['-c', c], {}]]];
const run = (make, input, command, file) => {
  const [bin, args, options] = make(command);
  const r = spawnSync(bin, args, { input, encoding: 'utf8', timeout: 30000, ...options });
  assert.equal(r.status, 0, r.stderr);
  const { at, ...snap } = JSON.parse(readFileSync(file, 'utf8'));
  assert.ok(!Number.isNaN(Date.parse(at)));
  return { line: r.stdout, snap };
};
const original = (make, input, i) => run(make, input, `node "${script}" "${dir}/node-${i}.json"`, `${dir}/node-${i}.json`);
let n = 0;
try {
  if (freeze) {
    const rows = inputs.map((input, i) => ({ input, ...original(shells[0][1], input, i) }));
    writeFileSync(goldenFile, `${JSON.stringify(rows, null, 2)}\n`);
    console.log(`statusline 기대값 ${rows.length}건을 만들었습니다`);
  } else {
    const golden = JSON.parse(readFileSync(goldenFile, 'utf8'));
    assert.deepEqual(golden.map((g) => g.input), inputs, '기대값의 입력이 시험의 입력과 다르다');
    for (const [shell, make] of shells) {
      if (shell === 'bash' && !existsSync('C:/Program Files/Git/bin/bash.exe')) continue;
      for (const [i, { input, line, snap }] of golden.entries()) {
        if (existsSync(script)) assert.deepEqual(original(make, input, i), { line, snap }, `${shell} 입력 ${i}: 원본이 기대값과 다르다`);
        assert.deepEqual(run(make, input, `"${exe}" --statusline "${dir}/rust-${shell}-${i}.json"`, `${dir}/rust-${shell}-${i}.json`), { line, snap }, `${shell} 입력 ${i}`);
        n += 1;
      }
    }
    console.log(`statusline ${n}건이 기대값과 같음${existsSync(script) ? '(원본과도 같음)' : ''}`);
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
