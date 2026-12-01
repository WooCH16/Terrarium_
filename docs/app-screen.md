# 관제탑 화면과 세션 이벤트

앱 본창의 관제탑 화면(`app/tower/`)이 무엇을 어디서 읽어 그리는지 적은 문서입니다. 코드의 기준은 `app/lib/flow.mjs`(기록 → 이벤트), `app/main.js`(IPC), `app/preload.cjs`(렌더러가 쓰는 API), `app/tower/app.js`(이벤트 → 화면)입니다.

화면 디자인은 소유자가 만든 Terrarium UI(캔버스 위에 코디네이터 창과 하위 세션 창이 뜨는 모양)를 옮긴 것입니다. 원본의 목(mock) 오케스트레이터와 예시 데이터는 가져오지 않았고, 모든 창과 숫자는 실제 기록에서 나옵니다.

## 1. 화면 구성

| 자리 | 무엇 | 출처 |
|---|---|---|
| 가운데 코디네이터 창 | 진짜 Claude Code 코디네이터 터미널(대화형, 실행 폴더에서 뜸). 창 아래 한 줄은 최근 흐름 기록 | `node-pty` + xterm(`app/tower/terminal.js`), 흐름 기록은 아래 이벤트 |
| 오른쪽 ADVISORS | 코디네이터가 부른 어드바이저 하나당 창 하나 | `guard.log` |
| 아래 OPERATORS | 하달 한 번(`handoffs/h<N>`)당 창 하나. 이름은 맡은 팀(개발·디자인·테스터·기획·보안 Operator), 팀이 없는 하달은 `Operator`(조사 하달은 `조사 Operator`). 하달 번호는 창의 `from Coordinator · h<N>` 줄에 | `handoffs/h<N>/dispatch.json`, `session.json` |
| 그 아래 WORKERS | 그 하달에서 워커를 부른 이슈 하나당 창 하나(한 줄에 셋, 넷째부터 아랫줄), 모델은 하네스가 고른 값 | `handoffs/h<N>/workers.jsonl`의 `start` |
| JEV 표시 | Jev가 판정하는 동안 켜짐. 어드바이저 쪽: 조언 판정(`run-reviewer --advice` → `advice-log.jsonl`). 오퍼레이터 쪽: 리뷰어 판정(코디네이터의 `run-reviewer --issue`, 코디네이터가 다음 도구를 쓸 때까지)과 워커 모델 라우팅(워커가 뜰 때 2.5초) | `jev.active` 이벤트 |
| 왼쪽 위 | [처음 화면], 실행 폴더 단추(목록, 다른 폴더 열기), 열어 둔 실행 폴더 탭 | 앱 설정(`prefs.json`)의 실행 폴더 목록 |
| 오른쪽 위 | live 수, 시각, 사용량, 톱니(설정 요약 → [설정 열기]) | statusline 파일, `gh api user`, 실행 폴더의 `harness.json` |

하달하지 않은 팀의 오퍼레이터, 하달에 없는 이슈의 워커는 화면에 나오지 않습니다. 미리 자리를 잡지 않고 실제로 생긴 세션만 그립니다.

일이 끝난 세션은 ✓를 5초 보인 뒤 사라집니다: 어드바이저는 조언이 Jev를 통과하면(또는 코디네이터에 돌아오면), 워커는 이슈가 `완료`로 끝나면, 오퍼레이터는 하달이 끝나고 그 아래 워커가 다 사라지면. 오류로 끝난 세션(막힌 워커와 그 오퍼레이터, 멈춘·끊긴 하달)은 남깁니다. 다시 부르면 새 창으로 뜹니다.

## 2. 기록 → 세션

| 세션 | 생기는 때 | 상태 |
|---|---|---|
| 어드바이저 `adv-<k>` | 코디네이터(`agent_type` 없음)의 `Agent` 도구 줄. 코디네이터는 advisor만 부를 수 있다(policy.mjs) | 어드바이저 줄이 오면 WORKING, `run-reviewer --advice`면 REVIEWING. Jev 조언 판정이 `허용`이거나 코디네이터가 Agent 아닌 도구를 다시 쓰면 DONE |
| 오퍼레이터 `op-h<N>` | 앱을 켠 뒤(또는 새 실행 뒤) 새로 생긴 하달 폴더, 또는 앱을 켤 때 도는 하달 | 세션 프로세스가 살아 있으면 WORKING, 끝난 시각이 있으면 DONE(`sessionOk: false`면 ERROR), 멈춤(`stopped.json`)·끊김(프로세스 없음)은 ERROR |
| 워커 `wk-h<N>-<이슈>` | `workers.jsonl`의 `start` 줄. 모델을 못 골라 `end`만 있는 이슈는 워커가 아니다 | `end`가 없으면 WORKING, `end`의 상태가 `완료`면 DONE, 그 밖(막힘, 실패)은 ERROR |

