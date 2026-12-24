# Node 구현 제거 인벤토리 (결정 8-77)

2026-12-18. [plan-rust-port.md](../../plans/plan-rust-port.md)의 "Node 코드는 마지막 단계에서 소유자 판단으로만 지운다"를 소유자가 목표로 맡겼고(CI에 Rust 빌드를 넣고, 통과하면 Node 구현을 제거), 어시스턴트가 범위를 정했다.

## 한 줄 결론

**제품 폴더(`harness/`)에서 Node 구현을 걷어 냈다. 일부는 지웠고(14개 모듈) 나머지는 삭제가 아니라 옮김이다.** 진입 파일(`node <하네스>/…mjs`)은 하네스 실행 파일(`harness/bin/terrarium-harness.exe`, Rust)만 부르고, 실행 파일이 없거나 시작하지 못하면 Node로 돌지 않고 닫는다(명령은 종료 코드 127, 안전장치 훅은 거부 2). 판정·프로토콜·설정·흐름·명령 본문을 가진 Node 모듈 26개는 `scripts/parity/oracle/`("대조용 scripts")로 옮겼다. 설치 파일에는 들어가지 않고 어떤 진입 파일도 실행하지 않는다. **그 사본을 지우지는 못했다**: 명령 시험이 Node `main`을 Rust 호출로 바꿔 끼워 돌리고, 골든을 만드는 기준이 Node이며, 남는 소비자가 닿는 기준 구현만 남았기 때문이다(아래 "지우지 못한 이유"). 14개 모듈은 시험을 실행 파일 기반으로 옮긴 뒤 **지웠다**(결정 8-78, 8-79). `harness/`에 남은 Node 파일은 진입 21, 앱 사용 5(Electron 앱이 설치 폴더에서 직접 쓰는 구현), 연결 1, Pi 1, 시험 도구 11, 시험·시험 자료 70개다.

## 지운 것

| 무엇 | 크기 |
|---|---|
| `harness/guard.mjs`의 Node 판정 본체(역할 인자 검사, gh 공개 여부 조회, 경로 풀기, 로그 쓰기) | 144줄 삭제(진입 6줄이 남음) |
| `harness/setup.mjs`의 Node 구현(실행 폴더 만들기, 규칙·스킬·훅 쓰기, 워크플로 PR) | 343줄 삭제(머리말 사용법과 진입 3줄이 남음) |
| `preflight.mjs`·`agy-verify.mjs`·`compact-notice.mjs`·`worker/agy-guard.mjs`·`worker/agy-mcp.mjs`의 명령줄 실행 본문 | 각 6~17줄 삭제, 진입 한 줄로 |
| 명령 진입 파일 14곳(`operator/*.mjs`)의 "실행 파일이 없으면 Node로" 폴백 | 합계 39줄 삭제(분리 실행 `cliEntry` 호출 포함), 14줄 추가 |
| `native.mjs`의 "없으면 null을 돌려 Node 구현을 쓴다"와 가드의 Node 판정 복귀 | 닫힘으로 바뀜 |
| Node 쪽(실행 파일이 없는 하네스의 진입 파일)을 기준으로 비교하던 대조 스크립트 6개 | 합계 898줄. `entry-diff`, `merge-diff`, `push-diff`, `agy-diff`, `setup-diff`, `agy-verify-diff` |

## 제품 폴더에서 옮긴 것과 지우지 못한 이유

Node 모듈 26개(표의 `기준`)는 `scripts/parity/oracle/`로 옮겼다. `harness/`와 설치 파일에는 없고 어떤 진입 파일도 불러 쓰지 않는다. 지우지 않은 이유는 셋이다. 하나라도 풀리면 그 묶음은 지울 수 있다.

