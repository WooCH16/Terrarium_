// 반영: 리뷰어가 허용한 40자리 해시의 커밋만 main에 병합한다(오퍼레이터 반영 모드).
// 사용법: node merge-adapter-land.mjs --handoff h<N>. stdout에는 보고 줄(#번호 | 상태 | url)만, 오류는 stderr에 `오류:` 한 줄.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('merge-adapter-land', process.argv.slice(2));
}