`guard.mjs`는 Agent 줄의 `summary`에 호출 설명(`description`)을 남깁니다. 어드바이저 창의 할 일 칸이 그 설명입니다.

## 3. 한 번의 실행(run)

- 실행 폴더를 연 뒤 사용자가 코디네이터 터미널에서 처음 한 줄을 보내거나(Enter), 사용자가 치지 않았는데 새 세션이 처음 생기면(앱을 늦게 켰거나 코디네이터가 이어서 일함) 실행을 엽니다.
- **그 뒤로는 새 지시가 와도 화면을 처음부터 다시 그리지 않습니다.** 남은 세션 창(도는 것, 오류로 끝난 것)은 그대로 두고, 새 차례에 생긴 세션만 더합니다. 끝난 세션은 원래대로 하나씩 사라집니다. 어드바이저 번호도 이어 갑니다. 코디네이터 창의 할 일은 새 지시로 바뀝니다.
- 끝 판정(DONE, "모든 하위 세션 완료", 세션 없이 답한 차례의 READY)은 차례마다 그 차례의 세션으로 다시 셉니다.
- 화면을 비우는 것은 실행 폴더를 바꿀 때뿐입니다.
- 기준점: 앱을 켤 때와 실행 폴더를 바꿀 때 이미 끝난 기록은 다시 그리지 않습니다.
- 코디네이터 상태: 세션이 돌면 DELEGATING, 세션이 다 끝나고 코디네이터가 20초 동안 도구를 쓰지 않으면 DONE(그 실행에 세션이 없었으면 READY), 그 사이는 THINKING. 잠잠함은 마지막 세션이 끝난 때부터도 셉니다(하달 동안 코디네이터는 `run-operator`를 기다리느라 도구를 쓰지 않기 때문입니다).
- 터미널이 떠 있지 않으면 상태 칸은 OFFLINE(끝났으면 ENDED)입니다.

## 4. 이벤트 모양

메인 프로세스가 `orchestrator:event`로 보냅니다. 모든 이벤트에 `type`과 `runId`가 있고, 화면은 지금 실행과 `runId`가 다른 이벤트를 버립니다.

| `type` | 내용 | 화면 |
|---|---|---|
| `run.started` | `text` | 앞 실행의 창·기록을 지운다(실행 폴더를 열거나 바꿀 때, `/testgo` 앞뒤) |
| `coordinator.status` | `status`: READY, THINKING, DELEGATING, DONE, ERROR | 코디네이터 창 오른쪽 위 표시 |
| `coordinator.log` | `text`, `tone`(user, info, advisor, operator, worker, success, error) | 코디네이터 창 아래 한 줄(최근 6줄을 기억) |
| `session.spawned` | `session`: `{ id, role, parentId, label, model, task }` | 창이 뜬다(SPAWNING) |
| `session.status` | `id`, `status`: SPAWNING, REVIEWING, WORKING, DONE, ERROR | 창의 상태 표시 |
| `session.output` | `id`, `text` | 창의 활동 한 줄(다음 상태 변화에 지워짐) |
| `session.removed` | `id` | 끝난 세션 창이 흐려지며 사라지고 자리를 다시 잡는다(그 아래 워커도) |
| `jev.active` | `side`(adv, ops), `on`, `ms`(있으면 그만큼만 켬) | JEV 표시가 켜진다. `on: false`면 2.5초 뒤 꺼진다 |
| `run.finished` | `ok` | 실행 하나가 끝남(한 번만). Jev 표시도 끈다 |

`role`은 `advisor`, `operator`, `worker`이고, 워커의 `parentId`는 그 하달의 오퍼레이터 id입니다. 화면을 다시 읽으면(창 다시 읽기) 메인 프로세스가 지금 실행의 세션과 상태를 다시 보냅니다(`FlowTracker.replay`).

## 5. 위쪽 칸의 값

