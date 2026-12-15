# Rust 하네스 시험 2단계 2-a 중간 결과 (안전장치 이식)

날짜: 2026-12-15. 계획: [plan-rust-harness.md](../plan-rust-harness.md), 기준선: [rust-harness-baseline.md](rust-harness-baseline.md), 시험 대응표: [rust-test-map.md](rust-test-map.md).
**범위: 안전장치 판정(`policy.mjs`·`profiles.mjs`)과 훅 진입점(`guard.mjs`)만 Rust로 옮겼다.** 하달 준비·워커 실행·합치기·설치·사전 점검(약 6,000줄)은 아직 Node다. 아래 수치는 이 범위의 것이다.
실제 모델 호출은 1회 썼다(1 / 5): 실제 Claude Code 훅 시험.

**환경 전달:** HARNESS_GUARD_BIN을 켜면 launch.mjs가 오퍼레이터 세션의 settings.env에 실어(HARNESS_RUN_DIR와 같은 길) 오퍼레이터의 Bash가 부르는 un-worker까지 전해지고, 거기서 만든 워커 훅 명령도 같은 실행 파일을 쓴다(guard-command.test.mjs). 켜지 않으면 키가 없다.

## 한 줄 결론

옮긴 안전장치는 Node 판과 **같은 판정**을 내고(기존 시험의 판정 1,759건, 변형 약 19만 건, `guard.test.mjs` 22개 모두 일치) **시작이 약 3배 빠르고(74ms → 24ms) 메모리가 15배 작다(52MB → 3.4MB).** 하달 한 건(141초)에서 줄어드는 시간은 안전장치 호출 수 × 약 50ms라서, 오퍼레이터만 보면 약 0.8초, 워커가 호출을 100번 하는 경우 약 5초다. 하달 전체 시간으로는 1~4% 수준이라 **체감 속도 개선은 작다**(기준선의 어림과 같다).

## 같은 판정인가 (동작 대조)

| 대조 | 규모 | 결과 |
|---|---|---|
| 기존 시험 전체(1,017개 실행)가 부른 `policy.decide` 호출을 기록한 코퍼스 → Rust 재생 | 서로 다른 판정 1,759건(허용 298, 거부 1,459, 던짐 2) | **1,759/1,759 일치** |
| 코퍼스 입력을 변형(보이지 않는 글자 U+200B·FEFF·85·2028, 전각 `＃`, NFKC, 슬래시·대소문자 바꾸기, 글자 지우기·끼워 넣기)해 만든 새 입력을 Node 판정과 Rust 판정에 같은 의존 모형으로 | 시드 1~4, 합계 약 19만 건 | **전부 일치**(불일치 0) |
| `guard.test.mjs`를 실행 파일만 바꿔(`GUARD_TEST_CMD`) 그대로 돌림: 종료 코드, stderr 문구, `guard.log` 모양, 역할 인자 검사, `gh` 시간 초과 닫힘 | 22개 | Node 22/22, **Rust 22/22**. 존재하지 않는 실행 파일로 돌리면 22개 모두 실패해 가짜 통과가 아님을 확인 |
| 실제 파일시스템·실제 ealpath로 두 가드 실행 파일에 같은 입력: 역할 5가지(코디네이터·operator-work·research·reflect·worker) × 도구(Read·Write·Edit·Bash) × 까다로운 경로(끝의 점·공백·:스트림, 8.3 이름, 정션, 대소문자, .., 슬래시 종류, 보호 파일) | 1,085개 | **종료 코드·거부 사유 모두 일치**(scripts/parity/guard-cli-diff.mjs) |
| **실제 Claude Code 세션**(haiku, 모델 호출 1회): 제품의 sessionSettings 워커 훅 설정으로 작업 폴더 안 Write 1번과 폴더 밖 Write 1번을 시킴(scripts/bench/real-hook-smoke.mjs) | 1세션 | 안쪽은 통과해 파일이 생기고, 바깥은 Rust 가드가 거부해 파일이 안 생겼다. 거부 사유가 세션에 그대로 전해졌고 logs/h1/guard.log에 두 줄(허용 1, 거부 1)이 Rust 쪽 로그로 남음 |
| 훅 명령이 실제 셸에서 Rust 가드를 거쳐 역할 인자 검사를 통과하는지(`operator-launch.test.mjs`의 실제 셸 시험) | 1개 | 통과 |
| `realpath`(정션·대소문자·없는 경로·`..`·UNC) Node 판과 직접 대조 | 38개 경로 | 34개 일치, 4개는 아래 알려진 차이 |

대조 도구: `scripts/parity/` (`record-register.mjs` 기록, `build-policy-corpus.mjs` 코퍼스, `replay-policy.mjs` 재생, `fuzz-policy.mjs` 변형, `realpath-diff.mjs` 경로). 코퍼스는 `scripts/parity/data/policy-corpus.jsonl`.

