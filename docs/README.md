# 문서 목록

저장소의 문서가 어디에 있는지 적은 안내입니다. **지금 기준**인 문서와 **지난 기록**을 나눕니다. 기록은 그때의 사실이라 지금 코드와 다를 수 있으니, 지금 동작을 알고 싶으면 기준 문서를 봅니다.

| 폴더 | 무엇 | 지금 기준인가 |
|---|---|---|
| [design/](design/) | 역할별 설계 | 예 |
| [adr/](adr/README.md) | 결정 기록(ADR) | 색인에서 "채택됨"인 것 |
| [plans/](plans/) | 계획 | 문서 맨 위의 상태 줄을 봅니다 |
| [checks/](checks/) | 확인 결과와 실행 기록 | 소유자 결정과 문제 기록만. 나머지는 지난 기록 |
| [releases/](releases/) | 버전별 릴리스 노트 | 그 버전의 기록 |

## 먼저 볼 문서

| 파일 | 내용 |
|---|---|
| [known-limitations.md](known-limitations.md) | 알려진 한계(보안, 플랫폼, Jev, 앱, 분리 실행, GitHub 흐름) |
| [app-screen.md](app-screen.md) | 관제탑 화면: 무엇을 읽어 그리는지, 이벤트 모양, 위쪽 칸, `/testgo`, 업데이트 알림, 시험 |
| [code-signing-policy.ko.md](code-signing-policy.ko.md), [code-signing-policy.md](code-signing-policy.md) | 코드 서명 정책(한국어, 영어) |

이 세 가지는 이미 공개한 릴리스 설명이 주소로 가리켜서 `docs/` 바로 아래에 둡니다. `checks/T9-agy-hook-failure.md`와 `checks/app-screen-replace.md`도 같은 까닭으로 옮기지 않습니다.

## 설계 (`design/`)

| 파일 | 내용 | 실행 문서 |
|---|---|---|
| [00-definition.md](design/00-definition.md) | Terrarium 정의: 역할, 모델, 결과 흐름 | - |
| [01-overview.md](design/01-overview.md) | 코디네이터 전체 설계. 5장에 기록과 컴팩션 | - |
| [coordinator.md](design/coordinator.md) | 코디네이터 | [harness/coordinator/AGENT.md](../harness/coordinator/AGENT.md) |
| [advisor.md](design/advisor.md) | 어드바이저 | [harness/advisor/AGENT.md](../harness/advisor/AGENT.md) |
| [operator.md](design/operator.md) | 오퍼레이터 | [harness/operator/AGENT.md](../harness/operator/AGENT.md) |
| [worker.md](design/worker.md) | 워커 | [harness/worker/AGENT.md](../harness/worker/AGENT.md) |
| [reviewer.md](design/reviewer.md) | 리뷰어 | [harness/reviewer/AGENT.md](../harness/reviewer/AGENT.md) |

실행 문서는 에이전트가 실제로 읽는 규칙입니다. 역할마다 할 일을 적은 스킬(`harness/<역할>/skills/`)과 함께 프로그램이 읽어 설치하므로 `harness/` 안에 둡니다. 하네스 사용 설명은 [harness/README.ko.md](../harness/README.ko.md)입니다.

## 결정 (`adr/`)

[adr/README.md](adr/README.md)가 ADR의 유일한 색인입니다(0001~0026, workflow). 번호로 부르는 소유자 결정(8-x, 9-x)은 [checks/owner-decisions.md](checks/owner-decisions.md)에 있습니다.

## 계획 (`plans/`)

| 파일 | 내용 |
|---|---|
| [plan-multi-model.md](plans/plan-multi-model.md) | 모델 종류에 구애받지 않는 하네스 |
| [plan-remote-operator.md](plans/plan-remote-operator.md) | 오퍼레이터를 다른 컴퓨터에서 돌리기 |
| [plan-operator-server.md](plans/plan-operator-server.md) | 오퍼레이터를 다른 컴퓨터에 서버로 띄우기. 수명은 ADR 0022로 바뀜 |
| [plan-parallel-handoffs.md](plans/plan-parallel-handoffs.md) | 한 프로젝트에서 하달 여러 개를 동시에 돌리기 |
| [plan-all-projects-screen.md](plans/plan-all-projects-screen.md) | 여러 프로젝트를 한 화면에서 보기 |
| [plan-rust-port.md](plans/plan-rust-port.md) | 전체를 Rust로(화면은 그대로) |
| [plan-rust-harness.md](plans/plan-rust-harness.md) | 그 전에 한 Rust·서버 방식 시험 |
| [plan-agy-worker.md](plans/plan-agy-worker.md) | Gemini 워커를 `agy`로 |
| [plan-worker-escalation.md](plans/plan-worker-escalation.md) | 워커의 질문을 어드바이저까지 올리기 |
| [plan-ci-merge-queue.md](plans/plan-ci-merge-queue.md) | 머지 큐와 바뀐 부분만 검사 |
| [plan-bundle-issues.md](plans/plan-bundle-issues.md) | 관련된 이슈를 묶어 PR 하나로. 기준 파일 하나를 개발 세션과 앱이 함께 씀 |
| [plan-auto-repo.md](plans/plan-auto-repo.md) | 지정 저장소를 설치할 때 알아서 만들기 |
| [plan-code-signing.md](plans/plan-code-signing.md) | SignPath로 코드 서명(계획에서 뺌, 2026-12-26) |
| [plan-sentry.md](plans/plan-sentry.md) | 앱 오류 기록과 보고. Sentry로 보내는 것은 계획에서 뺌(2026-12-26) |
| [pi-워커-리뷰어.md](plans/pi-워커-리뷰어.md) | Pi 사용 결정의 근거와 시험 계획 |

