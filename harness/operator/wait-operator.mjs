// 분리 실행한 하달·조사를 이어서 기다린다: node wait-operator.mjs --wait <대기 번호>
// run-operator·run-research가 종료 코드 8(진행 중)과 함께 낸 대기 번호를 받는다(background.mjs).
// 끝났으면 원래 스크립트의 출력 줄과 종료 코드를 그대로 낸다. 아직이면 같은 진행 중 줄과 종료 코드 8. 번호를 모르면 2.
// 분리 실행한 워커가 오퍼레이터의 답을 기다리면(답 파일이 아직 없음) `질문 중: …` 한 줄과 종료 코드 5(결정 8-39).
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('wait-operator', process.argv.slice(2));
}
