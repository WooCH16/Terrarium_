// 안전장치(guard) 한 번 부르는 데 걸리는 시간을 잰다. 하네스를 바꾸기 전후를 같은 방법으로 비교하려는 도구다.
//   node scripts/bench/guard-latency.mjs [--runs 30] [--cmd "<실행 파일> [앞 인자...]"] [--json]
// 기본 명령은 `node harness/guard.mjs`. --cmd를 주면 그 명령 뒤에 `--config <파일> --visibility-stub PRIVATE ...`를 붙여 부른다
// (Rust로 바꾼 뒤 같은 입력·같은 인자로 재려는 것). 입력은 임시 폴더에 만든 가짜 실행 폴더와 도구 호출 세 가지다.
// 기준선으로 `node -e 0`(아무것도 안 하는 node 시작)도 같이 잰다: 이 값이 Node 쪽의 바닥이다.
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const guardMjs = join(here, '..', '..', 'harness', 'guard.mjs');

export function stats(samples) {
  const s = [...samples].sort((a, b) => a - b);
  const q = (p) => s[Math.min(s.length - 1, Math.floor(p * s.length))];
  const mean = s.reduce((a, b) => a + b, 0) / s.length;
  return { n: s.length, minMs: +s[0].toFixed(1), medianMs: +q(0.5).toFixed(1), meanMs: +mean.toFixed(1), p95Ms: +q(0.95).toFixed(1), maxMs: +s[s.length - 1].toFixed(1) };
}

function timeOnce(file, args, input) {
  const t = process.hrtime.bigint();
  const r = spawnSync(file, args, { input, encoding: 'utf8', windowsHide: true });
  return { ms: Number(process.hrtime.bigint() - t) / 1e6, status: r.status };
}

export function fixture() {
  const run = mkdtempSync(join(tmpdir(), 'guard-bench-'));
  const worktree = join(run, 'wt');
  const config = { designatedRepo: 'owner/harness-issues', issuesClone: join(run, 'issues'), targetProject: join(run, 'memo'), harnessDir: join(here, '..', '..', 'harness'), runDir: run };
  const configPath = join(run, 'harness.json');
  writeFileSync(configPath, JSON.stringify(config));
  const cases = [
    { name: '읽기 허용', extra: [], input: { tool_name: 'Read', tool_input: { file_path: join(config.targetProject, 'cli.mjs') } } },
    { name: '쓰기 거부(실행 폴더 밖)', extra: [], input: { tool_name: 'Write', tool_input: { file_path: join(run, 'outside.txt'), content: 'x' } } },
    { name: '워커 git status', extra: ['--role', 'worker', '--handoff', 'h1', '--issue', '1', '--worktree', worktree], input: { tool_name: 'Bash', tool_input: { command: 'git status' } } },
  ];
  return { run, configPath, cases };
}

function main() {
  const argv = process.argv.slice(2);
  const val = (n, d) => { const i = argv.indexOf(n); return i < 0 ? d : argv[i + 1]; };
  const runs = Number(val('--runs', 30));
  const cmd = val('--cmd', null);
  const [file, ...front] = cmd ? cmd.split(' ').filter(Boolean) : [process.execPath, guardMjs];
  const { run, configPath, cases } = fixture();
  try {
    const out = { runs, command: cmd ?? 'node harness/guard.mjs', node: process.version, baseline: null, cases: [] };
    const base = [];
    for (let i = 0; i < runs; i++) base.push(timeOnce(process.execPath, ['-e', '0'], '').ms);
    out.baseline = { name: 'node -e 0(빈 node 시작)', ...stats(base) };
    for (const c of cases) {
      const input = JSON.stringify(c.input);
      const args = [...front, '--config', configPath, '--visibility-stub', 'PRIVATE', ...c.extra];
      timeOnce(file, args, input); // 첫 호출(디스크 캐시)은 버린다
      const samples = []; const codes = new Set();
      for (let i = 0; i < runs; i++) { const r = timeOnce(file, args, input); samples.push(r.ms); codes.add(r.status); }
      out.cases.push({ name: c.name, exitCodes: [...codes], ...stats(samples) });
    }
    if (argv.includes('--json')) { process.stdout.write(JSON.stringify(out, null, 2) + '\n'); return; }
    const row = (n, s) => `  ${n.padEnd(26)} 중앙 ${String(s.medianMs).padStart(6)}ms  평균 ${String(s.meanMs).padStart(6)}ms  p95 ${String(s.p95Ms).padStart(6)}ms  최소 ${String(s.minMs).padStart(6)}ms`;
    process.stdout.write([`안전장치 시작 시간 (${out.command}, ${runs}회씩, node ${out.node})`, row(out.baseline.name, out.baseline), ...out.cases.map((c) => row(`${c.name} [종료 ${c.exitCodes.join('/')}]`, c))].join('\n') + '\n');
  } finally { rmSync(run, { recursive: true, force: true }); }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