- **사용량:** 앱은 코디네이터를 띄울 때 `--settings <앱 데이터>/coordinator-settings.json`으로 statusline 명령 하나를 더합니다(`app/lib/statusline.mjs`). Claude Code가 statusline에 주는 JSON에서 `rate_limits.five_hour`, `rate_limits.seven_day`, `context_window.used_percentage`, 모델 이름, 버전만 골라 `<앱 데이터>/coordinator-status.json`에 씁니다. 한도 값은 Claude Pro·Max 구독에서, 세션의 첫 응답 뒤에만 옵니다. 값이 없으면 "첫 답 뒤 표시"로 보입니다. 관제탑은 이 파일을 3초마다 읽습니다. 실행 폴더의 훅·권한 설정은 건드리지 않습니다.
- **계정별 한도(사용량 단추를 누름):** 연결된 계정마다 읽을 수 있는 한도만 보입니다(`app/lib/limits.mjs`, `limits:get`). Claude는 위 statusline 값(5시간·주간·컨텍스트), GitHub는 `gh api rate_limit`의 REST API 남은 횟수(1분 기억)를 막대로 보입니다. Pi(anthropic·meta)는 `pi auth check --json --no-refresh`의 연결 상태(5분 기억), Gemini·Jev는 키 보관 여부만 보입니다. 이 넷은 제공사가 남은 한도를 알려 주는 길이 없어 막대를 그리지 않고 그렇게 적습니다. 키 값과 자격 증명은 읽지 않습니다.
- **계정:** GitHub 로그인 이름(`gh api user`, 5분 기억), 실행 폴더의 지정 저장소, 사전 점검 통과 여부.
- **워커 모델:** 하네스가 이슈마다 정합니다(Jev 라우팅). 화면에서는 보기만 합니다.

## 6. 화면 다루기

- 배경 끌기: 화면 이동. 휠: 확대·축소. 배경 두 번 누르기: 원위치. 배경 클릭: 파동.
- 코디네이터 창과 세션 창: 머리줄을 끌어 옮기고, 가장자리를 끌어 크기를 바꿉니다.
- 오퍼레이터 창 두 번 누르기: 그 하달의 워커와 모델, 상태.
- 실행 폴더 바꾸기: 코디네이터가 떠 있고 진행 중인 세션이 있으면 창 닫기와 같은 경고가 뜹니다. [돌아가기]면 폴더를 바꾸지 않습니다.
- 단축키: F5 다시 읽기(Ctrl+R은 터미널이 씁니다).
- 창 닫기: 진행 중인 세션(도는 어드바이저·오퍼레이터·워커, 일하는 코디네이터)이 있으면 "진행중인 세션이 있습니다." 경고와 [확인]·[돌아가기]가 뜹니다. [확인]은 앱과 코디네이터 터미널을 닫고(코디네이터의 지금 차례는 끊김), [돌아가기]는 그대로 둡니다. 이미 하달된 오퍼레이터·워커는 따로 도는 프로세스라 앱을 닫아도 끝까지 갑니다. 진행 중인 세션이 없으면 묻지 않고 닫힙니다.
- 코디네이터 터미널은 화면 배율을 되돌려 늘 1배로 그립니다. 축소해도 글자가 흐려지지 않고 마우스 선택 위치가 맞습니다. 배율이 바뀌면 터미널 칸 수가 바뀝니다.

## 7. 화면 시험 `/testgo`

코디네이터 터미널에 `/testgo`를 치고 Enter를 누르면 화면 모양을 보는 시험이 3분 동안 돕니다(`app/lib/testgo.mjs`).

- 그 줄은 코디네이터에 보내지 않습니다(친 글자는 지웁니다). 하네스·모델·GitHub를 부르지 않고 실행 폴더에 아무것도 쓰지 않습니다. 코디네이터가 떠 있지 않을 때도 됩니다.
- 어드바이저 3명, 다섯 팀 오퍼레이터 전부가 뜨고, 워커는 4초마다 한 명씩 늘어납니다(n번째 팀 아래 n명, 모두 15명).
- Jev 표시가 12초마다 어드바이저 쪽과 오퍼레이터 쪽을 번갈아 4초씩 켭니다.
- 3분이 지나면 시험 전 화면으로 돌아갑니다. 시험 동안에도 진짜 기록은 계속 세고, 돌아올 때 지금 상태를 다시 그립니다. 다시 치면 처음부터 다시 돕니다.