### 알려진 차이 (정책 결과에는 영향 없다고 확인)
1. **점·공백으로 끝나는 경로**(`a.txt.`): Windows는 같은 파일로 보지만 Node의 `existsSync`는 없는 파일로 보고 그대로 둔다. Rust는 실제 파일로 풀어 점·공백이 사라진다. 정책의 보호 이름 검사가 어차피 끝의 점·공백을 떼고 비교한다. 위 CLI 대조 1,085개(끝의 점·공백이 붙은 경로 포함)에서 판정이 모두 같았다.
2. **드라이브 상대 경로**(`C:`, `C:foo`): Node는 환경 변수 `=C:`에 남은 옛 작업 폴더를, Rust는 실제 현재 폴더를 쓴다. 워커·조사·반영 역할의 정책은 드라이브 상대 경로를 따로 거부한다.
3. **오류 메시지의 꼬리**: 입력 JSON이나 파일 읽기 오류의 설명 문구는 V8과 다르다(`가드 오류로 막음: ` 머리글과 종료 코드 2, 로그 한 줄은 같다). `guard.test.mjs`는 머리글만 본다.
4. `Object.prototype` 속성 이름(`constructor` 등)이 `agent_type`으로 들어오면 자바스크립트는 예외를 던진다. Rust도 같은 경우에 오류로 막지만 메시지는 다르다.

### 닫힘(고장 나면 막는가)
- 패닉도 잡아 종료 코드 2와 `가드 오류로 막음` 문구로 끝낸다(`panic = "unwind"` + `catch_unwind`). 훅이 2가 아닌 코드로 끝나면 도구가 그대로 실행될 수 있어서다.
- 설정 파일·입력을 못 읽거나, 설정에 `runDir`이 없거나, 역할 인자가 어긋나면 모두 종료 코드 2(Node 판 시험과 같은 22개로 확인).
- 켠 뒤 실행 파일이 사라지면 훅 명령이 실패하고 `onFailure: 'block'`이 막는다. 켜지 않으면(기본) Node 판 그대로다.

## 속도·메모리 (같은 도구, 같은 PC, 같은 시점)

| 항목 | Node `guard.mjs` | Rust `guard.exe` | 비고 |
|---|---|---|---|
| 읽기 허용, 중앙 | 73.3ms | **23.6ms** | 30회씩, 종료 0 |
| 쓰기 거부, 중앙 | 75.3ms | **23.8ms** | 종료 2 |
| 워커 `git status`, 중앙 | 75.3ms | **22.8ms** | 종료 0 |
| 최대 메모리(중앙) | 51.8MB | **3.4MB** | 15회, `PeakWorkingSet` |
| 파일 크기 | (Node 설치 필요, 약 50MB) | 2.1MB | 단독 실행, 릴리스 빌드 |
| 빈 프로그램 바닥 | 빈 `node -e 0` 60.7ms | 빈 Rust 실행 파일 10.5ms | Windows 프로세스 시작과 보안 검사 몫 |

Rust 가드 24ms 가운데 10.5ms가 바닥이고 나머지 약 13ms는 정규식 컴파일(Unicode 정규식 약 40개)과 파일 입출력이다. 더 줄일 여지는 있지만(정규식 합치기, 지연 컴파일) 이번 시험의 결론은 바뀌지 않아서 하지 않았다.

### 하달 한 건에 대입
- 안전장치 호출당 절약 ≈ 50ms. 오퍼레이터(중앙 15회) ≈ 0.8초. Claude Code 워커(0.3.15부터 호출마다 가드, 호출 수는 기록이 없음)가 100번이면 ≈ 5초.
- 하달 중앙 141초 대비 0.5~4%. 기준선 문서의 어림("몇 % 이내")과 같다.
- 메모리는 가드가 호출마다 잠깐 뜨는 프로세스라서 합계에 큰 몫은 아니다. 동시에 세션 여러 개가 호출하면 52MB × 동시 수가 3.4MB × 동시 수로 줄어든다.

## 호환성
- 기본은 Node 판 그대로다. `HARNESS_GUARD_BIN`(이미 있는 실행 파일, 셸에서 풀리는 문자가 없는 경로)을 줄 때만 오퍼레이터·워커 세션(`launch.mjs`)과 코디네이터(`setup.mjs`)의 훅 명령이 Rust 실행 파일로 바뀐다. 인자·종료 코드·`guard.log` 모양은 같다. 시험: `harness/test/guard-command.test.mjs` 4개.
- 기존 시험: `node scripts/test.mjs --fast` 639개 중 통과 633, 실패 0, 건너뜀 6(기존과 같음). `node scripts/check.js` 통과.
- 앱 배포: 이번에는 Rust 실행 파일을 설치 파일에 넣지 않았다(Electron 앱·`app/` 변경 없음). 넣으려면 `extraResources`에 실행 파일을 더하고 앱이 `HARNESS_GUARD_BIN`을 채우면 된다. 이것은 다음 단계다.

## 아직 안 한 것 (2-a 나머지)
- 옮기지 않은 것: `run-operator`·`run-worker`·`merge-adapter`·`run-train`·`launch`·`setup`·`preflight` 등. 대응표의 "함수" 분류 540개 시험(8,393줄)이 이 부분이고 Rust 단위 시험으로 다시 써야 한다.
- 하달 준비의 `gh` 호출 수(문제 기록 38)는 이 시험 범위 밖이고 Rust 이식으로 줄지 않는다.
- 실제 하달(모델 호출)로 Node 판과 Rust 판을 같은 이슈로 비교하는 일(5회 한도의 배분안)은 안전장치 외 부분이 옮겨진 뒤에 한다. 안전장치 단독 효과는 위 표로 이미 잰 값이다.