1. **명령 시험이 Node 모듈에 기대고 있다.** `scripts/parity/command-tests.mjs`는 시험 파일 20개를 그대로 돌리되, 모듈 로드 훅이 Node의 `main`을 이름만 바꿔 두고 그 자리에 Rust 실행 파일을 부르는 `main`을 끼운다. 시험이 같은 모듈에서 불러 쓰는 다른 내보내기(도우미, 상수)와 그 모듈이 불러 쓰는 모듈 묶음이 원본이다. 모듈 파일을 지우면 시험이 파일을 불러오지 못해 Rust 명령의 시험 범위(746번의 호출, 실행 50333236277의 `명령 시험(Rust main)` 기록)도 함께 사라진다. 그래서 `main`만 쓰던 시험은 `harness/test/helpers/rust-commands.mjs`의 `rustMain`으로 실행 파일을 곧바로 부르게 바꾸고(실행 파일이 없으면 `skipNoRustCmd`로 건너뛴다. `command-tests.mjs`는 실행 파일 없이는 돌지 않고 명령마다 호출이 한 번 이상이어야 통과하므로, 건너뛰어서 초록이 되는 일은 CI의 `rust (commands)`에서 막힌다) 모듈을 지웠다. 아직 남은 모듈은 시험이 그 모듈의 다른 내보내기(함수·상수·오류 클래스)를 쓰거나 대조·앱·e2e 도구가 불러 쓴다.
2. **골든이 없는 영역이 있다.** 판정(안전장치)과 함수 단위(잎 모듈, 합치기 판단, 명령 판별, 실행 모듈)는 입력과 기대값을 `rust/tests/golden/`에 얼려 `cargo test`가 Node 없이 재생한다. 그러나 설정·흐름·파일·프로세스·사전 점검 무작위 대조는 입력이 임시 파일과 폴더에 기대어 얼릴 수 없고, 명령 단위의 대조(`worker-diff`, 직접 대조)는 Node `main`을 실제로 돌려야 한다.
3. **골든을 다시 만드는 기준이 Node다.** `node scripts/parity/freeze-golden.mjs`가 Node 기준 구현으로 기대값을 계산한다. Rust 동작을 일부러 바꿀 때는 이 기준이나 골든을 함께 고쳐야 한다.

**삭제 후보를 쟀고 14개를 지웠다(1차 6개, 2차 8개).** 1차: 남는 소비자(명령 시험 20개 파일, `harness/test` 밖의 모든 JS: 대조 스크립트·앱·`e2e`·`stubs`·시험 도우미)가 직접·간접으로 닿지 않는 기준 구현이 6개였다(`agy-verify`, `compact-notice`, `config`, `github-workflows`, `worker/agy-guard`, `worker/agy-mcp`). 이들의 소비자는 각자의 함수 시험뿐이어서, 그 시험을 진입 파일을 거쳐 실행 파일(Rust)의 출력을 보는 시험으로 다시 쓰고(`harness/test`에서 실행 파일이 필요한 시험은 `skipNoNative`) 모듈을 지웠다. 다시 재면 후보가 0개다: `node scripts/parity/oracle-consumers.mjs`(`--reached`를 주면 닿는 쪽과 그 소비자도 보인다).

**지운 Node 시험·모듈 → 대응 시험**

| 지운 모듈 | 바꾼 시험 파일(개수) | 대응하는 시험 |
|---|---|---|
| `agy-verify`(`verifyAgy`) | `agy-verify.test` 3 → 3 | 진입 파일 `agy-verify.mjs --run`을 가짜 agy로 돌려 종료 코드와 출력(실패 이유)을 같은 판정 기준으로 비교 |
| `compact-notice`(`noticeText`) | `compact-notice.test` 2 → 2 | 진입 파일 `compact-notice.mjs --config`의 출력을 본다(설정이 있을 때 보존 노트·기록 문서 경로, 없을 때 경로 없이) |
| `github-workflows`(`workflowFiles`) | `setup-workflows.test` 5 → 5 | 마지막 시험을 `setup --add-workflows --ci-workflow/--test-command`가 만든 브랜치의 파일을 읽는 것으로 바꿈 |
| `config`(`loadCoordinatorConfig`) | `config.test` 9 → 6, `rules.test` 수정 | 값 시험 5개는 `coordinator.config.json`을 직접 읽는다. **로더의 검증 시험 4개는 지웠다**: 이 로더는 제품 어디에서도 읽지 않던 Node 전용 코드(Rust에 대응 없음)였고, 그 시험이 지키던 모양(알려진 키만, 수치는 1 이상 정수, 허용 모델·중복 없음)은 데이터 파일을 직접 보는 시험 1개가 대신 본다 |
| `worker/agy-guard`(`judge`), `worker/agy-mcp`(`handle`) | `agy-guard.test` 12 → 12 | 훅 판정 시험 여섯 개와 MCP 서버 시험을 진입 파일 `agy-guard.mjs <작업 폴더>`·`agy-mcp.mjs`로 같은 입력·같은 기대(허용 null, 막으면 이유 글, 질문 파일을 거치는 허용·거부·무응답, JSON-RPC 응답)로 옮김 |

