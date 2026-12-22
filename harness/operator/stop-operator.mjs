// 하달 중단: node stop-operator.mjs --handoff h<N>
// 중단 표시(stopped.json)를 먼저 쓰고, session.json이 적은 pid를 종료하고, 그 하달의 이름 공간만 정리한다.
// 성공하면 아무것도 출력하지 않고 종료 코드 3(중단). 실패는 오류 한 줄과 종료 코드 2.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('stop-operator', process.argv.slice(2));
}
