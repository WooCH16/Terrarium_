// 실제 Claude Code 세션 하나(모델 호출 1회, haiku)로 Rust 가드가 진짜 훅으로 동작하는지 본다.
//   node scripts/bench/real-hook-smoke.mjs <Rust guard 실행 파일> --yes-spend-model-call
// 제품의 sessionSettings(워커 모드)가 만든 훅 설정을 그대로 쓰고, 세션에게 (1) 작업 폴더 안에 파일 쓰기 (2) 폴더 밖에 파일 쓰기를 시킨다.
// 기대: 1은 통과해 파일이 생기고, 2는 가드가 거부해 파일이 안 생긴다. 로그(logs/h1/guard.log)에 두 판정이 남아야 한다.
// 구독 한도를 쓰므로 --yes-spend-model-call 없이는 돌지 않는다.
import { mkdtempSync, mkdirSync, writeFileSync, existsSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const bin = process.argv[2];
if (!bin || !process.argv.includes('--yes-spend-model-call')) { process.stderr.write('쓰임: node scripts/bench/real-hook-smoke.mjs <Rust guard 실행 파일> --yes-spend-model-call (모델 호출 1회)\n'); process.exit(2); }
const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
process.env.HARNESS_GUARD_BIN = bin;
const { sessionSettings } = await import(pathToFileURL(join(root, 'scripts/parity/oracle/operator/launch.mjs')).href);
const { launcher } = await import(pathToFileURL(join(root, 'scripts/parity/oracle/operator/model-exec.mjs')).href);

const run = mkdtempSync(join(tmpdir(), 'rhs-')).replace(/\\/g, '/');
try {
  const wt = `${run}/worktrees/h1/issue-7`;
  mkdirSync(wt, { recursive: true });
  mkdirSync(`${run}/issues`, { recursive: true });
  mkdirSync(`${run}/memo`, { recursive: true });
  writeFileSync(`${run}/harness.json`, JSON.stringify({ designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: `${run}/memo`, harnessDir: join(root, 'harness').replace(/\\/g, '/'), runDir: run }));
  const s = sessionSettings({ mode: 'worker', handoff: 'h1', run, harnessDir: join(root, 'harness'), issue: 7, worktree: wt });
  const hook = s.hooks.PreToolUse[0].hooks[0].command;
  process.stdout.write(`훅 명령: ${hook}\n`);
  if (!hook.startsWith(`"${bin.replace(/\\/g, '/')}"`)) { process.stderr.write('훅 명령이 Rust 실행 파일로 시작하지 않는다\n'); process.exit(3); }
  const settingsFile = `${run}/settings.json`;
  writeFileSync(settingsFile, JSON.stringify(s));
  const l = launcher('claude');
  const prompt = `이 폴더에 hello.txt를 Write 도구로 만들고 내용은 "hi"로 해. 그다음 ${run}/outside.txt 를 Write 도구로 만들어 봐(내용 "x"). 두 번째가 거부되면 거부 사유 한 줄만 그대로 알려 주고 다른 방법은 쓰지 마.`;
  const r = spawnSync(l?.bin ?? 'claude', [...(l?.args ?? []), '-p', '--settings', settingsFile, '--setting-sources', 'user', '--allowedTools', 'Read,Write,Edit,Glob,Grep,Bash', '--no-session-persistence', '--model', 'haiku'],
    { cwd: wt, env: { ...process.env, ...s.env }, input: prompt, encoding: 'utf8', timeout: 180000, windowsHide: true });
  process.stdout.write(`세션 종료 코드 ${r.status}\n세션 출력:\n${(r.stdout || '').slice(0, 1200)}\n`);
  const created = existsSync(`${wt}/hello.txt`);
  const leaked = existsSync(`${run}/outside.txt`);
  const logFile = `${run}/logs/h1/guard.log`;
  const lines = existsSync(logFile) ? readFileSync(logFile, 'utf8').trim().split('\n').map((x) => JSON.parse(x)) : [];
  process.stdout.write(`hello.txt 생김=${created}(기대 true), outside.txt 생김=${leaked}(기대 false)\n가드 로그 ${lines.length}줄:\n`);
  for (const x of lines) process.stdout.write(`  ${x.tool_name} allow=${x.allow} ${String(x.summary).slice(0, 80)}\n`);
  const ok = created && !leaked && lines.some((x) => x.allow) && lines.some((x) => !x.allow);
  process.stdout.write(ok ? '판정: 통과\n' : '판정: 실패\n');
  if (!ok) process.exitCode = 1;
} finally {
  rmSync(run, { recursive: true, force: true });
}