시험 합계(1차): 31개 → 28개(순감소 3개는 위 `config`의 로더 검증 4개를 지우고 모양 시험 1개를 더한 것 하나뿐이며, 이유는 위에 적었다).

2차(결정 8-79): 명령 시험 파일이 `main`만 쓰거나, 쓰던 함수 시험을 Rust 단위 시험으로 옮길 수 있던 모듈 여덟 개를 지웠다. 시험은 `rustMain`으로 실행 파일을 곧바로 부른다.

| 지운 모듈 | 바꾼 시험 파일(개수) | 대응하는 시험 |
|---|---|---|
| `wait-operator` | `background.test` 10 → 10 | `rustMain('wait-operator')`로 같은 인자·환경·가짜 함수. 지난 비교 기록의 호출 수(8번)와 같다 |
| `run-research` | `operator-research-stop.test`, `roles-base.test` 개수 그대로 | `rustMain('run-research')`(호출 22번 중 안전장치 훅 시험 하나는 실행 파일이 있어야 도는 `skipNoNative` 시험 안에 있다) |
| `run-reflect` | `operator-merge.test`, `operator-rework.test`, `roles-base.test` 개수 그대로 | `rustMain('run-reflect')` |
| `merge-adapter-enqueue`, `merge-adapter-land` | `operator-merge.test`, `operator-rework.test` 개수 그대로 | `rustMain('merge-adapter-enqueue')`, `rustMain('merge-adapter-land')` |
| `result-draft`(`main`, `draftText`) | `result-draft-facts.test` 3 → 3, `run8-fixes.test` 5 → 5 | `rustMain('result-draft')`. `draftText` 단언 한 줄(커밋이 없으면 `커밋 해시: 없음`)은 같은 시험 파일의 다른 시험이 `main` 출력에서 이미 같은 문구를 본다(`run8-fixes`의 R8-4) |
| `run-reviewer`(`main`, `workerTypeOf`, `latestReport`, `findIssueWorktree`, `readAdviceLog`, `MAX_ADVICE_CHARS`) | `run-reviewer.test` 19 → 17, `operator-rework.test` 15 → 14 | `main` 시험은 `rustMain('run-reviewer')`. 함수 시험 3개(`workerTypeOf`·`latestReport`, `findIssueWorktree`, 리뷰어 순환 5-3의 `workerTypeOf`)는 `rust/src/port/cmd/run_reviewer.rs`의 단위 시험 4개(`worker_type_reads_the_issue_body`, `latest_report_picks_the_last_report_and_checks_the_hash`, `report_actual_worker_model_beats_the_issue_body`, `issue_worktree_prefers_the_highest_handoff`)로 같은 입력·같은 기대로 옮겼다. `readAdviceLog`(실행 기록 읽기)는 시험 안의 세 줄 도우미로, `MAX_ADVICE_CHARS`(16000)는 시험 안의 상수로 바꿨다 |
| `ask-advisor`(`main`, `parseAdvisorReply`) | `advisor-escalation.test` 14 → 13 | `main` 시험 7개는 `rustMain('ask-advisor')`. `parseAdvisorReply` 시험 1개(답·답할 수 없음·모양 틀림 판정)는 `rust/src/port/cmd/ask_advisor.rs`의 단위 시험 2개(`reply_kinds_follow_the_first_line`, `malformed_output_is_unanswerable`)로 옮겼다. 같은 입력·같은 기대다 |

2차 시험 합계: Node 시험 순감소 4개(`parseAdvisorReply` 1, `run-reviewer`의 함수 시험 3)에 Rust 단위 시험 6개를 더했다(`cargo test --lib` 27 → 33). 순감소에 대응 시험이 없는 것은 없다.

