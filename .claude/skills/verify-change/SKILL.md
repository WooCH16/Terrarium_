---
name: verify-change
description: Use when code, rules or docs in this repository have been changed and need checking before a commit, push or report - e.g. "검증해줘", "시험 돌려봐", "커밋해줘", "푸시해줘", "뭐 돌려야 해?" - or when choosing which of check.js, test.mjs, cargo test, build-native or the window tests to run. Not for release checks (use release) or for running one test while developing it.
---

# 바꾼 것 검증하기 (verify-change)

무엇을 돌릴지 직접 고르지 않는다. 아래 스크립트가 바뀐 파일을 보고 고르고, cargo 자리를 찾고, 차례로 돌리고, 결과 표와 전체 출력 파일의 자리를 낸다.

```bash
node .claude/skills/verify-change/verify.mjs
```

| 상황 | 덧붙일 것 |
|---|---|
| 무엇이 돌지 먼저 보고 싶다 | `--plan` |
| 사용자가 화면을 쓰고 있어 앱 창을 띄우면 안 된다 | `--no-window` (뺀 것을 보고에 적는다) |
| 통과한 뒤에 더 고쳤다 | `--base <통과한 커밋>` |

길게는 10분 넘게 걸릴 수 있으니 백그라운드로 돌리고, 도는 동안 파일을 고치지 않는다.

## 결과를 다루기

- **실패:** 표에 적힌 파일에서 까닭을 찾는다. 창 시험은 가끔 흔들리므로 그것만 한 번 더 돌리고, 같은 항목이 또 실패하면 고친다.
- **통과한 것은 다시 돌리지 않는다.** 이 세션과 이 세션이 시킨 에이전트 모두에 적용한다. 통과한 커밋을 기록에 적고(예: `모두 통과 @ 3d3ba93`), 다음에는 그 커밋을 `--base`로 준다.
- **보고:** 결과 표와 "돌리지 않음" 줄을 그대로 옮긴다. 느린 하네스 시험은 로컬에서 돌리지 않고, 푸시한 뒤 CI 결과를 확인한다.

## 고르는 규칙을 바꿀 때

`verify.mjs`의 `STEPS`만 고치고 `harness/test/verify-change.test.mjs`의 표에 한 줄을 더한다. 다른 스킬이나 문서에 옮겨 적지 않는다.
