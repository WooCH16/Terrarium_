// 실제 Claude Code 워커 세션 하나(모델 호출 1회, haiku)로 "워커가 안전장치를 몇 번 부르는가"와 세션 프로세스 트리의 메모리를 잰다.
//   node scripts/bench/worker-call-count.mjs <Rust guard 실행 파일> --yes-spend-model-call
// 작은 실제 일: 틀린 함수와 시험이 든 작은 저장소에서 `node --test`가 통과하게 고치고 커밋한다. 제품의 sessionSettings(워커) 훅 설정을 그대로 쓴다.
// 구독 한도를 쓰므로 --yes-spend-model-call 없이는 돌지 않는다. 표본 하나라서 호출 수의 분포가 아니라 한 점이다.
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const bin = process.argv[2];
if (!bin || !process.argv.includes('--yes-spend-model-call')) { process.stderr.write('쓰임: node scripts/bench/worker-call-count.mjs <Rust guard 실행 파일> --yes-spend-model-call (모델 호출 1회)\n'); process.exit(2); }
const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
process.env.HARNESS_GUARD_BIN = bin;
const { sessionSettings } = await import(pathToFileURL(join(root, 'scripts/parity/oracle/operator/launch.mjs')).href);
const { launcher } = await import(pathToFileURL(join(root, 'scripts/parity/oracle/operator/model-exec.mjs')).href);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const run = mkdtempSync(join(tmpdir(), 'wcc-')).replace(/\\/g, '/');
const sh = (cwd, ...a) => spawnSync('git', ['-C', cwd, ...a], { encoding: 'utf8' });
try {
  const wt = `${run}/worktrees/h1/issue-7`;
  mkdirSync(`${wt}/src`, { recursive: true });
  mkdirSync(`${run}/issues`, { recursive: true });
  mkdirSync(`${run}/memo`, { recursive: true });
  writeFileSync(`${run}/harness.json`, JSON.stringify({ designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: `${run}/memo`, harnessDir: join(root, 'harness').replace(/\\/g, '/'), runDir: run }));
  writeFileSync(`${wt}/package.json`, JSON.stringify({ name: 'tiny', type: 'module', scripts: { test: 'node --test' } }, null, 2));
  writeFileSync(`${wt}/src/stats.mjs`, 'export function mean(xs) { return xs.reduce((a, b) => a + b, 0) / xs.length - 1; }\nexport function median(xs) { const s = [...xs].sort(); return s[Math.floor(s.length / 2)]; }\n');
  writeFileSync(`${wt}/src/stats.test.mjs`, "import { test } from 'node:test';\nimport assert from 'node:assert/strict';\nimport { mean, median } from './stats.mjs';\ntest('mean', () => assert.equal(mean([1, 2, 3, 4]), 2.5));\ntest('median of even count', () => assert.equal(median([4, 1, 3, 2]), 2.5));\ntest('median sorts numbers not strings', () => assert.equal(median([10, 9, 8]), 9));\n");
  sh(wt, 'init', '-q', '-b', 'main'); sh(wt, 'config', 'user.name', 't'); sh(wt, 'config', 'user.email', 't@t'); sh(wt, 'add', '-A'); sh(wt, 'commit', '-q', '-m', 'init');
  const s = sessionSettings({ mode: 'worker', handoff: 'h1', run, harnessDir: join(root, 'harness'), issue: 7, worktree: wt });
  if (!s.hooks.PreToolUse[0].hooks[0].command.startsWith(`"${bin.replace(/\\/g, '/')}"`)) throw new Error('훅 명령이 Rust 가드가 아니다');
  const settingsFile = `${run}/settings.json`;
  writeFileSync(settingsFile, JSON.stringify(s));
  const l = launcher('claude');
  const prompt = '이슈 #7: src/stats.mjs의 mean과 median이 틀렸다. src/stats.test.mjs의 시험이 모두 통과하게 고쳐라(시험 파일은 고치지 않는다). 끝나면 `node --test`로 확인하고 git으로 커밋한다.';
  const t0 = Date.now();
  const child = spawn(l?.bin ?? 'claude', [...(l?.args ?? []), '-p', '--settings', settingsFile, '--setting-sources', 'user', '--allowedTools', 'Read,Write,Edit,Glob,Grep,Bash', '--no-session-persistence', '--model', 'haiku'],
    { cwd: wt, env: { ...process.env, ...s.env }, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
  let out = '';
  child.stdout.on('data', (d) => { out += d; });
  child.stderr.resume();
  child.stdin.end(prompt);
  // 세션 프로세스 트리의 작업 집합 합계를 3초마다 잰다(부모-자식 관계로 후손을 모은다).
  const samples = [];
  const sample = () => {
    const r = spawnSync('powershell', ['-NoProfile', '-Command', `$all = Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,WorkingSetSize,Name; $ids = @(${child.pid}); $grew = $true; while ($grew) { $grew = $false; foreach ($p in $all) { if ($ids -contains $p.ParentProcessId -and -not ($ids -contains $p.ProcessId)) { $ids += $p.ProcessId; $grew = $true } } }; $t = $all | Where-Object { $ids -contains $_.ProcessId }; "{0} {1}" -f ($t | Measure-Object WorkingSetSize -Sum).Sum, $t.Count`], { encoding: 'utf8' });
    const [sum, n] = (r.stdout || '').trim().split(' ').map(Number);
    if (Number.isFinite(sum) && sum > 0) samples.push({ mb: sum / 1048576, procs: n });
  };
  let done = false;
  child.on('close', () => { done = true; });
  const timer = setTimeout(() => { spawnSync('taskkill', ['/F', '/T', '/PID', String(child.pid)], { stdio: 'ignore' }); }, 300000);
  while (!done) { sample(); await sleep(2000); }
  clearTimeout(timer);
  const secs = (Date.now() - t0) / 1000;
  const logFile = `${run}/logs/h1/guard.log`;
  const lines = existsSync(logFile) ? readFileSync(logFile, 'utf8').trim().split('\n').map((x) => JSON.parse(x)) : [];
  const byTool = {};
  for (const x of lines) byTool[x.tool_name] = (byTool[x.tool_name] ?? 0) + 1;
  const times = lines.map((x) => Date.parse(x.time));
  const gaps = times.slice(1).map((t, i) => (t - times[i]) / 1000).sort((a, b) => a - b);
  const test = spawnSync('node', ['--test'], { cwd: wt, encoding: 'utf8' });
  const result = {
    seconds: Math.round(secs), guardCalls: lines.length, denied: lines.filter((x) => !x.allow).length, byTool,
    gapMedianSec: gaps.length ? +gaps[Math.floor(gaps.length / 2)].toFixed(1) : null, gapMinSec: gaps.length ? +gaps[0].toFixed(1) : null,
    callsPerMin: secs > 0 ? +((lines.length / secs) * 60).toFixed(1) : null,
    workingSetMB: samples.length ? { samples: samples.length, max: Math.round(Math.max(...samples.map((x) => x.mb))), median: Math.round([...samples].sort((a, b) => a.mb - b.mb)[Math.floor(samples.length / 2)].mb), maxProcs: Math.max(...samples.map((x) => x.procs)) } : null,
    taskSolved: test.status === 0,
  };
  process.stdout.write(JSON.stringify(result, null, 1) + '\n');
  process.stdout.write(`세션 출력(앞부분):\n${out.slice(0, 400)}\n`);
} finally {
  rmSync(run, { recursive: true, force: true });
}
