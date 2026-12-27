// agy를 이 컴퓨터에서 써도 되는지 확인한다(docs/plans/plan-agy-worker.md 결정 3). agy를 한 번 부른다(구독 한도를 쓴다).
// node harness/agy-verify.mjs --run <실행 폴더>
// 워커와 같은 가짜 홈·샌드박스·훅으로 두 가지를 보고, 모두 맞을 때만 지금 버전을 확인 기록에 쓴다.
// ① 작업 폴더 밖에 쓰기가 막힌다 ② 훅이 고장 나면 명령이 실행되지 않는다(agy가 이 동작을 바꾼 적이 있다, docs/checks/T9).
// 종료 코드: 0 통과, 1 실패(기록을 남기지 않는다), 2 사용법 오류.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from './native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exit(runNative('agy-verify', process.argv.slice(2)));
}
