// agy를 써도 되는지(docs/plans/plan-agy-worker.md 결정 3): 이 컴퓨터에서 확인한 버전일 때만 쓴다.
// 확인 기록은 harness/agy-verify.mjs가 실행 폴더에 쓴다. agy는 스스로 업데이트하므로 띄울 때마다 버전을 다시 본다.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { launcher } from './model-exec.mjs';
import { workerEnv } from './worker-env.mjs';

export const VERIFIED_FILE = 'agy-verified.json';
// 확인 항목의 번호. agy-verify가 보는 것이 바뀌면 올린다: 옛 항목으로 확인한 기록은 쓰지 않는다.
// 2: 훅이 고장 났을 때 명령이 막히는지(docs/checks/T9).
const CHECK = 2;

// cwd를 임시 폴더로 둔다: 버전을 묻는 실행이 작업 중인 폴더를 건드리지 않게.
// 환경 변수는 워커와 같은 허용 목록만 넘긴다(키·토큰이 agy에 보이지 않게).
function run(args, env, extraEnv) {
  const l = launcher('agy', env);
  if (!l) return null;
  const r = spawnSync(l.bin, [...l.args, ...args], { encoding: 'utf8', timeout: 30_000, windowsHide: true, cwd: tmpdir(), env: { ...workerEnv({ ...process.env, ...env }), ...extraEnv } });
  return r.error || r.status !== 0 ? null : r.stdout;
}

export function agyVersion(env = process.env) {
  return /\b\d+\.\d+\.\d+\b/.exec(run(['--version'], env) ?? '')?.[0] ?? null;
}

export function verifiedVersion(runDir) {
  try {
    const r = JSON.parse(readFileSync(`${runDir}/${VERIFIED_FILE}`, 'utf8'));
    return r.check === CHECK ? r.version ?? null : null;
  } catch { return null; }
}

export function writeVerified(runDir, version, at) {
  writeFileSync(`${runDir}/${VERIFIED_FILE}`, `${JSON.stringify({ version, check: CHECK, at }, null, 2)}\n`);
}

// 써도 되면 null, 아니면 이유. 기록이 없으면 agy를 부르지 않는다.
export function agyRefusal(runDir, env = process.env, version = agyVersion) {
  const how = `node harness/agy-verify.mjs --run <실행 폴더>를 돌려 확인하세요`;
  const ok = runDir ? verifiedVersion(runDir) : null;
  if (!ok) return `이 컴퓨터에서 agy를 확인한 기록이 없거나 확인 항목이 바뀌어 쓰지 않습니다. ${how}`;
  const now = version(env);
  if (now !== ok) return `agy 버전(${now ?? '읽지 못함'})이 확인한 버전(${ok})과 달라 쓰지 않습니다. ${how}`;
  return null;
}

// 로그인 확인(모델 호출 없음): 워커처럼 빈 가짜 홈에서 `agy usage`가 Gemini 한도를 내는지 본다. 종료 코드는 믿지 않는다.
export function usageRows(text) {
  return [...String(text ?? '').matchAll(/^Gemini Models\s+(.+?) Limit Remaining\s+(\d+)%(?:[ \t]+(\S+))?/gm)]
    .map((m) => ({ window: m[1], remaining: Number(m[2]), resetsAt: m[3] ?? null }));
}

export function parseUsage(text) {
  const rows = usageRows(text);
  return rows.length ? rows.map((r) => `${r.window} ${r.remaining}%`).join(', ') : null;
}

export function agyUsage(env = process.env) {
  const home = mkdtempSync(join(tmpdir(), 'agy-usage-'));
  try { return parseUsage(run(['usage'], env, { USERPROFILE: home, HOME: home })); } finally {
    try { rmSync(home, { recursive: true, force: true, maxRetries: 3 }); } catch { /* 잠긴 파일은 두고 간다 */ }
  }
}
