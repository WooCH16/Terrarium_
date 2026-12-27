# ADR 0014. gemini 워커는 설정으로 Antigravity CLI(`agy`)를 고를 수 있다

- 상태: **채택됨**
- 날짜: 2026-12-05
- 대체: [ADR 0009](0009-workers-via-pi.md) 결정 가운데 "gemini 워커는 Pi로만 띄운다". **기본값은 그대로 Pi**이고, claude·muse는 바뀌지 않는다.
- 근거: [계획](../plans/plan-agy-worker.md)(소유자 승인), 시험 기록 [T8](../checks/T8-agy-worker-guard.md).

## 배경

소유자가 Gemini를 API 키가 아니라 구독 한도로 쓰려 한다. 약관상 Pi가 `agy`를 모델 중계기로 쓰거나 Antigravity 로그인 토큰을 다른 도구에 넣을 수 없고, 원본 `agy`를 그대로 headless로 부르는 것은 허용된다([약관](https://antigravity.google/terms), [FAQ](https://antigravity.google/docs/faq), 2026-12-04 확인). 그래서 구독 한도를 쓰려면 Pi를 거치지 않고 `agy`를 워커로 직접 띄워야 하고, Pi 워커의 안전장치(`pi-ask.js` 확장)가 따라오지 않아 `agy`용을 따로 만들었다.

## 결정

1. **고를 수 있게 한다.** 실행 폴더의 `operator.local.json`에 `{"runners":{"gemini":{"cli":"agy"}}}`가 있으면 그 실행 폴더의 gemini 워커를 `agy`(`gemini-4-hydrogen-medium`)로 띄운다. 없으면 Pi와 `GEMINI_API_KEY`다. 앱은 설정 → 계정에서 이 값을 바꾼다. `cli` 밖의 명령·인자는 로컬 설정으로 바꿀 수 없다.
2. **확인한 버전만 쓴다.** `node harness/agy-verify.mjs --run <실행 폴더>`(앱의 [agy 확인하기])가 워커와 같은 샌드박스에서 작업 폴더 밖, 가짜 홈, `.agents/`에 쓰기를 시켜 모두 막히고, 안전장치 훅이 고장 났을 때 명령이 실행되지 않을 때만(2026-12-07, [T9](../checks/T9-agy-hook-failure.md)) 지금 버전을 `agy-verified.json`에 적는다. 기록이 없거나 버전·확인 항목이 다르면 대체 모델로 간다. 사용자가 시킬 때만 돈다(구독 한도를 쓴다).
3. **저장소에 `agy` 설정 폴더가 있으면 쓰지 않는다.** `.agents`, `.agent`, `_agents`, `_agent`가 기준 커밋에 있으면 대체 모델로 간다.
4. **안전장치**(워커마다 새로 만든다, `harness/operator/agy-home.mjs`):
   - 가짜 홈(`USERPROFILE`, `HOME`): 사용자의 전역 훅·MCP·플러그인을 빼고, 로그인은 유지된다.
   - `PreToolUse` 훅(`harness/worker/agy-guard.mjs`): 파일 읽기·쓰기·고치기, 명령 실행, `ask_operator`만 허용한다. 작업 폴더 밖 쓰기와 샌드박스 밖 실행은 막는다. 명령은 권한 설정에 열지 않고 이 훅의 `auto_approve`로만 실행된다(`agy` 1.5.25는 훅이 고장 나면 통과시키기 때문이다, [T9](../checks/T9-agy-hook-failure.md)). 설치, 시험 삭제, 의존성 추가는 Pi와 같은 판별로 묻고 기다린다.
   - `agy` 샌드박스와 실행 설정: 셸의 쓰기를 작업 폴더와 커밋에 필요한 `.git` 네 곳으로 좁힌다. 다만 `%TEMP%` 안은 샌드박스가 쓰기를 허용한다(T8 3차). 네트워크 읽기는 `registry.npmjs.org`만 허용한다.
   - 작업 폴더의 설정 폴더 네 개를 빈 채로 미리 만들고 쓰기를 거부한다. 실행 중에 생긴 `.agents/hooks.json`은 샌드박스 밖에서 돌기 때문이다(T8 4차).
5. **Pi 워커와 다른 점 하나는 받아들인다.** `agy`는 대상 저장소의 `AGENTS.md`, `GEMINI.md`를 스스로 읽는다. 끄는 설정을 찾지 못했다(소유자가 선택지 (나), 곧 "받아들임"을 골랐다, 2026-12-05).

## 결과와 위험

- gemini 워커를 `agy`로 켠 실행 폴더는 `GEMINI_API_KEY`가 없어도 된다.
- **두 벌의 안전장치를 맞춰 유지해야 한다.** `agy`는 스스로 업데이트하고, 도구 이름과 훅 동작이 버전마다 바뀔 수 있다.
- **보호는 `agy` 샌드박스에 기댄다.** 문서상 Windows 11 24H2 이상(2026년 8월 업데이트 이후)에서만 된다. 확인 명령은 그때의 버전으로 셸 쓰기 세 곳만 본다.
- 셸이 **읽을 수 있는** 범위, 허용하지 않은 네트워크 주소가 막히는지는 확인하지 않았다.
- `.git` 쓰기는 그 하달의 브랜치 폴더 단위라 **같은 하달의 다른 이슈 브랜치를 워커가 쓸 수 있다.**
- `workerEnv`는 진짜 `APPDATA`, `LOCALAPPDATA`를 그대로 넘긴다. 가짜 홈은 일부만 분리한다.
- 샌드박스가 사용자 폴더와 상위 폴더의 권한에 통과 항목을 남기는 것으로 보인다.
- 15분 넘게 출력이 없는 명령, 구독 한도를 다 썼을 때의 끝남은 시험하지 않았다.

## 확인

- `agy` 1.5.24, Windows 11, PC 한 대에서 확인했다(T8 1~6차). 1.5.25에서는 확인 명령과 워커 1번만 봤다(T8 7차, PowerShell 캐시 자리 확인).
- 시험: `harness/test/agy-guard.test.mjs`, `agy-verify.test.mjs`, `run-worker.test.mjs`, `preflight.test.mjs`, `app/test/gemini.test.mjs`.
- 개발 실행한 앱의 [agy 확인하기]와 [사전 점검]을 시험용 실행 폴더에서 확인했다(T8 8차).
- 아직 확인하지 않은 것: 설치판에서 [설치]로 만든 실행 폴더에서의 확인.
