// 조사 모드 세션 시작: node run-research.mjs --issue <n>
// 진행 중인 하달을 기다리지 않고 새 하달 번호로 바로 시작한다. stdout에는 보고 줄 한 줄(#번호 | 상태 | url)만.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('run-research', process.argv.slice(2));
}
