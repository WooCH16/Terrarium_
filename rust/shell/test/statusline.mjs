// statusline 명령의 대조: node app/lib/statusline.mjs <파일> 과 Terrarium.exe --statusline <파일>에 같은 입력을 준다.
//   node rust/shell/test/statusline.mjs <Terrarium.exe>
// 터미널에 찍는 줄과 파일(시각 `at` 제외)이 같아야 한다. 창 프로그램이 파이프로 표준 출력을 내는지도 함께 본다.
import { mkdtempSync, readFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const exe = resolve(process.argv[2] ?? '').replace(/\\/g, '/');
const script = join(root, 'app', 'lib', 'statusline.mjs').replace(/\\/g, '/');
const dir = mkdtempSync(join(tmpdir(), 'terrarium-status-')).replace(/\\/g, '/');
const inputs = [
  // 'null'은 넣지 않는다: 원본이 j.model에서 죽는다(Rust는 기본 줄을 낸다). Claude Code는 객체만 보낸다
  '', '{', '{}', '[]',
  JSON.stringify({ model: { display_name: 'Claude 모델' }, version: '2.1.295', rate_limits: { five_hour: { used_percentage: 12.5, resets_at: 1797500000 }, seven_day: { used_percentage: 0.49 } }, context_window: { used_percentage: 33.5 } }),
  JSON.stringify({ model: { display_name: 5 }, version: null, rate_limits: { five_hour: { used_percentage: '1' }, seven_day: { used_percentage: 99.5, resets_at: 'x' } }, context_window: {} }),
];
// Claude Code가 부르는 것처럼 셸을 거쳐 부른다(Git bash, cmd)
const shells = [['cmd', (c) => ['cmd.exe', ['/d', '/s', '/c', `"${c}"`], { windowsVerbatimArguments: true }]], ['bash', (c) => ['C:/Program Files/Git/bin/bash.exe', ['-c', c], {}]]];
let n = 0;
try {
  for (const [shell, make] of shells) {
    if (shell === 'bash' && !existsSync('C:/Program Files/Git/bin/bash.exe')) continue;
    for (const [i, input] of inputs.entries()) {
      const run = (command, file) => {
        const [bin, args, options] = make(command);
        const r = spawnSync(bin, args, { input, encoding: 'utf8', timeout: 30000, ...options });
        assert.equal(r.status, 0, r.stderr);
        const { at, ...snap } = JSON.parse(readFileSync(file, 'utf8'));
        assert.ok(!Number.isNaN(Date.parse(at)));
        return { line: r.stdout, snap };
      };
      const a = run(`node "${script}" "${dir}/node-${shell}-${i}.json"`, `${dir}/node-${shell}-${i}.json`);
      const b = run(`"${exe}" --statusline "${dir}/rust-${shell}-${i}.json"`, `${dir}/rust-${shell}-${i}.json`);
      assert.deepEqual(b, a, `${shell} 입력 ${i}`);
      n += 1;
    }
  }
  console.log(`statusline 대조 ${n}건 같음`);
} finally {
  rmSync(dir, { recursive: true, force: true });
}
