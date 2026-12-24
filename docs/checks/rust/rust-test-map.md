# Rust 하네스 시험 대응표 (2단계 2-a)

날짜: 2026-12-15. 계획: [plan-rust-harness.md](../../plans/plan-rust-harness.md). 이 표는 `node scripts/parity/test-map.mjs`가 만든다(시험 파일이 바뀌면 다시 만든다).
"통과 기준: 시험 대응표 100%"의 분모가 되는 목록이다. 아래 상태 열은 옮길 때마다 갱신한다.

## 어떻게 대응시키나

| 분류 | 옮기는 방법 | 100%의 뜻 |
|---|---|---|
| 판정 | 시험이 부르는 `policy.decide` 호출을 전부 기록한 코퍼스(`scripts/parity/`)를 Rust에 재생해 결과가 같은지 본다. 판정이 아닌 단언은 Rust 단위 시험으로 옮긴다 | 코퍼스 재생 100% 일치 + 나머지 단언 이식 |
| 명령 | 실행 파일 경로만 바꿔 같은 시험을 Rust 실행 파일에도 돌린다 | 같은 시험이 Node·Rust 둘 다 통과 |
| 함수 | 모듈 함수를 직접 부르는 시험이라 Rust 단위 시험으로 다시 쓴다(같은 입력·같은 기대값) | 시험 하나하나 이식 |
| 남김 | 하네스 동작이 아니라 저장소 도구·문서·구조를 보는 시험이라 Node로 둔다 | 계속 통과 |
| 앱 | 2-a에서는 Electron 앱이 그대로라서 둔다 | 계속 통과 |

## 규모 (측정: beta `f31f9a3` 기준, 시험 파일의 정규식 분류)

| 분류 | 파일 | 시험 | 줄 |
|---|---|---|---|
| 판정 | 9 | 182 | 2573 |
| 명령 | 7 | 116 | 1623 |
| 함수 | 26 | 540 | 8393 |
| 남김 | 15 | 111 | 1450 |
| 앱 | 9 | 72 | 1325 |
| **합계** | 66 | 1021 | 15364 |

### 판정

| 파일 | 시험 | 줄 | 부르는 모듈 |
|---|---|---|---|
| `harness/test/operator-policy.test.mjs` | 67 | 824 | `policy.mjs`, `operator/profiles.mjs` |
| `harness/test/policy.test.mjs` | 52 | 582 | `policy.mjs` |
| `harness/test/roles-base.test.mjs` | 14 | 407 | `helpers/mixed-runners.mjs`, `operator/run-operator.mjs`, `operator/run-worker.mjs`, `operator/run-research.mjs`, `operator/run-reflect.mjs`, `operator/stop-operator.mjs`, `operator/launch.mjs`, `operator/issue-body.mjs`, `operator/merge-adapter.mjs`, `policy.mjs` |
| `harness/test/advisor-escalation.test.mjs` | 14 | 182 | `operator/ask-advisor.mjs`, `policy.mjs`, `operator/launch.mjs` |
| `harness/test/background.test.mjs` | 10 | 166 | `operator/wait-operator.mjs`, `policy.mjs`, `operator/background.mjs` |
| `harness/test/workflow-hooks.test.mjs` | 6 | 118 | `policy.mjs` |
| `harness/test/route-issue.test.mjs` | 7 | 117 | `operator/route-issue.mjs`, `operator/config.mjs`, `policy.mjs` |
| `harness/test/advisor.test.mjs` | 7 | 99 | `policy.mjs`, `operator/jev-review.mjs` |
| `harness/test/run8-fixes.test.mjs` | 5 | 78 | `operator/result-draft.mjs`, `operator/run-operator.mjs`, `operator/jev-review.mjs`, `policy.mjs` |

### 명령

| 파일 | 시험 | 줄 | 부르는 모듈 |
|---|---|---|---|
| `harness/test/setup.test.mjs` | 33 | 524 | - |
| `harness/test/guard.test.mjs` | 22 | 310 | - |
| `harness/test/preflight.test.mjs` | 17 | 227 | `preflight.mjs`, `operator/agy-check.mjs` |
| `harness/test/operator-smoke.test.mjs` | 17 | 196 | `helpers/mixed-runners.mjs` |
| `harness/test/operator-stub.test.mjs` | 12 | 163 | `stubs/operator-stub.mjs` |
| `harness/test/advisor-stub.test.mjs` | 11 | 119 | `stubs/advisor-stub.mjs` |
| `harness/test/verify.test.mjs` | 4 | 84 | - |

### 함수