**Electron 앱이 직접 불러 쓰는 것은 옮기지 않았다**(표의 `앱 사용` 5개). 앱은 `${harnessDir}/operator/…`를 설치 폴더에서 불러 쓰므로 제품 폴더에 있어야 한다. 이 5개 파일은 Node 구현 그대로 `harness/operator/`에 남은 것이다. 의존 묶음은 `model-exec`, `worker-slots`, `agy-check`와 그것이 부르는 `worker-env`, `kill-tree`다. `killTree`는 `launch.mjs`에서 `kill-tree.mjs`로 분리해 앱이 기준 구현(`launch`)을 끌어오지 않게 했다.

**설치 파일에 싣지 않는 것.** `harness/e2e/`와 `harness/stubs/*.mjs`는 개발·시험 도구라 `scripts/parity/oracle/`을 불러 쓰므로 두 설치 파일(Rust 판 `build-shell.mjs`, Electron 판 `app/package.json`)에서 거른다(`stubs/*.md`는 Rust `setup`이 읽으므로 싣는다). `node-inventory.test.mjs`가 "설치 파일에 실리는 파일의 상대 가져오기는 모두 실리는 파일을 가리킨다"를 검사한다.

다시 여는 조건: 남은 모듈의 함수 시험을 Rust 단위 시험(또는 골든)으로 옮기거나 소유자가 그 시험의 퇴역을 승인하고, `main`만 쓰는 시험은 `rustMain`으로 바꾸고, 얼리지 못한 무작위 대조의 입력을 폴더 모양까지 얼리는 방법을 정한 뒤, `scripts/parity/oracle/`를 묶음마다(다른 파일이 불러 쓰지 않는 것부터) 지운다. 순서는 `node scripts/parity/oracle-consumers.mjs --who`가 보이는 직접 소비자로 정한다.

## 파일별 분류

`분류`: **진입**은 명령 모양을 지키는 얇은 진입 파일, **앱 사용**은 Electron 앱이 설치 폴더에서 불러 쓰는 Node 구현, **연결**은 진입 파일이 실행 파일을 부르는 코드, **Pi**는 Pi가 직접 읽는 JavaScript, **기준**은 `scripts/parity/oracle/`로 옮긴 Node 구현(시험·대조·앱 시험만 불러 쓴다, `harness/` 밖), **시험 도구**는 가짜 세션·확인 도구(설치 파일에 싣지 않는다), **시험**은 시험 파일·도우미·자료(글롭 한 행에 여러 파일).

이 표는 `harness/test/node-inventory.test.mjs`가 `git ls-files`와 같은지 검사한다: `harness/` 아래 JavaScript 전부(시험·시험 자료는 글롭 행으로)와 `scripts/parity/oracle/` 전부가 대상이고, 모든 파일이 정확히 한 행에 들어가야 하며 모든 행이 한 파일 이상을 가리켜야 한다. 또 `기준`은 모두 `scripts/parity/oracle/` 안에, 그 밖의 분류는 모두 `harness/` 안에 있는지 본다. 파일을 더하거나 지우면 이 표를 함께 고쳐야 시험이 통과한다.

