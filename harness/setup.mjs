// 실행 폴더를 만든다: node setup.mjs --run <dir> [--repo <owner/name> [--create-repo]] [--project <git 폴더>] [--no-clone | --refresh] [--advisor-stub]
//   --create-repo: 지정 저장소가 없으면 비공개로 만든다(결정 8-28). 이 깃발이 만들기 동의다(--repo로 이름을 준 때).
//                  이미 있으면 만들지 않는다. 공개 저장소를 비공개로 바꾸거나 지우지 않는다. --no-clone·--refresh와 함께 쓸 수 없다
//   --repo가 없으면(결정 8-46): <로그인 계정>/harness-issues-<대상 프로젝트 이름>을 묻지 않고 비공개로 만든다. 같은 폴더면 다시 쓰고, 이름만 같으면 -2를 붙인다
//   --project: 대상 프로젝트로 쓸 로컬 git 저장소(main 브랜치 필요). 실행 폴더에 복제하고 원래 저장소와의 연결(origin)은 끊는다.
//              없으면 시험용 메모 프로그램(fixtures/memo)을 쓴다
//   --no-clone: 지정 저장소에 접속하지 않고 빈 저장소로 클론 자리를 만든다(시험용)
//   --refresh: 규칙(CLAUDE.md)·에이전트·설정만 다시 쓴다. 클론, 대상 프로젝트, 로그, 기록은 건드리지 않는다
//   --check (--refresh와): 다시 쓰면 달라지는 파일만 {"changed":[...]} 한 줄로 알리고 아무것도 쓰지 않는다(앱의 규칙 갱신 알림)
//   --backup (--refresh와): 달라지는 파일의 옛 내용을 <실행 폴더>/.harness-backup/<시각>/에 남기고 쓴다
//   --advisor-stub: advisor 자리에 어드바이저 대역(stubs/advisor-stub.md)을 설치한다(시험용)
//   --target-repo <owner/name>: 대상 프로젝트의 GitHub 저장소(결정 8-32). harness.json의 targetRepo·targetRemote가 된다. 없으면 로컬 흐름(run-reflect)으로 돈다
//   --target-remote <주소>: push 주소(기본 https://github.com/<owner/name>.git, 시험은 로컬 bare 저장소)
//   --add-workflows | --no-workflows: 대상 저장소에 하네스 워크플로 틀(harness/github/workflows/)을 넣을지. 동의하면 브랜치 하나(harness/add-workflows)와
//                  PR 하나만 만든다(main에는 쓰지 않는다. 머지는 사용자가 한다). 둘 다 없고 터미널이면 묻는다(기본은 넣지 않음). --refresh와 함께 써서 나중에 넣을 수 있다
//   --test-command <명령>: 기본 CI의 시험 명령(기본 npm test). --ci-workflow <파일.yml>: 대상 저장소의 자기 CI(workflow_call, ref 입력)를 쓴다(기본 CI 파일은 넣지 않는다)
// 지정 저장소가 PRIVATE가 아니면(--no-clone, --refresh 제외) 아무것도 쓰지 않고 종료 코드 2로 끝난다.
// --repo가 owner/name 형식이 아니거나, --refresh에서 기존 harness.json의 지정 저장소와 다르면 아무것도 쓰지 않고 종료 코드 1로 끝난다.
// HARNESS_GH_BIN은 시험용이다(gh 대신 쓸 실행 파일 또는 .mjs 스크립트).
// 실행은 harness/bin의 실행 파일(Rust)이 한다. 이 파일은 명령 모양(node <하네스>/setup.mjs)을 지키는 얇은 진입점이다(결정 8-69·8-77).
// 실행 파일이 없으면 아무것도 쓰지 않고 종료 코드 127로 끝난다(예전의 Node 구현은 지웠다).
import { runNative } from './native.mjs';

process.exit(runNative('setup', process.argv.slice(2), { HARNESS_NATIVE_NODE_EXEC: process.execPath }));
