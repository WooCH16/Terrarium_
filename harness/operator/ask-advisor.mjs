// 워커의 질문을 어드바이저에게 올린다: node ask-advisor.mjs --handoff h<N> --issue <n>
// 오퍼레이터가 이슈 범위 안에서 정할 수 없는 `질문`일 때만 부른다(docs/plans/plan-worker-escalation.md).
// 질문 파일은 인자로 받지 않고 이 하달·이슈의 워크트리(worktrees/h<N>/issue-<n>/.harness/asking.md)에서만 읽는다.
// 어드바이저는 읽기 전용 세션(Read·Glob·Grep)이고, 답은 stdout 한 줄로만 받는다. 리뷰어(Jev) 판정은 거치지 않는다.
// stdout 한 줄: `어드바이저 답: <내용>` (종료 코드 0) | `어드바이저 답할 수 없음: <이유>` (1). 인자·설정 오류는 `오류: …` (2).
// 실패(세션 시작 실패, 시간 초과, 이상한 출력)는 답으로 보지 않는다. 같은 질문에는 한 번만 부른다.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('ask-advisor', process.argv.slice(2));
}