## 확인과 기록 (`checks/`)

계속 이어 쓰는 문서:

| 파일 | 내용 |
|---|---|
| [owner-decisions.md](checks/owner-decisions.md) | 소유자 결정 목록. ADR과 함께 지금 기준 |
| [problem-log.md](checks/problem-log.md) | 생긴 문제와 원인, 해결, 남은 일 |

지난 기록(그때의 상태):

| 파일 | 내용 |
|---|---|
| [runs.md](checks/runs.md) | 진짜 모델로 돌린 실행 |
| [failures.md](checks/failures.md) | 구현 초기의 실패와 미충족 |
| [denials.md](checks/denials.md) | 안전장치가 거부한 기록 정리 |
| [T13-scenarios.md](checks/T13-scenarios.md), [T10-rules-map.md](checks/T10-rules-map.md) | 시나리오 점검 결과와 규칙 대조표 |
| [T0-preflight.md](checks/T0-preflight.md), [T1-T2-check.md](checks/T1-T2-check.md), [B1-app-session.md](checks/B1-app-session.md) | 초기 확인: 환경, 뼈대, 앱 세션 |
| [T5-pi-env.md](checks/T5-pi-env.md), [T5-agy-readonly-loop.md](checks/T5-agy-readonly-loop.md), [T6-T7-pi-scripts.md](checks/T6-T7-pi-scripts.md) | Pi와 리뷰어·워커 스크립트 시험 |
| [T8-agy-worker-guard.md](checks/T8-agy-worker-guard.md), [T9-agy-hook-failure.md](checks/T9-agy-hook-failure.md) | `agy` 안전장치 시험 |
| [app-screen-replace.md](checks/app-screen-replace.md), [owner-app-check.md](checks/owner-app-check.md) | 앱 화면 교체 기록과 소유자 확인 시나리오 |
| [gh-loop-log.md](checks/gh-loop-log.md) | `gh` 호출 줄이기 |
| [open-source-v0.md](checks/open-source-v0.md) | 오픈소스 v0 계획과 점검표 |

Rust 이식 기록(`checks/rust/`):

| 파일 | 내용 |
|---|---|
| [node-removal-inventory.md](checks/rust/node-removal-inventory.md) | 저장소의 JavaScript 파일 분류와 남긴 까닭. 시험이 이 표와 파일을 대조하므로 계속 맞춥니다 |
| [app-test-port.md](checks/rust/app-test-port.md), [rust-test-map.md](checks/rust/rust-test-map.md) | 앱 시험과 하네스 시험이 어디로 갔는지 |
| [rust-harness-report.md](checks/rust/rust-harness-report.md), [rust-harness-baseline.md](checks/rust/rust-harness-baseline.md), [rust-harness-after.md](checks/rust/rust-harness-after.md) | 전후 비교 보고서와 측정값 |
| [rust-server-trial.md](checks/rust/rust-server-trial.md), [rust-shell-2b.md](checks/rust/rust-shell-2b.md) | 서버 방식과 앱 껍데기 시험 |

## 루트에 있는 문서

[README](../README.ko.md), [변경 기록](../CHANGELOG.md), [기여 안내](../CONTRIBUTING.ko.md), [보안 정책](../SECURITY.ko.md), [행동 강령](../CODE_OF_CONDUCT.ko.md), [외부 라이선스](../THIRD_PARTY_NOTICES.md), [에이전트 지침](../AGENT.md). GitHub와 설치 파일 만들기가 그 자리에서 찾으므로 옮기지 않습니다.

## 규칙

- 새 문서는 위 폴더 가운데 맞는 곳에 두고 **이 목록에 한 줄을 더합니다.** `node scripts/check.js`가 깨진 링크와 목록에 없는 문서를 잡습니다(ADR은 `adr/README.md`에 더합니다. 릴리스 노트는 목록에 적지 않습니다).
- 동작을 바꾸면 그 동작을 적은 기준 문서를 같은 커밋에서 고칩니다. 지난 기록과 릴리스 노트는 지금에 맞춰 고치지 않습니다.
- 결정을 바꿀 때는 옛 ADR을 고치지 않고 새 ADR을 씁니다. 상태는 "제안됨", "채택됨", "대체됨"입니다. 옛 ADR에는 맨 위에 어느 결정이 어디로 대체됐는지 한 줄만 답니다.
- 문서 안의 `[보충]` 표시는 설계 논의의 답을 문서 형태로 풀어 쓴 표현이며 확인이 필요합니다.
- "임시(이슈 #2)" 표시는 2단계 구현이 소유자 결정 없이 시작값이나 임시값으로 둔 것입니다. 목록은 [checks/T6-T7-pi-scripts.md](checks/T6-T7-pi-scripts.md)의 "임시 결정"에 있습니다.
- 설계 논의 기록(`history/`, 그 안의 `open-issues.md`)은 이 저장소에 일부러 넣지 않았습니다(인터뷰·시험 기록).
