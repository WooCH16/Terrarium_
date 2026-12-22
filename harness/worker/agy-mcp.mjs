// agy 워커의 ask_operator(MCP, stdio, 의존성 없음). 묻고 기다리는 통로는 Pi 확장(pi-ask.js)의 것을 그대로 쓴다.
// 설정에는 timeoutSeconds: -1을 둔다(기본 3분이면 답을 기다리지 못한다, T8 2차).
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exit(runNative('agy-mcp', process.argv.slice(2)));
}
