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
