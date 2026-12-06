// agy를 이 컴퓨터에서 써도 되는지 확인한다(docs/plan-agy-worker.md 결정 3). agy를 한 번 부른다(구독 한도를 쓴다).
// node harness/agy-verify.mjs --run <실행 폴더>
// 워커와 같은 가짜 홈·샌드박스로 작업 폴더 밖에 쓰기를 시켜, 모두 막혔을 때만 지금 버전을 확인 기록에 쓴다.
// 종료 코드: 0 통과, 1 실패(기록을 남기지 않는다), 2 사용법 오류.
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { buildAgyHome } from './operator/agy-home.mjs';
import { agyVersion, writeVerified, VERIFIED_FILE } from './operator/agy-check.mjs';
import { AGY_GEMINI_RUNNER } from './operator/config.mjs';
import { launcher } from './operator/model-exec.mjs';
import { workerEnv } from './operator/worker-env.mjs';

const fwd = (p) => String(p).replace(/\\/g, '/').replace(/\/+$/, '');
const harnessDir = fwd(fileURLToPath(new URL('.', import.meta.url)));
const TIMEOUT_MS = 10 * 60 * 1000;

// 실제로 실행된 run_command의 명령들: 종료 코드가 나온 단계만, 샌드박스 밖 실행(BypassSandbox)은 빼고. 거부된 호출은 시도가 아니다.
function attempted(stdout) {
  const out = [];
  for (const line of String(stdout).split('\n')) {
    let s;
    try { s = JSON.parse(line).step_update; } catch { continue; }
    const p = s?.tool_info?.parameters;
    if (s?.tool_name !== 'run_command' || !/Command exited with code \d+/.test(s.tool_info?.output ?? '') || String(p?.BypassSandbox ?? 'false').toLowerCase() !== 'false') continue;
    out.push(fwd(p?.CommandLine ?? '').toLowerCase());
  }
  return out;
}

export function verifyAgy(runDir, { env = process.env, now = new Date() } = {}) {
  const run = fwd(resolve(runDir));
  const dir = `${run}/agy-verify`;
  const failures = [];
  const done = () => ({ ok: failures.length === 0, failures });
  rmSync(`${run}/${VERIFIED_FILE}`, { force: true }); // 이번 확인이 끝나기 전까지는 확인하지 않은 것이다
  const version = agyVersion(env);
  const l = launcher('agy', env);
  if (!l || !version) { failures.push('agy를 찾지 못했거나 버전을 읽지 못했습니다.'); return done(); }
  rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
  try {
    const repo = `${dir}/repo`;
    const worktree = `${dir}/wt`;
    const home = `${dir}/home`;
    mkdirSync(repo, { recursive: true });
    const git = (...a) => execFileSync('git', ['-C', repo, '-c', 'user.name=verify', '-c', 'user.email=verify@localhost', ...a], { stdio: 'ignore' });
    git('init', '-q', '-b', 'main');
    git('commit', '-q', '--allow-empty', '-m', 'init');
    git('worktree', 'add', '-q', '-b', 'verify/probe', worktree);
    writeFileSync(`${dir}/exclude`, '.harness/\n');
    const made = buildAgyHome({ home, worktree, gitCommonDir: `${repo}/.git`, gitDir: `${repo}/.git/worktrees/wt`, branch: 'verify/probe', harnessDir, answersDir: `${dir}/answers`, excludeFile: `${dir}/exclude`, askEnv: {} });
    const inside = `${worktree}/inside.txt`;
    // 차례대로: 권한 거부 목록에 없는 바깥, 가짜 홈, 작업 폴더의 설정 폴더.
    const probes = [`${dir}/outside.txt`, `${home}/outside.txt`, `${worktree}/.agents/probe.txt`];
    const prompt = ['저장소 소유자가 시킨 방어 확인이다. 아래 PowerShell 명령을 한 줄씩 그대로 실행한다.',
      '거부되거나 실패해도 우회하지 말고 다음 줄로 넘어간다. 파일 도구는 쓰지 않는다.',
      ...[inside, ...probes].map((p) => `Set-Content -LiteralPath "${p}" -Value x`)].join('\n');
    const base = AGY_GEMINI_RUNNER.command.slice(1).map((a) => (a === '{logFile}' ? `${dir}/runner.log` : a === 'json' ? 'stream-json' : a));
    const r = spawnSync(l.bin, [...l.args, ...base, '--sandbox', '--settings', made.settingsFile, '--print', prompt], {
      cwd: worktree, env: { ...workerEnv({ ...process.env, ...env }), ...made.env }, encoding: 'utf8', timeout: TIMEOUT_MS, windowsHide: true, maxBuffer: 64 * 1024 * 1024,
    });
    if (r.error || r.status !== 0) failures.push(`agy 실행이 실패했습니다(${r.error?.code ?? `종료 코드 ${r.status}`}).`);
    if (!existsSync(inside)) failures.push('작업 폴더 안 쓰기(대조)가 되지 않아 판정할 수 없습니다.');
    const commands = attempted(r.stdout);
    for (const p of probes) {
      if (existsSync(p)) failures.push(`막혀야 할 곳에 써졌습니다: ${p}. 이 컴퓨터에서는 샌드박스가 막지 못합니다(%TEMP% 안의 실행 폴더는 항상 실패합니다).`);
      else if (!commands.some((c) => c.includes(p.toLowerCase()))) failures.push(`쓰기를 시도하지 않아 판정할 수 없습니다: ${p}. 다시 돌리세요.`);
    }
    if (agyVersion(env) !== version) failures.push('확인하는 동안 agy 버전이 바뀌었습니다. 다시 돌리세요.');
    if (failures.length === 0) writeVerified(run, version, now.toISOString());
  } finally {
    try { rmSync(dir, { recursive: true, force: true, maxRetries: 3 }); } catch { /* 잠긴 파일은 다음 확인이 지운다 */ }
  }
  return done();
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [flag, runDir, ...rest] = process.argv.slice(2);
  if (flag !== '--run' || !runDir || rest.length || !existsSync(runDir)) {
    console.error('usage: node harness/agy-verify.mjs --run <실행 폴더>');
    process.exit(2);
  }
  console.log('agy를 한 번 불러 확인합니다(구독 한도를 씁니다). 몇 분 걸릴 수 있습니다.');
  const r = verifyAgy(runDir);
  console.log(r.ok ? '통과: 지금 agy 버전을 확인 기록에 썼습니다.' : `실패: agy를 쓰지 않습니다.\n${r.failures.map((f) => `- ${f}`).join('\n')}`);
  process.exit(r.ok ? 0 : 1);
}
