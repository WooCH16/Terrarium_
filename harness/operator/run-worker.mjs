// 워커 시작: node run-worker.mjs --handoff h<N> --issue <n> --model <name> [--base main] [--detach yes]
// --detach yes: 기다리지 않고 바로 대기 번호를 낸다(서로 기대지 않는 이슈의 워커 동시 실행, background.mjs cliEntry가 처리).
// 이슈 브랜치 h<N>/issue-<n>의 워크트리를 만들고 러너를 최대 (workerRetries+1)번 실행해 .harness/worker-result.md를 검사한다.
// stdout에는 한 줄 JSON(시작·종료 main 해시, 시도 횟수, model(실제로 띄운 모델 타입), replacedFrom·replacedReason(대체됐을 때), 워크트리 이름)만, 오류는 stderr에 `오류:` 한 줄.
// 지정 모델을 쓸 수 없으면(허용 목록 밖, CLI 없음) operator.config.json의 fallback을 순환한다. publicOnly 모델(muse)은 이슈 본문에 `공개 가능: 예`가 있을 때만 대체로 쓴다.
// 그 때문에 쓸 모델이 남지 않으면 status 막힘(종료 코드 1), 아예 쓸 모델이 없으면 종료 코드 2다. 러너를 띄우지 못한 경우(실행 실패)는 대체하지 않고 종료 코드 2다.
// 종료 코드: 0 성공, 1 막힘(모든 시도 실패), 2 설정·인자·모델·저장소 실패, 3 중단(stop-operator의 표시), 4 결정 필요(워커가 묻고 멈춤).
// 워커는 이슈가 정하지 않은 갈림길에서 고르지 않고 .harness/worker-question.md를 쓰고 멈춘다(결정 8-38). 그러면 status 결정필요와 질문 파일 경로만 낸다(본문은 내지 않는다).
// 오퍼레이터가 <지정 저장소 클론>/.drafts/answer-<n>-h<N>.md에 결정을 쓰고 --answer yes로 다시 부르면 같은 워크트리·브랜치에서 이어 한다.
// 이어 하기는 질문 기록(handoffs/h<N>/question-<n>.json, 오퍼레이터가 쓰지 못하는 곳)이 있을 때만 된다. 같은 하달 재작업 통로가 아니다. 질문은 이슈마다 MAX_QUESTIONS번까지.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('run-worker', process.argv.slice(2));
}
