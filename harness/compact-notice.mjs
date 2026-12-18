// 컴팩션 알림 훅(SessionStart, matcher "compact"). 소유자 결정 8-20, run-18.
// 컴팩션이 끝나면 Claude Code가 이 스크립트의 표준 출력을 코디네이터 대화에 넣는다.
// 코디네이터가 보존 노트와 기록 문서를 다시 읽고 "완료 / 일부 누락 / 복구 실패"를 보고하게 한다(coordinator/AGENT.md "압축 후 검증").
// 사용: node compact-notice.mjs --config <실행 폴더>/harness.json
// 무엇을 읽든 실패하면 경로 없이 알림만 낸다. 훅이 실패해 세션을 막지 않게 늘 종료 코드 0이다.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from './native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exit(runNative('compact-notice', process.argv.slice(2)));
}
