// PreToolUse 훅 진입점. 허용 → exit 0, 거부 → stderr 사유 + exit 2.
// 판정은 harness/bin의 실행 파일(Rust 판 가드)이 한다(native.mjs). 이 파일은 명령 모양(`node "<하네스>/guard.mjs"`)을 지키는 얇은 진입점이다(결정 8-69·8-77).
// 어떤 오류든 막는 쪽으로 끝낸다(fail closed): 실행 파일이 없거나 시작하지 못하거나 믿을 수 없게 끝나도(종료 코드 0·2 아님, 신호, 시간 초과) 거부한다.
// 예전에는 실행 파일이 없을 때 Node 판정(policy.mjs)이 대신했다. 이제는 하지 않는다.
import { runNativeGuard } from './native.mjs';

const native = runNativeGuard(process.argv.slice(2));
if (native.kind === 'exit') process.exit(native.code);
process.stderr.write(`[하네스 가드] 거부: ${native.reason}\n`);
process.exit(2);
