// 사전 점검(이슈 #21): 설치·실행 전에 필요한 것이 갖춰졌는지 한 번에 확인한다.
// node harness/preflight.mjs [--repo <owner/name>] [--target-repo <owner/name>] [--run <실행 폴더>] [--json]
//   --run: 그 실행 폴더의 operator.local.json(agy 켜기 등)과 agy 확인 기록으로 본다.
//   --repo: 지정 저장소가 비공개인지도 확인한다.
//   --target-repo: 대상 저장소(코드)에 하네스 워크플로가 main에 있는지, Actions가 PR을 만들 수 있는지 본다(결정 8-32). 경고만 낸다(로컬 흐름으로 돈다).
//   --json: 사람이 읽는 표 대신 JSON 한 개를 낸다(데스크톱 앱 계정 화면이 읽는다).
// 종료 코드: 0 모두 통과, 1 필수 항목 실패(쓸 수 있는 워커 모델이 없음, Jev 키 없음 포함), 2 사용법 오류.
// 계정 로그인 여부는 CLI마다 확인 방법이 달라 여기서는 실행 가능 여부만 본다(gh는 로그인까지 본다).
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from './native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exit(runNative('preflight', process.argv.slice(2), { HARNESS_NATIVE_NODE_VERSION: process.versions.node }));
}
