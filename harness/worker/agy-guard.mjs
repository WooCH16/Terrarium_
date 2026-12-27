// agy 워커의 PreToolUse 훅(docs/plans/plan-agy-worker.md): node agy-guard.mjs <워크트리> [읽어도 되는 곳 …]. 표준 입력의 도구 호출을 읽고 auto_approve·deny 한 줄을 낸다.
// auto_approve는 "넘긴다"가 아니라 승인이다: 권한 규칙에 없는 것도 열린다(명령은 이 승인으로만 실행된다, T9).
// 그래서 judge가 null을 돌려주는 경우를 늘리면 그만큼 그대로 실행된다.
// Pi 확장(pi-ask.js)과 같은 판별·같은 묻기를 쓴다. 다른 점: agy는 도구가 많아 허용 목록 밖은 모두 막고,
// 작업 폴더 밖 쓰기를 여기서 거부한다(권한 규칙의 자동 거부는 agy 실행을 결과 없이 끝낸다, T8 3차).
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exit(runNative('agy-guard', process.argv.slice(2)));
}
