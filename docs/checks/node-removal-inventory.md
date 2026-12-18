# Node 구현 제거 인벤토리 (결정 8-77)

2026-12-18. [plan-rust-port.md](../plan-rust-port.md)의 "Node 코드는 마지막 단계에서 소유자 판단으로만 지운다"를 소유자가 목표로 맡겼고(CI에 Rust 빌드를 넣고, 통과하면 Node 구현을 제거), 어시스턴트가 범위를 정했다.

## 한 줄 결론

**실행 경로에서는 Node 구현을 모두 걷어 냈다.** 진입 파일(`node <하네스>/…mjs`)은 하네스 실행 파일(`harness/bin/terrarium-harness.exe`, Rust)만 부르고, 실행 파일이 없거나 시작하지 못하면 Node로 돌지 않고 닫는다(명령은 종료 코드 127, 안전장치 훅은 거부 2). **Node 모듈 파일 자체는 대부분 남겼다.** 그것은 이제 어떤 진입 파일에서도 실행되지 않고, 시험과 대조의 기준 구현(oracle)으로만 쓰인다. 지우지 못한 이유와 다시 여는 조건은 아래에 있다.

## 지운 것

| 무엇 | 크기 |
|---|---|
| `harness/guard.mjs`의 Node 판정 본체(역할 인자 검사, gh 공개 여부 조회, 경로 풀기, 로그 쓰기) | 144줄 삭제(진입 6줄이 남음) |
| `harness/setup.mjs`의 Node 구현(실행 폴더 만들기, 규칙·스킬·훅 쓰기, 워크플로 PR) | 343줄 삭제(머리말 사용법과 진입 3줄이 남음) |
| `preflight.mjs`·`agy-verify.mjs`·`compact-notice.mjs`·`worker/agy-guard.mjs`·`worker/agy-mcp.mjs`의 명령줄 실행 본문 | 각 6~17줄 삭제, 진입 한 줄로 |
| 명령 진입 파일 14곳(`operator/*.mjs`)의 "실행 파일이 없으면 Node로" 폴백 | 합계 39줄 삭제(분리 실행 `cliEntry` 호출 포함), 14줄 추가 |
| `native.mjs`의 "없으면 null을 돌려 Node 구현을 쓴다"와 가드의 Node 판정 복귀 | 닫힘으로 바뀜 |
| Node 쪽(실행 파일이 없는 하네스의 진입 파일)을 기준으로 비교하던 대조 스크립트 6개 | 합계 898줄. `entry-diff`, `merge-diff`, `push-diff`, `agy-diff`, `setup-diff`, `agy-verify-diff` |

## 남긴 것과 이유

남긴 Node 모듈(표의 `기준`·`진입+기준`)을 지우지 않은 이유는 넷이다. 하나라도 풀리면 그 묶음은 지울 수 있다.

1. **명령 시험이 Node `main`에 기대고 있다.** `scripts/parity/command-tests.mjs`는 시험 파일 20개를 그대로 돌리되, 모듈 로드 훅이 Node의 `main`을 이름만 바꿔 두고 그 자리에 Rust 실행 파일을 부르는 `main`을 끼운다. 시험이 같은 모듈에서 불러 쓰는 다른 내보내기(도우미, 상수)는 원본이다. 모듈 파일을 지우면 시험이 파일을 불러오지 못해 Rust 명령의 시험 범위(759번의 호출)도 함께 사라진다. 이 시험을 실행 파일을 직접 부르는 시험으로 다시 써야 지울 수 있다.
2. **골든이 없는 영역이 있다.** 판정(안전장치)과 함수 단위(잎 모듈, 합치기 판단, 명령 판별, 실행 모듈)는 입력과 기대값을 `rust/tests/golden/`에 얼려 `cargo test`가 Node 없이 재생한다. 그러나 설정·흐름·파일·프로세스·사전 점검 무작위 대조는 입력이 임시 파일과 폴더에 기대어 얼릴 수 없고, 명령 단위의 대조(`worker-diff`, 직접 대조)는 Node `main`을 실제로 돌려야 한다.
3. **Electron 앱과 앱 시험이 직접 불러 쓴다.** `app/main.js`가 `operator/model-exec.mjs`를, `app/lib/workerlimit.mjs`가 `operator/worker-slots.mjs`를, 앱 시험이 `operator/config.mjs`·`protocol.mjs`·`run-operator.mjs`·`run-worker.mjs`·`agy-check.mjs`를 불러 쓴다. 목표가 "app 전체를 남긴다"였으므로 이 모듈들은 남는다.
4. **골든을 다시 만드는 기준이 Node다.** `node scripts/parity/freeze-golden.mjs`가 Node 기준 구현으로 기대값을 계산한다. Rust 동작을 일부러 바꿀 때는 이 기준이나 골든을 함께 고쳐야 한다.

