// 합치기 큐: 이슈 브랜치를 통합 브랜치 integration/h<N>에 차례로 합쳐 테스트한다(오퍼레이터 작업 모드).
// 사용법: node merge-adapter-enqueue.mjs --handoff h<N>. stdout에는 보고 줄(#번호 | 상태 | url)만, 오류는 stderr에 `오류:` 한 줄.
// 오래 걸릴 수 있다: 이슈마다 테스트 시간 제한과 전체 제한 시간이 있고, 백그라운드 모드는 없다.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('merge-adapter-enqueue', process.argv.slice(2));
}
