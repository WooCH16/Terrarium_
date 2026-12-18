// 라우팅(이슈 #44, ADR 0008): 이슈 본문 초안을 보고 Jev가 워커 모델과 유형을 판단하고, 코드가 정한다.
//   node route-issue.mjs --draft <초안 파일 이름>
// - 초안은 지정 저장소 클론의 `.drafts/<이름>`(코디네이터가 이슈를 올리기 전에 쓰는 곳)에서만 읽는다. 이름만 받는다(경로 불가).
// - 질문 둘을 한 요청으로 묻는다(Choice): 유형(작업/조사), 워커 모델(설정의 allowedModels). 보기의 설명은 설정 jev.routing에 있다.
//   하달마다 맡길 일이 다르므로 설명은 설정에서 바꾼다. 질문 문구는 이 파일에만 둔다.
// - 코드가 정하는 것: 공개 제한이 켜진 모델(runners.<m>.publicOnly)은 초안에 `공개 가능: 예`가 없으면 보기에서 뺀다. 답은 가장 높은 보기를 쓴다.
// - 출력(stdout, 코디네이터가 이슈 본문의 `## 영역, 워커 모델, 유형` 절에 옮겨 적는다):
//     워커 모델: <모델> (Jev 라우팅, 확률 <p>)
//     유형: <작업|조사> (Jev 라우팅, 확률 <p>)
//     난이도: <쉬움|어려움> (Jev 라우팅, 확률 <p>). 워커 러너가 난이도별 모델을 두면(claude: 쉬움 haiku, 어려움 sonnet) run-worker가 이 줄로 고른다
// - 종료 코드: 0 결정함, 2 인자·설정·입력 오류(키 없음 포함), 6 Jev 호출 실패(실패를 답으로 읽지 않는다. 일시적 실패는 2회 다시 부른 뒤, 이슈 #25).
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('route-issue', process.argv.slice(2));
}
