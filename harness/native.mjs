// 하네스 명령은 bin/의 실행 파일(Rust)이 돌린다(docs/plans/plan-rust-port.md). Node 구현으로 대신 돌지 않는다(결정 8-77).
// 진입 파일의 이름·인자·출력·종료 코드는 그대로다(guard가 허용하는 명령 모양이 바뀌지 않는다).
// 실행 파일은 원본을 고친 뒤 다시 만들어야 한다: node scripts/build-native.mjs
// 실행 파일이 없거나 시작하지 못하면 아무것도 실행하지 않고 닫는다: 명령은 종료 코드 127, 훅(guard)은 거부(종료 코드 2).
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const exe = fileURLToPath(new URL('./bin/terrarium-harness.exe', import.meta.url));

export const NO_NATIVE_EXIT = 127; // "명령을 찾을 수 없음"과 같은 관례
const MISSING = '하네스 실행 파일(harness/bin/terrarium-harness.exe)이 없습니다. 설치가 손상됐거나 개발 폴더에서 아직 만들지 않았습니다. 개발 폴더에서는 node scripts/build-native.mjs로 만드세요.';

function closed(reason) {
  process.stderr.write(`[하네스] ${reason}\n`);
  return NO_NATIVE_EXIT;
}

// extra: 실행 파일이 Node만 아는 값을 받아야 할 때의 환경 변수. 항상 종료 코드를 돌려준다(없으면 닫힌 종료 코드 127).
export function runNative(command, argv, extra) {
  if (!existsSync(exe)) return closed(MISSING);
  const r = spawnSync(exe, [command, ...argv], { stdio: 'inherit', windowsHide: true, ...(extra ? { env: { ...process.env, ...extra } } : {}) });
  if (r.error) return closed(`하네스 실행 파일을 띄우지 못했습니다(${r.error.code ?? r.error.message}). 아무것도 실행하지 않았습니다.`);
  return r.status ?? 1;
}

// 훅(guard.mjs)용. 종료 코드가 곧 판정이라 판정은 실행 파일이 하고, 여기서는 "믿을 수 있는 끝남인가"만 가린다.
//   0 허용, 2 거부(사유는 실행 파일이 이미 stderr에 냈다) → 그대로 따른다.
//   실행 파일이 없거나 시작하지 못함, 윈도우 로더 오류(DLL 없음 등), 다른 종료 코드·신호·시간 초과는 모두 막는다(닫힘).
const LOADER_FAILED = new Set([0xC0000135, 0xC000007B, 0xC0000142]); // STATUS_DLL_NOT_FOUND, STATUS_INVALID_IMAGE_FORMAT, STATUS_DLL_INIT_FAILED
export const GUARD_TIMEOUT_MS = 50_000; // 안의 gh 확인(30초)보다 길고 훅 제한보다 짧게

export function classifyGuardRun(r) {
  if (r.error) return { kind: 'deny', reason: `가드 실행 파일을 띄우지 못했거나 끝나지 않았다(${r.error.code ?? r.error.message})` };
  if (r.status === 0 || r.status === 2) return { kind: 'exit', code: r.status };
  if (LOADER_FAILED.has(r.status >>> 0)) return { kind: 'deny', reason: `가드 실행 파일이 시작하지 못했다(윈도우 로더 오류 0x${(r.status >>> 0).toString(16).toUpperCase()})` };
  return { kind: 'deny', reason: `가드 실행 파일이 믿을 수 없게 끝났다(종료 코드 ${r.status ?? '없음'}${r.signal ? `, 신호 ${r.signal}` : ''})` };
}

// { kind: 'exit', code } 또는 { kind: 'deny', reason }. 입력(stdin)은 그대로 물려 준다.
export function runNativeGuard(argv) {
  if (!existsSync(exe)) return { kind: 'deny', reason: MISSING };
  const r = spawnSync(exe, ['guard', ...argv], { stdio: 'inherit', windowsHide: true, timeout: GUARD_TIMEOUT_MS, killSignal: 'SIGKILL' });
  return classifyGuardRun(r);
}
