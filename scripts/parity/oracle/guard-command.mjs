// 훅 명령의 맨 앞(실행 파일과 첫 인자)을 정한다. 기본은 `node guard.mjs`이고, guard.mjs가 harness/bin의 하네스 실행 파일이 있으면
// 거기에 판정을 넘긴다(native.mjs의 runNativeGuard, 결정 8-74). 앱과 설치 파일은 이 환경 변수를 주지 않는다.
// 환경 변수 HARNESS_GUARD_BIN이 이미 있는 실행 파일을 가리키면 그 파일을 훅 명령으로 직접 쓴다. 시험·측정 도구(scripts/bench, scripts/parity) 전용이다.
// 쓰려면 일부러 켠다. 켠 뒤 그 파일이 사라지면 훅이 실패하고 `onFailure: 'block'`이 막는다(닫힘).
import { existsSync } from 'node:fs';

// 훅 명령은 셸이 해석하므로 큰따옴표 안에서도 풀리는 문자가 든 경로는 쓰지 않는다(launch.mjs와 같은 기준).
const UNSAFE = /["`$%]|[\p{Cc}\p{Zl}\p{Zp}]/u;

// 켜져 있으면 슬래시 경로, 아니면 null(없는 파일·셸에서 풀리는 문자가 든 경로도 null).
export function guardBinFromEnv(env = process.env) {
  const bin = env.HARNESS_GUARD_BIN;
  if (typeof bin === 'string' && bin !== '' && !UNSAFE.test(bin) && existsSync(bin)) return bin.replace(/\\/g, '/');
  return null;
}

export function guardCommandPrefix(harnessDir, env = process.env) {
  const bin = guardBinFromEnv(env);
  return bin ? `"${bin}"` : `node "${harnessDir}/guard.mjs"`;
}