## 7-1. 업데이트 알림

설치판(`app.isPackaged`)에서만 켭니다. 코드는 `app/lib/updater.mjs`(`UpdateNotifier`)이고, `electron-updater` 6이 GitHub 릴리스(`package.json`의 `build.publish`: `WooCH16/Terrarium_`)를 읽습니다. 미리보기 버전(`-beta.n`) 설치판은 미리보기와 정식 릴리스 가운데 가장 새것을, 정식 버전 설치판은 정식 릴리스만 받습니다(electron-updater가 버전의 꼬리표로 정함).

- **확인:** 앱을 켜고 10초 뒤, 그 뒤 6시간마다. 확인에 실패하면(오프라인 등) 조용히 넘어가고 다음 확인 때 다시 봅니다.
- **받기:** 새 버전이 있으면 뒤에서 받습니다. 관제탑 위쪽 가운데에 "새 버전(…)이 있습니다. 받는 중… n%"를 띄웁니다. 받다가 실패하면 그렇다고 알립니다.
- **깔기:** 다 받으면 [지금 재시작]·[나중에]. [지금 재시작]은 조용히 깔고 다시 켭니다. 세션이 돌고 있으면 먼저 "진행중인 세션이 있습니다." 경고를 띄웁니다(확인·돌아가기). [나중에]는 이 알림만 숨기고, 앱을 닫을 때 깔립니다.
- **이벤트:** 메인 → 관제탑 `update:status` `{ state: idle|downloading|ready|error, version, percent }`. 관제탑은 `update:status`(지금 상태 읽기), `update:install`(지금 재시작)을 부릅니다.
- **릴리스 올리기:** `npm run dist`(`--publish never`, 손으로 올림)가 `app/dist/`에 설치 파일, `.blockmap`, `latest.yml`을 만듭니다. 세 파일을 모두 GitHub 릴리스에 올려야 설치판이 새 버전을 봅니다. `latest.yml`에는 설치 파일 이름과 SHA-512가 들어 있어, 올린 파일 이름이 다르면 받지 못합니다. 그래서 공백을 `-`로 바꾼 이름(`Terrarium-Setup-<버전>.exe`)으로 올립니다.
- **실제 확인:** 2026-11-24 설치판 0.2.0-beta.4가 0.2.0-beta.5를 알리고, [지금 재시작]으로 다시 설치 없이 업데이트됐습니다(소유자 확인). 기록은 `docs/checks/app-screen-replace.md`의 "업데이트 알림".

## 8. 시험

- `cd app && npm test`: 기록 → 이벤트(`test/flow.test.mjs`), `/testgo` 시간표와 입력 가로채기(`test/testgo.test.mjs`), 업데이트 알림 상태(`test/updater.test.mjs`). 기록은 하네스의 기록 함수(`writeDispatch`, `logWorker`)로 씁니다.
- `cd app && npm run smoke`: 진짜 앱 창을 띄우고 입력 이벤트로 움직입니다. 코디네이터는 가짜(`test/fake-coordinator.mjs`)라 모델·네트워크·GitHub를 부르지 않습니다. 하달 한 번에 딱 필요한 세션(어드바이저 1, 하달한 두 팀의 오퍼레이터, 워커 2)만 뜨는지, 끝난 세션이 사라지는지, Jev 판정 때 Jev 표시가 켜지는지, 하위 세션 없는 차례에는 아무것도 뜨지 않는지, 새 지시가 화면을 비우지 않는지, 세션이 도는 동안 창을 닫으면 경고가 뜨는지, `/testgo`(짧게 15초로 돌림), 업데이트 알림 띠 등 37개를 봅니다. 결과와 그림은 `app/out/smoke/`.
- 실제 모델로 도는 종단 시험은 `harness/e2e/`(비용 발생)입니다.

## 9. 예전 관제탑에서 빠진 것

0.2.0에서 화면을 바꾸며 저장소 루트의 예전 관제탑(`index.html`, `css/`, `js/`, `assets/`)을 지웠습니다. 그와 함께 빠진 것: 오른쪽 폴더 패널(파일 트리, 수정 중 주황·완료 초록 표시, 폭 조절·접기), 팀 상세·통합·사무실(픽셀 그림) 보기, 늘 다섯 자리인 역할 카드, 브라우저 미리보기(목 데이터). 하달과 이슈 진행은 설정 화면의 진행 기록 탭에 그대로 있습니다.
