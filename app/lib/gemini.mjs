// 설정 화면의 Gemini 워커(docs/plans/plan-agy-worker.md 5단계). 설정은 실행 폴더의 operator.local.json에 둔다.
// agy는 비동기로만 부른다(동기로 부르면 창이 "응답 없음"이 된다). 상태와 한도 읽기는 모델을 부르지 않는다.
import { readFileSync, writeFileSync, renameSync, existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { readHandoffs, pidAlive } from './status.mjs';

const VERIFY_TIMEOUT_MS = 12 * 60 * 1000; // agy-verify의 실행 상한(10분)보다 길게
const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const localFile = (run) => `${run}/operator.local.json`;
const harness = (harnessDir, file) => import(pathToFileURL(`${harnessDir}/operator/${file}`).href);

function readLocal(run) {
  const file = localFile(run);
  if (!existsSync(file)) return {};
  let data;
  try { data = JSON.parse(readFileSync(file, 'utf8')); } catch (e) { throw new Error(`${file}을 읽을 수 없습니다(${e.message}). 고치거나 지운 뒤 다시 하세요.`); }
  if (!isObject(data)) throw new Error(`${file}의 모양이 올바르지 않습니다. 고치거나 지운 뒤 다시 하세요.`);
  return data;
}

export const readGeminiCli = (run) => (readLocal(run).runners?.gemini?.cli === 'agy' ? 'agy' : 'pi');

export function writeGeminiCli(run, cli) {
  if (cli !== 'agy' && cli !== 'pi') throw new Error('Gemini 워커는 agy 또는 pi여야 합니다.');
  const data = readLocal(run);
  data.runners = { ...data.runners, gemini: { ...data.runners?.gemini, cli } };
  writeFileSync(`${localFile(run)}.tmp`, `${JSON.stringify(data, null, 2)}\n`);
  renameSync(`${localFile(run)}.tmp`, localFile(run));
}

// 없으면 null. node: .js 진입 파일을 돌릴 사용자의 node(launcher는 현재 실행 파일, 앱에서는 Electron을 준다).
async function runAgy({ harnessDir, exec, node, env = process.env }, args, extraEnv = {}) {
  const { launcher } = await harness(harnessDir, 'model-exec.mjs');
  const l = launcher('agy', env);
  if (!l) return null;
  const r = await exec(l.bin === process.execPath ? node : l.bin, [...l.args, ...args], { timeout: 30000, cwd: tmpdir(), env: { ...env, ...extraEnv } });
  return r.status === 0 ? r.stdout : null;
}

const busy = (run, alive) => readHandoffs(run, alive).some((h) => h.running);

// state: off(Pi) | unverified | verified | changed(확인 뒤 agy가 바뀜). cli·verified는 저장된 값.
export async function geminiState({ run, alive = pidAlive, ...deps }) {
  let cli;
  try { cli = readGeminiCli(run); } catch (e) { return { error: e.message }; }
  const { verifiedVersion } = await harness(deps.harnessDir, 'agy-check.mjs');
  const version = /\b\d+\.\d+\.\d+\b/.exec((await runAgy(deps, ['--version'])) ?? '')?.[0] ?? null;
  const verified = verifiedVersion(run);
  const state = cli !== 'agy' ? 'off' : !verified ? 'unverified' : verified === version ? 'verified' : 'changed';
  return { cli, installed: version !== null, version, verified, state, busy: busy(run, alive) };
}

// Gemini 남은 한도. 워커처럼 빈 가짜 홈에서 묻는다. 못 읽으면 null.
export async function agyQuota(deps) {
  const { usageRows } = await harness(deps.harnessDir, 'agy-check.mjs');
  const home = mkdtempSync(join(tmpdir(), 'agy-usage-'));
  try {
    const rows = usageRows((await runAgy(deps, ['usage'], { USERPROFILE: home, HOME: home })) ?? '');
    return rows.length ? rows : null;
  } finally {
    try { rmSync(home, { recursive: true, force: true, maxRetries: 3 }); } catch { /* 잠긴 파일은 두고 간다 */ }
  }
}

// 사전 점검의 agy 줄: 터미널 명령 안내는 앱의 단추 안내로 바꾼다.
export const appDetail = (detail) => String(detail ?? '').replace(/node harness\/agy-verify\.mjs --run <실행 폴더>를 돌려/, '아래 [agy 확인하기]를 눌러');

// [agy 확인하기]: harness/agy-verify.mjs를 돌린다(agy를 한 번 부른다). 확인은 옛 기록을 먼저 지우므로
// 하달이 도는 중이면 돌리지 않는다(그 워커가 막힘으로 끝난다). 한 번에 하나만.
export function createVerifier({ harnessDir, exec, node, alive = pidAlive }) {
  let running = false;
  return async (run) => {
    if (running) return { ok: false, output: '이미 확인하는 중입니다.' };
    if (busy(run, alive)) return { ok: false, output: '이 실행 폴더에서 하달이 도는 중이라 확인하지 않았습니다. 끝난 뒤 다시 누르세요.' };
    running = true;
    try {
      const r = await exec(node, [`${harnessDir}/agy-verify.mjs`, '--run', run], { timeout: VERIFY_TIMEOUT_MS });
      const output = [r.stdout, r.stderr, r.error].filter(Boolean).join('\n').trim();
      return { ok: r.status === 0, output: output.slice(-2000) };
    } finally { running = false; }
  };
}
