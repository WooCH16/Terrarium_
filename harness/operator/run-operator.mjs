// 오퍼레이터 작업 세션 시작: node run-operator.mjs --issues <n,n,...> [--handoff h<N>]
// stdout에는 보고 줄(#번호 | 상태 | url)만, 설정·인자·gh 오류는 한국어 한 줄 + 종료 코드 2.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('run-operator', process.argv.slice(2));
}