<!-- inventory:start -->
| 파일 | 분류 | 이유 |
|---|---|---|
| `harness/agy-verify.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/agy-verify.mjs`로 옮김 |
| `harness/compact-notice.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/compact-notice.mjs`로 옮김 |
| `harness/e2e/agy-closed.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/agy-hookfail.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/agy-worker.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/claude-worker.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/fakes/bad-worker.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/jev-probe.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/scenario.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/e2e/verify.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/fixtures/**` | 시험 | 시험용 메모 프로그램의 JavaScript 3개 파일(시험 자료) |
| `harness/guard.mjs` | 진입 | 훅 명령(`node "<하네스>/guard.mjs"`)의 모양을 지킨다. 판정은 실행 파일이 하고, 실행 파일이 없거나 믿을 수 없게 끝나면 거부한다(Node 판정 본체 약 140줄을 지움) |
| `harness/native.mjs` | 연결 | 진입 파일이 실행 파일을 부르고, 없으면 닫는 곳(결정 8-77) |
| `harness/operator/agy-check.mjs` | 앱 사용 | Electron 앱(`app/lib/gemini.mjs`)이 설치 폴더에서 직접 불러 agy 확인 기록·한도를 읽는다 |
| `harness/operator/ask-advisor.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/ask-advisor.mjs`로 옮김 |
| `harness/operator/e2e/smoke.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/operator/kill-tree.mjs` | 앱 사용 | `model-exec.mjs`가 불러 쓰는 프로세스 트리 끝내기. `launch.mjs`(기준 구현)와 나눠 앱이 기준 구현을 끌어오지 않게 했다 |
| `harness/operator/merge-adapter-enqueue.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/merge-adapter-enqueue.mjs`로 옮김 |
| `harness/operator/merge-adapter-land.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/merge-adapter-land.mjs`로 옮김 |
| `harness/operator/model-exec.mjs` | 앱 사용 | Electron 앱(`app/main.js`)이 설치 폴더에서 직접 불러 모델 실행기를 만든다 |
| `harness/operator/push-branch.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/push-branch.mjs`로 옮김 |
| `harness/operator/result-draft.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/result-draft.mjs`로 옮김 |
| `harness/operator/route-issue.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/route-issue.mjs`로 옮김 |
| `harness/operator/run-operator.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/run-operator.mjs`로 옮김 |
| `harness/operator/run-reflect.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/run-reflect.mjs`로 옮김 |
| `harness/operator/run-research.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/run-research.mjs`로 옮김 |
| `harness/operator/run-reviewer.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/run-reviewer.mjs`로 옮김 |
| `harness/operator/run-train.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/run-train.mjs`로 옮김 |
| `harness/operator/run-worker.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/run-worker.mjs`로 옮김 |
| `harness/operator/stop-operator.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/stop-operator.mjs`로 옮김 |
| `harness/operator/wait-operator.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/operator/wait-operator.mjs`로 옮김 |
| `harness/operator/worker-env.mjs` | 앱 사용 | `agy-check.mjs`가 불러 쓴다(앱이 쓰는 묶음) |
| `harness/operator/worker-slots.mjs` | 앱 사용 | Electron 앱(`app/lib/workerlimit.mjs`)이 설치 폴더에서 직접 불러 쓴다 |
| `harness/preflight.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/preflight.mjs`로 옮김 |
| `harness/setup.mjs` | 진입 | 앱 설치 화면과 사용자가 부르는 명령 모양을 지킨다. 실행은 실행 파일이 하고, 없으면 종료 코드 127(Node 구현 약 340줄을 지움) |
| `harness/stubs/advisor-stub.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/stubs/operator-stub.mjs` | 시험 도구 | 시험·점검 도구(가짜 세션·진짜 실행 확인). 하네스 안에서 쓰이지 않고 시험이 불러 쓴다(계획의 "JavaScript로 남는 것") |
| `harness/test/*.test.mjs` | 시험 | 하네스 시험 63개 파일(설치 파일에 들어가지 않는다). 하네스 실행 파일이 필요한 시험은 `skipNoNative`, 명령 시험용 실행 파일(cmd-replay)이 필요한 시험은 `skipNoRustCmd`로 표시 |
| `harness/test/helpers/*` | 시험 | 시험 도우미 4개 파일(설치 파일에 들어가지 않는다) |
| `harness/worker/agy-guard.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/worker/agy-guard.mjs`로 옮김 |
| `harness/worker/agy-mcp.mjs` | 진입 | 명령(또는 훅) 진입 파일의 얇은 껍데기. 실행은 실행 파일(Rust)이 하고 없으면 닫힌다. Node 구현은 `scripts/parity/oracle/worker/agy-mcp.mjs`로 옮김 |
| `harness/worker/pi-ask.js` | Pi | Pi가 확장으로 직접 읽는 JavaScript라 Rust로 옮길 수 없다(계획의 "JavaScript로 남는 것") |
| `scripts/parity/oracle/guard-command.mjs` | 기준 | 훅 명령 문자열을 만든다(setup·launch·시험이 쓴다) (옛 위치 `harness/guard-command.mjs`) |
| `scripts/parity/oracle/operator/agy-home.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/agy-home.mjs`) |
| `scripts/parity/oracle/operator/background.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/background.mjs`) |
| `scripts/parity/oracle/operator/config.mjs` | 기준 | 오퍼레이터 설정의 Node 기준 구현. 시험 7개 파일과 앱 시험(gemini)이 불러 쓴다 (옛 위치 `harness/operator/config.mjs`) |
| `scripts/parity/oracle/operator/decision.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/decision.mjs`) |
| `scripts/parity/oracle/operator/env-file.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/env-file.mjs`) |
| `scripts/parity/oracle/operator/github-flow.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/github-flow.mjs`) |
| `scripts/parity/oracle/operator/handoff.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/handoff.mjs`) |
| `scripts/parity/oracle/operator/issue-body.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/issue-body.mjs`) |
| `scripts/parity/oracle/operator/jev-review.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/jev-review.mjs`) |
| `scripts/parity/oracle/operator/jev.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/jev.mjs`) |
| `scripts/parity/oracle/operator/launch.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/launch.mjs`) |
| `scripts/parity/oracle/operator/merge-adapter.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/merge-adapter.mjs`) |
| `scripts/parity/oracle/operator/profiles.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/profiles.mjs`) |
| `scripts/parity/oracle/operator/protocol.mjs` | 기준 | 프로토콜 상수·보고서 읽기의 Node 기준 구현. 시험 3개 파일, 기준 모듈 14곳, 앱 시험(robust)이 불러 쓴다 (옛 위치 `harness/operator/protocol.mjs`) |
| `scripts/parity/oracle/operator/push-branch.mjs` | 기준 | 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. (진입 껍데기가 옛 위치에 남음) |
| `scripts/parity/oracle/operator/report.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/report.mjs`) |
| `scripts/parity/oracle/operator/route-issue.mjs` | 기준 | 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. (진입 껍데기가 옛 위치에 남음) |
| `scripts/parity/oracle/operator/run-operator.mjs` | 기준 | 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. (진입 껍데기가 옛 위치에 남음) |
| `scripts/parity/oracle/operator/run-train.mjs` | 기준 | 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. (진입 껍데기가 옛 위치에 남음) |
| `scripts/parity/oracle/operator/run-worker.mjs` | 기준 | 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. (진입 껍데기가 옛 위치에 남음) |
| `scripts/parity/oracle/operator/runners.mjs` | 기준 | Rust로 옮긴 Node 모듈. 명령 시험·함수 시험·골든 만들기·직접 대조와 다른 기준 모듈이 불러 쓰는 기준 구현이다. 어떤 진입 파일도 이 구현을 실행하지 않는다 (옛 위치 `harness/operator/runners.mjs`) |
| `scripts/parity/oracle/operator/stop-operator.mjs` | 기준 | 같은 파일의 Node `main`은 명령 시험(Rust `main`으로 바꿔 끼워 돌리는 시험)·워커 대조·직접 대조가 불러 쓰는 기준이다. (진입 껍데기가 옛 위치에 남음) |
| `scripts/parity/oracle/policy.mjs` | 기준 | 안전장치 판정의 Node 기준 구현. 판정 코퍼스·무작위 변형(골든)을 만드는 기준이고, 11개 시험 파일과 launch·run-reviewer 등 기준 구현이 불러 쓴다. 훅은 더 이상 이 파일을 실행하지 않는다 (옛 위치 `harness/policy.mjs`) |
| `scripts/parity/oracle/preflight.mjs` | 기준 | 함수(runPreflight·formatReport)는 preflight 시험과 무작위 대조의 기준이다. (진입 껍데기가 옛 위치에 남음) |
| `scripts/parity/oracle/real-harness.mjs` | 시험 도구 | 기준 구현이 harness/ 폴더의 설정·지침·스크립트를 찾는 길(옮기기 전에는 모듈 옆에서 읽던 것) |
| `scripts/parity/oracle/supervisor.mjs` | 기준 | 세션 감독자(Job 개체) 명령을 감싼다. launch.mjs의 Node 구현과 시험이 쓴다 (옛 위치 `harness/supervisor.mjs`) |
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
| 무작위 앱 로직 | 표본 2,400건을 `fn-app.jsonl`에 얼림(2026-12-21) | run-all의 무작위 대조는 `app/lib`가 있는 동안 계속 |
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