다시 여는 조건: 명령 시험을 실행 파일 기반으로 옮기고(또는 소유자가 그 시험의 퇴역을 승인하고), 얼리지 못한 무작위 대조의 입력을 폴더 모양까지 얼리는 방법을 정한 뒤, Electron 앱의 직접 불러 쓰기를 끊는 것(앱은 Rust 껍데기가 대신한다)이다. 그때 이 표의 `기준` 모듈을 묶음마다(잎 → 명령 → 안전장치 순서가 아니라, 다른 파일이 불러 쓰지 않는 것부터) 지운다.

## 파일별 분류

`분류`: **진입**은 명령 모양을 지키는 얇은 진입 파일, **진입+기준**은 진입 파일이면서 Node `main`(또는 함수)이 시험의 기준으로 남은 것, **기준**은 어떤 진입 파일도 실행하지 않고 시험·대조·앱 시험만 불러 쓰는 Node 구현, **연결**은 진입 파일이 실행 파일을 부르는 코드, **시험 도구**는 가짜 세션·확인 도구, **Pi**는 Pi가 직접 읽는 JavaScript.

이 표는 `harness/test/node-inventory.test.mjs`가 `git ls-files`와 같은지 검사한다(시험 파일과 `harness/fixtures/`는 제외). 파일을 더하거나 지우면 이 표를 함께 고쳐야 시험이 통과한다.