| 파일 | 시험 | 줄 | 부르는 모듈 |
|---|---|---|---|
| `harness/test/operator-merge.test.mjs` | 123 | 1913 | `operator/merge-adapter.mjs`, `operator/merge-adapter-enqueue.mjs`, `operator/merge-adapter-land.mjs`, `operator/run-reflect.mjs`, `operator/config.mjs` |
| `harness/test/operator-worker.test.mjs` | 64 | 1050 | `helpers/mixed-runners.mjs`, `operator/run-worker.mjs`, `operator/launch.mjs` |
| `harness/test/operator-launch.test.mjs` | 63 | 875 | `operator/launch.mjs`, `operator/run-operator.mjs`, `operator/config.mjs`, `operator/report.mjs` |
| `harness/test/github-flow.test.mjs` | 29 | 678 | `operator/push-branch.mjs`, `operator/run-train.mjs`, `operator/merge-adapter.mjs` |
| `harness/test/operator-research-stop.test.mjs` | 35 | 612 | `operator/run-research.mjs`, `operator/stop-operator.mjs`, `operator/run-operator.mjs`, `operator/launch.mjs` |
| `harness/test/run-worker.test.mjs` | 32 | 532 | `helpers/mixed-runners.mjs`, `operator/run-worker.mjs`, `operator/agy-check.mjs` |
| `harness/test/operator-rework.test.mjs` | 15 | 375 | `operator/run-operator.mjs`, `operator/merge-adapter-enqueue.mjs`, `operator/run-reflect.mjs`, `operator/merge-adapter.mjs`, `operator/run-reviewer.mjs` |
| `harness/test/run-reviewer.test.mjs` | 19 | 345 | `operator/run-reviewer.mjs`, `operator/merge-adapter.mjs` |
| `harness/test/operator-config.test.mjs` | 21 | 199 | `operator/config.mjs` |
| `harness/test/agy-guard.test.mjs` | 12 | 198 | `worker/agy-guard.mjs`, `worker/agy-mcp.mjs`, `worker/pi-ask.js`, `operator/agy-home.mjs` |
| `harness/test/operator-runners.test.mjs` | 27 | 183 | `operator/config.mjs`, `operator/runners.mjs` |
| `harness/test/owner-decision.test.mjs` | 8 | 168 | `operator/run-operator.mjs`, `operator/decision.mjs`, `operator/report.mjs`, `operator/protocol.mjs` |
| `harness/test/pi-ask.test.mjs` | 10 | 166 | `worker/pi-ask.js` |
| `harness/test/rules.test.mjs` | 7 | 159 | `config.mjs` |
| `harness/test/worker-slots.test.mjs` | 10 | 154 | `operator/worker-slots.mjs` |
| `harness/test/operator-report.test.mjs` | 20 | 141 | `operator/report.mjs` |
| `harness/test/jev.test.mjs` | 8 | 97 | `operator/jev.mjs` |
| `harness/test/config.test.mjs` | 9 | 96 | `config.mjs`, `operator/run-reviewer.mjs` |
| `harness/test/result-draft-facts.test.mjs` | 3 | 88 | `operator/result-draft.mjs`, `operator/jev-review.mjs` |
| `harness/test/agy-verify.test.mjs` | 3 | 85 | `agy-verify.mjs` |
| `harness/test/operator-handoff.test.mjs` | 6 | 58 | `operator/handoff.mjs` |
| `harness/test/agy-check.test.mjs` | 3 | 55 | `operator/agy-check.mjs` |
| `harness/test/scenario.test.mjs` | 3 | 52 | `e2e/scenario.mjs` |
| `harness/test/claude-observer.test.mjs` | 6 | 48 | `operator/model-exec.mjs` |
| `harness/test/protocol.test.mjs` | 2 | 43 | `operator/protocol.mjs`, `operator/runners.mjs` |
| `harness/test/compact-notice.test.mjs` | 2 | 23 | `compact-notice.mjs` |

### 남김

| 파일 | 시험 | 줄 | 부르는 모듈 |
|---|---|---|---|
| `harness/test/workflows.test.mjs` | 15 | 251 | - |
| `harness/test/merge-queue.test.mjs` | 14 | 170 | `.claude/skills/ci-batch-flow/merge-queue.mjs` |
| `harness/test/operator-docs.test.mjs` | 19 | 170 | - |
| `harness/test/skills.test.mjs` | 10 | 125 | `policy.mjs`, `operator/launch.mjs`, `operator/run-worker.mjs` |
| `harness/test/setup-workflows.test.mjs` | 5 | 121 | `github-workflows.mjs` |
| `harness/test/issue-flow-skill.test.mjs` | 11 | 103 | - |
| `harness/test/bench-run-timing.test.mjs` | 5 | 90 | `scripts/bench/run-timing.mjs` |
| `harness/test/bundle-pr.test.mjs` | 6 | 89 | `.claude/skills/ci-batch-flow/pr-merge.mjs` |
| `harness/test/changed-tests.test.mjs` | 8 | 81 | `scripts/changed-tests.mjs` |
| `harness/test/evidence-names.test.mjs` | 3 | 69 | `operator/jev-review.mjs`, `operator/run-reviewer.mjs` |
| `harness/test/third-party.test.mjs` | 4 | 54 | - |
| `harness/test/claude-md-excludes.test.mjs` | 3 | 43 | `operator/launch.mjs` |
| `harness/test/reviewer-doc.test.mjs` | 3 | 29 | `operator/jev-review.mjs` |
| `harness/test/worker-doc.test.mjs` | 3 | 28 | `operator/run-worker.mjs`, `operator/protocol.mjs` |
| `harness/test/test-runner.test.mjs` | 2 | 27 | `scripts/test.mjs` |

