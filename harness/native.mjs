// Rust로 옮긴 명령은 bin/의 실행 파일이 있으면 그것으로 돌린다(docs/plan-rust-port.md). 없으면 null을 돌려 Node 구현을 쓴다.
// 진입 파일의 이름·인자·출력·종료 코드는 그대로다(guard가 허용하는 명령 모양이 바뀌지 않는다).
// 실행 파일은 원본을 고친 뒤 다시 만들어야 한다: node scripts/build-native.mjs
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const exe = fileURLToPath(new URL('./bin/terrarium-harness.exe', import.meta.url));

// extra: 실행 파일이 Node만 아는 값을 받아야 할 때의 환경 변수
export function runNative(command, argv, extra) {
  if (!existsSync(exe)) return null;
  const r = spawnSync(exe, [command, ...argv], { stdio: 'inherit', windowsHide: true, ...(extra ? { env: { ...process.env, ...extra } } : {}) });
  if (r.error) return null; // 띄우지 못했으면 아무것도 실행되지 않았다
  return r.status ?? 1;
}

// 훅(guard.mjs)용. 종료 코드가 곧 판정이라 판정은 실행 파일이 하고, 여기서는 "믿을 수 있는 끝남인가"만 가린다.
//   0 허용, 2 거부(사유는 실행 파일이 이미 stderr에 냈다) → 그대로 따른다.
//   시작 못 함(없음·권한·실행 파일이 아님)과 윈도우 로더 오류(DLL 없음 등)는 입력을 읽기 전이므로 Node 판정에 넘긴다.
//   그 밖(다른 종료 코드·신호·시간 초과)은 실행됐는데 믿을 수 없는 끝남이므로 막는다(닫힘).
const SPAWN_FAILED = new Set(['ENOENT', 'EACCES', 'EPERM', 'UNKNOWN', 'EFTYPE']);
const LOADER_FAILED = new Set([0xC0000135, 0xC000007B, 0xC0000142]); // STATUS_DLL_NOT_FOUND, STATUS_INVALID_IMAGE_FORMAT, STATUS_DLL_INIT_FAILED
export const GUARD_TIMEOUT_MS = 50_000; // 안의 gh 확인(30초)보다 길고 훅 제한보다 짧게

export function classifyGuardRun(r) {
  if (r.error) {
    if (SPAWN_FAILED.has(r.error.code)) return { kind: 'node' };
    return { kind: 'deny', reason: `가드 실행 파일이 끝나지 않았다(${r.error.code ?? r.error.message})` };
  }
  if (r.status === 0 || r.status === 2) return { kind: 'exit', code: r.status };
  if (LOADER_FAILED.has(r.status >>> 0)) return { kind: 'node' };
  return { kind: 'deny', reason: `가드 실행 파일이 믿을 수 없게 끝났다(종료 코드 ${r.status ?? '없음'}${r.signal ? `, 신호 ${r.signal}` : ''})` };
}

// 실행 파일이 없으면 null(호출한 쪽이 Node로 판정). 있으면 { kind, ... } (classifyGuardRun). 입력(stdin)은 그대로 물려 준다.
export function runNativeGuard(argv) {
  if (!existsSync(exe)) return null;
  const r = spawnSync(exe, ['guard', ...argv], { stdio: 'inherit', windowsHide: true, timeout: GUARD_TIMEOUT_MS, killSignal: 'SIGKILL' });
  return classifyGuardRun(r);
}