<!-- inventory:start -->
| 파일 | 분류 | 이유 |
|---|---|---|
| `harness/agy-verify.mjs` | 진입+기준 | 진입 파일. verifyAgy는 agy-verify 시험의 기준이다. 명령줄 실행 본문은 지움 |
| `harness/compact-notice.mjs` | 진입+기준 | 훅 명령의 진입 파일. noticeText는 시험이 쓴다. 명령줄 실행 본문은 지움 |
| `harness/config.mjs` | 기준 | 설정 읽기의 Node 기준 구현. 시험 2개 파일이 쓴다 |
| `harness/e2e/agy-closed.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/agy-hookfail.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/agy-worker.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/claude-worker.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/fakes/bad-worker.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/jev-probe.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/scenario.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/verify.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/github-workflows.mjs` | 기준 | 워크플로 틀 목록의 Node 기준 구현. 시험이 쓴다 |
| `harness/guard-command.mjs` | 연결 | 훅 명령 문자열을 만든다(setup·launch·시험이 쓴다) |
| `harness/guard.mjs` | 진입 | 훅 명령(`node "<하네스>/guard.mjs"`)의 모양을 지킨다. 판정은 실행 파일이 하고, 실행 파일이 없거나 믿을 수 없게 끝나면 거부한다(Node 판정 본체 약 140줄을 지움) |
| `harness/native.mjs` | 연결 | 진입 파일이 실행 파일을 부르고, 없으면 닫는 곳(결정 8-77) |
| `harness/operator/agy-check.mjs` | 기준 | agy 확인 기록의 Node 기준 구현. 앱 시험(gemini)이 불러 쓴다 |
| `harness/operator/agy-home.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/ask-advisor.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/background.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/config.mjs` | 기준 | 오퍼레이터 설정의 Node 기준 구현. 시험 7개 파일과 앱 시험(gemini)이 불러 쓴다 |
| `harness/operator/decision.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/e2e/smoke.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/operator/env-file.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/github-flow.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/handoff.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/issue-body.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/jev-review.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/jev.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/launch.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/merge-adapter-enqueue.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/merge-adapter-land.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/merge-adapter.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/model-exec.mjs` | 기준 | 모델 실행 도우미의 Node 기준 구현. Electron 앱(main.js)이 launcher를 직접 불러 쓴다 |
| `harness/operator/profiles.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/protocol.mjs` | 기준 | 프로토콜 상수·보고서 읽기의 Node 기준 구현. 시험 3개 파일, 기준 모듈 14곳, 앱 시험(robust)이 불러 쓴다 |
| `harness/operator/push-branch.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/report.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/result-draft.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/route-issue.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/run-operator.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/run-reflect.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/run-research.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/run-reviewer.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/run-train.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/run-worker.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/runners.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/stop-operator.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/wait-operator.mjs` | 진입+기준 | 명령 진입 파일. 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. 명령줄 실행은 실행 파일만 부른다(폴백 지움) |
| `harness/operator/worker-env.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 |
| `harness/operator/worker-slots.mjs` | 기준 | 동시 워커 수의 Node 기준 구현. 앱(workerlimit)이 하네스 폴더에서 직접 불러 쓴다 |
| `harness/policy.mjs` | 기준 | 안전장치 판정의 Node 기준 구현. 판정 코퍼스·무작위 변형(골든)을 만드는 기준이고, 11개 시험 파일과 launch·run-reviewer 등 기준 구현이 불러 쓴다. 훅은 더 이상 이 파일을 실행하지 않는다 |
| `harness/preflight.mjs` | 진입+기준 | 진입 파일. 함수(runPreflight·formatReport)는 preflight 시험과 무작위 대조의 기준이다. 명령줄 실행 본문은 지움 |
| `harness/setup.mjs` | 진입 | 앱 설치 화면과 사용자가 부르는 명령 모양을 지킨다. 실행은 실행 파일이 하고, 없으면 종료 코드 127(Node 구현 약 340줄을 지움) |
| `harness/stubs/advisor-stub.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/stubs/operator-stub.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/supervisor.mjs` | 연결 | 세션 감독자(Job 개체) 명령을 감싼다. launch.mjs의 Node 구현과 시험이 쓴다 |
| `harness/worker/agy-guard.mjs` | 진입+기준 | agy 훅 명령의 진입 파일. judge는 agy-guard 시험과 agy 대조(agy-diff)의 기준이다. 명령줄 실행 본문은 지움 |
| `harness/worker/agy-mcp.mjs` | 진입+기준 | agy MCP 서버 명령의 진입 파일. handle은 시험이 쓴다. 명령줄 실행 본문은 지움 |
| `harness/worker/pi-ask.js` | Pi | Pi가 확장으로 직접 읽는 JavaScript라 Rust로 옮길 수 없다(계획의 "JavaScript로 남는 것") |
<!-- inventory:end -->

## 시험 쪽에서 바뀐 것

| | 닫기 전(`8ce7303`, 실행 50310711437) | 닫은 뒤(`74079dd`, 실행 50317134903) |
|---|---|---|
| ubuntu `harness-unit` 빠른 시험 | 692개, 통과 682, 건너뜀 10 | 694개, 통과 666, 건너뜀 28 |
| ubuntu `harness-unit` 느린 시험 | 383개, 통과 377, 건너뜀 6 | 383개, 통과 300, 건너뜀 83 |
| 윈도우 `harness-fast`(실행 파일을 만든 뒤) | 없음 | 694개, 통과 685, 건너뜀 9, 실패 0 |
| 윈도우 `harness-slow`(실행 파일을 만든 뒤) | 없음 | 383개, 통과 383, 건너뜀 0, 실패 0 |

- 시험 개수는 줄지 않았다(+2: 가드 위임 시험을 6개에서 8개로 다시 썼다). **실행 파일이 있어야 도는 시험 95개는 ubuntu에서 건너뛰고(`skipNoNative`, 건너뛴 사유가 시험 출력에 남는다) 윈도우 갈래에서 돈다.** 이 시험들은 진입 파일을 자식 프로세스로 띄우는 것이라 실행 파일 없이는 닫힌 동작만 보인다. 가드(`guard.test`), 설치(`setup.test`), 하달 스모크(`operator-smoke.test`) 파일은 전부, 그 밖의 파일 열여섯 곳(앱 시험 `robust.test` 하나 포함)은 해당 시험만 표시했다.
- 다시 쓴 시험: `guard-delegate.test.mjs`(8개). 실행 파일이 없을 때 가드는 거부, 명령은 종료 코드 127로 닫힘을 진입 파일 21곳 모두에서 확인한다(없는 경우와 시작하지 못하는 경우).
- 윈도우 갈래는 이 시험들을 윈도우에서 처음 돌렸다. 러너의 짧은 임시 경로(`RUNNER~1`)는 `TEMP`를 긴 경로로 바꿔 피했다(문제 기록 58).

## 대조 단계(`run-all.mjs`) 34개의 분류

| 단계 | 분류 | 비고 |
|---|---|---|
| cargo build, cargo test | 그대로 | `cargo test`는 이제 골든 재생 5개를 포함한다. Node가 PATH에 없어도 통과한다 |
| 정책 코퍼스 1,759건, 함수 코퍼스 1,181건 | 골든(원래 저장된 기록) | `rust/tests/golden.rs`가 Node 없이 재생한다 |
| 무작위 정책 16,565건 | 골든(전부) | `rust/tests/golden/policy-variants.jsonl` |
| 무작위 잎 모듈·합치기 판단·명령 판별·실행 모듈 | 골든(표본 5,320건, 함수당 150건 이하) + 전체는 Node 기준으로 계속 | 표본은 `fn-*.jsonl`. 전체 규모(각 1.3만~4만 건)는 파일이 너무 커서 얼리지 않았다 |
| 무작위 설정·흐름·파일·프로세스·사전 점검 | 얼리지 못함, Node 기준으로 계속 | 입력이 임시 파일·폴더에 기댄다 |
| 무작위 앱 로직 | Node 기준으로 계속 | 앱이 Node로 남는다 |
| 직접 대조(Jev 가짜 서버, 실행 파일 찾기, 세션 관찰, 정리) | 그대로 | 모듈을 직접 불러 Rust와 비교한다 |
| 명령 시험(Rust main), 워커 대조 | 그대로 | Node `main`을 바꿔 끼우는 방식이라 `main`이 남아야 한다(위 이유 1) |
| 진입 파일·합치기·올리기·트레인·agy 훅·묻기·설치·agy 확인 대조(여섯) | **퇴역** | Node 쪽 진입 파일이 닫혀 비교 대상이 없다. 마지막으로 통과한 때: `f9fe986`(실행 50302248969), 골든 포함 `8ce7303`(실행 50310711437). 같은 동작은 이제 윈도우 `harness-fast`·`harness-slow`에서 실행 파일을 쓴 시험(`setup.test` 등)으로 본다 |
| guard 파일시스템 | 바꿔서 유지 | 진입 파일(`guard.mjs`)을 거친 것과 실행 파일을 직접 부른 것이 같고, `harness/bin`·`native.mjs`를 만들거나 바꾸는 쓰기 125개가 모두 거부되는지 본다 |

퇴역한 여섯 대조를 다시 돌리려면 `git worktree add <폴더> 8ce7303`로 그 시점의 하네스를 꺼내 그 안에서 `node scripts/parity/run-all.mjs`를 돌린다.

## 확인하지 못한 것

- **업그레이드 연습**(`rust/shell/test/upgrade.mjs`)은 새 확인 둘(설치된 `guard.mjs`가 설치된 실행 파일로 판정한다: 처음 설치 뒤와 업데이트 뒤)을 넣고 이 PC에서 돌렸다. 18개 항목이 모두 통과했고 설치해 둔 Terrarium은 그대로였다. 실제 데이터가 있는 0.3.15에서 올라가는 것은 전과 같이 연습하지 못했다.
- **셸 시험**(`rust/shell/test/run.mjs`)은 이 PC에서 돌렸다. 첫 실행에서 스모크 51개 중 "오퍼레이터를 두 번 누르면 그 하달의 워커 2명이 보인다"가 한 번 실패했고, 곧바로 다시 돌리자 51개 모두 통과했다(릴리스 스킬의 "스모크는 가끔 흔들린다" 절차). 이 항목의 흔들림은 문제 기록의 남은 일에 적었다.
- **Electron 판 `npm run dist`**는 `predist`로 실행 파일을 만들어 넣게 고쳤지만 이번에 돌려 보지 않았다(릴리스는 Rust 판 `scripts/build-release.mjs`로 만든다).
- 실행 파일이 아예 없는 개발 폴더(처음 받은 직후)는 이제 안전장치 훅이 모든 도구 호출을 거부한다. `node scripts/build-native.mjs`를 먼저 돌려야 하며 README에 적었다.
- 세션 감독자(결정 8-75, 로컬 브랜치 `WooCH16/rust-server-operator`의 `ea03687`)는 합치지 않았다. 그 커밋은 `supervisor.mjs`·`launch.mjs`를 고쳐서, 합치려면 이번 변경과 충돌하는 부분을 손으로 풀어야 한다.