### 앱

| 파일 | 시험 | 줄 | 부르는 모듈 |
|---|---|---|---|
| `app/test/flow.test.mjs` | 9 | 315 | `lib/flow.mjs`, `harness/operator/run-operator.mjs`, `harness/operator/run-worker.mjs` |
| `app/test/robust.test.mjs` | 18 | 248 | `lib/rules.mjs`, `lib/switch.mjs`, `lib/menu.mjs`, `lib/status.mjs`, `harness/operator/protocol.mjs`, `lib/keys.mjs`, `lib/exec.mjs`, `lib/prefs.mjs`, `lib/recheck.mjs` |
| `app/test/lib.test.mjs` | 12 | 239 | `lib/terminal.mjs`, `lib/keys.mjs`, `lib/status.mjs`, `lib/install.mjs` |
| `app/test/testgo.test.mjs` | 10 | 173 | `lib/testgo.mjs` |
| `app/test/gemini.test.mjs` | 7 | 114 | `lib/gemini.mjs`, `lib/exec.mjs`, `harness/operator/agy-check.mjs`, `harness/operator/config.mjs` |
| `app/test/limits.test.mjs` | 8 | 103 | `lib/limits.mjs` |
| `app/test/updater.test.mjs` | 3 | 69 | `lib/updater.mjs` |
| `app/test/workerlimit.test.mjs` | 3 | 47 | `lib/workerlimit.mjs` |
| `app/test/links.test.mjs` | 2 | 17 | `lib/links.mjs` |

## 판정 코퍼스 (`scripts/parity/data/policy-corpus.jsonl`)

기존 시험 전체(1,017개 실행)를 돌리며 `policy.decide` 호출 1,861건을 기록하고 중복을 없애 **서로 다른 판정 1,759건**(허용 298, 거부 1,459, 던짐 2)으로 모았다.
개인 경로는 가짜 경로(`C:/corpus/tmp`, `C:/Users/tester`)로 같은 규칙으로 바꿨고 판정은 바뀌지 않는다.
검증: Node 자신에게 재생해 **1,759/1,759 일치**, 외부 구현 약속(`--cmd`)을 Node로 흉내 내서도 같음, 항상 허용하는 가짜 구현은 거부 263건(작은 코퍼스)을 틀린 것으로 잡았다.

만드는 법(개발 중에만; 하네스 소스는 바꾸지 않는다):
```
PARITY_RECORD_DIR=<폴더> NODE_OPTIONS="--import file:///.../scripts/parity/record-register.mjs" node scripts/test.mjs
node scripts/parity/build-policy-corpus.mjs <폴더> scripts/parity/data/policy-corpus.jsonl
node scripts/parity/replay-policy.mjs scripts/parity/data/policy-corpus.jsonl [--cmd "<Rust 실행 파일> [인자]"]
```
기록 중에만 `module.register()` 폐기 경고가 자식 프로세스 출력에 섞여 시험 하나(`operator-stub` 출력 한 줄 검사)가 실패했다. 기록 없이 돌리면 통과한다(기록 훅 탓이지 하네스 문제가 아님).
코퍼스는 `policy.mjs`·`profiles.mjs`의 동작을 바꾸는 변경 뒤에는 다시 만들어야 한다. 그래서 일반 시험에는 넣지 않았다(유지보수 부담). Rust 교체 시험 동안만 쓰는 대조 자료다.

## 이 표가 말해 주는 것 (규모)

- 단순 이식으로 끝나는 것은 **판정**(코퍼스 재생)과 **명령**(실행 파일 경로만 교체)이다. 둘 다 합쳐 시험 298개, 4,196줄.
- **함수** 분류 540개·8,393줄은 Node 함수를 직접 부르는 시험이라 Rust 단위 시험으로 다시 써야 한다. 이 가운데 `operator-merge`(123개, 1,913줄)·`operator-worker`·`operator-launch` 세 파일이 약 2,100줄·250개다.
- "대응표 100%"를 이번 세션 한 번에 채우는 것은 현실적이지 않을 수 있다. 순서를 판정 → 명령 → 함수(작은 모듈부터)로 두고, 못 채운 부분은 상태 열에 "미이식"으로 숨기지 않고 적는다.
