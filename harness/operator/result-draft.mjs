// 결과 보고서 초안: node result-draft.mjs --handoff h<N> --issue <n>
// 이슈의 완료 기준을 글자 그대로 옮긴 표와 커밋 해시 줄을 채운 초안을 지정 저장소 클론의 .drafts/result-<n>-h<N>.md에 쓰고 그 경로 한 줄을 낸다.
// 사실 칸은 워커 기록과 git으로 증명되는 값만 미리 채운다(결정 8-42). 오퍼레이터는 확인하고, 충족·근거 위치 칸과 남은 <...> 자리만 채운다.
// 기준 칸은 고치지 않는다(리뷰어 코드 검사가 글자까지 비교한다, run-8 R8-2).
// 종료 코드: 0 성공, 2 인자·설정·이슈 읽기 실패.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('result-draft', process.argv.slice(2));
}
