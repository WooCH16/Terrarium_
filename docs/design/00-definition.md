# Terrarium 정의

Terrarium은 Claude Code 에이전트를 계층으로 나눠 일을 맡기는 개인용 하네스입니다. 사용자는 코디네이터 한 명과만 대화합니다.

## 역할

| 역할 | 하는 일 |
|---|---|
| 코디네이터 | 사용자와 대화하고, 요구를 정리해 승인받고, 작업을 이슈로 쪼개 하달하고, 결과를 대조해 보고합니다. |
| 어드바이저 | 영역 지식으로 작업 분해 제안문을 씁니다. 조언만 합니다. |
| 오퍼레이터 | 이슈를 받아 팀을 운영하고 보고서를 씁니다. 별도 세션입니다. |
| 워커 | 실제 작업을 합니다. claude는 Claude Code(ADR 0015), 다른 모델은 Pi로 돌리고(gemini만 설정으로 `agy`를 고를 수 있습니다, ADR 0014), 작업마다 워크트리 하나를 씁니다. 모델은 이슈의 `워커 모델` 칸에 적힌 값을 따르고, 동시에 도는 워커 수는 한도(자동 또는 사용자 값)가 지킵니다. |
| 리뷰어 | 보고서를 허용/거부합니다. TypeSafe의 Jev(HTTP API)가 맡고, 스크립트가 코드 검사 뒤 완료 기준마다 Jev에 물어 모두 "예"일 때만 허용합니다(ADR 0008). 읽기 전용이고 판정 형식이 고정되어 있습니다. |

## 모델

워커가 쓰는 모델 값은 `claude`, `gemini`, `muse`, `opencode` 네 가지입니다(`opencode`는 Pi로 `opencode-go/deepseek-v4.1-flash`를 부르며, 기본 설정에서는 이슈에 적은 때만 씁니다). `codex`는 쓰지 않습니다. 어느 모델을 쓸지는 Jev 라우팅이 이슈마다 정합니다(ADR 0008).

| 모델 값 | 모델 |
|---|---|
| `claude` | Claude Sonnet 5.5 (`난이도: 쉬움`인 이슈는 Claude Haiku 5.5) |
| `gemini` | Gemini 4 Hydrogen (화면에 보이는 이름은 Antigravity 줄) |
| `muse` | Muse Spark 1.3 |

- 워커는 이슈에 적힌 모델 값을 씁니다. 기본은 claude가 Claude Code(ADR 0015), gemini와 muse가 Pi(ADR 0009)입니다. 실행 폴더 설정으로 gemini만 `agy`(Antigravity CLI)로 바꿀 수 있습니다(ADR 0014).
- 리뷰어는 모델을 번갈아 쓰지 않습니다. 항상 Jev이고 모델 버전은 `operator.config.json`의 `jev.model`입니다(ADR 0008이 ADR 0004의 리뷰어 순환을 대체했습니다).
- 리뷰어의 판정 형식은 `## 리뷰어 판정: 허용` 아래에 `허용된 커밋: <40자리 해시>` 한 줄입니다. 이 형식이 아니면 거부로 처리합니다. 거부는 첫 줄 `## 리뷰어 판정: 거부`, 다음 줄부터 이유입니다.
- 현재 구현: 결과 보고서 판정은 코디네이터가 `harness/operator/run-reviewer.mjs --issue <번호>`로 띄우고, 워커는 오퍼레이터가 `run-worker`로 띄웁니다. 조언 판정은 어드바이저가 `run-reviewer.mjs --advice <파일> --advice-id <id>`로 부릅니다(ADR 0006).

## 결과 흐름

오퍼레이터 보고서 → 리뷰어 허용/거부 → 코디네이터 완료 기준 대조 → 사용자 보고

## 처음 계획 (리뷰어와 워커) — 완료·대체됨

처음에는 아래 여섯 단계를 앞으로 할 일로 잡았습니다. 지금은 모두 끝났거나 결정이 바뀌어 대체됐습니다. 근거는 ADR 0004(Pi 실행), 0008(리뷰어는 Jev), 0009(워커는 Pi), 0014(`agy` 워커)와 `docs/checks/`의 T5, T6-T7, T8입니다.

1. Pi 실행 방법 확인
2. Pi가 `agy`를 호출하는 방법과 Claude, Muse를 부르는 방법 확인
3. `agy --sandbox`의 읽기 전용 범위 시험
4. 판정 형식 시험
5. 워커와 리뷰어 타입 분리와 순환 확인(리뷰어가 Jev로 바뀌어 순환은 없어졌습니다)
6. 판정자 식별(공유 gh 계정) 결정(남는 위험은 [known-limitations.md](../known-limitations.md) 1절)

## 관련 문서

- [01-overview.md](01-overview.md): 코디네이터 전체 설계
- [adr/0004-pi-worker-reviewer.md](../adr/0004-pi-worker-reviewer.md): 워커의 Pi 실행과 모델 구성(Claude, Gemini, Muse). **채택됨**(2026-11-18)이지만 리뷰어 부분(순환)은 ADR 0008이, gemini·claude의 실행 경로는 ADR 0009·0014가 대체했습니다. 시험 결과는 `docs/checks/`(T5, T6-T7)에 있고, 그때 실행하지 못한 것은 `docs/checks/failures.md`에 있습니다.
- [pi-워커-리뷰어.md](../plans/pi-워커-리뷰어.md): Pi 결정의 근거와 시험 계획 원문
