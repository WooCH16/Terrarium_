# 앱 로직 시험의 Rust 이식 (2026-12-21)

`app/test`의 시험 75개가 어디로 갔는지 적는다. 원본 시험은 2026-12-26에 지웠다.

- Rust로 옮김 57, 일부 10, 화면 시험 8. 합 75.
- 화면 시험 8개는 `app/tower`의 JS를 본다. 화면은 JS로 남으므로 Rust로 옮기지 않고, `app/lib`에 기대지 않는 `app/test/tower.test.mjs`로 모았다. Electron 판을 지워도 남는다.
- 일부: 창(App) 안의 동작이라 단위 시험이 못 닿는 부분이 있다. 비고에 적었다.
- 이름 있는 시험 말고도, 원본 `app/lib`의 함수 16개를 무작위 입력으로 돌린 기대값 2,400건을 `rust/tests/golden/fn-app.jsonl`에 얼렸다(`cargo test`가 Node 없이 재생). `app/lib`를 지우면 다시 만들 수 없고, 얼린 것이 기준이다.
- 골든이 다루지 않는 것(이름 있는 시험만 있다): 규칙 갱신, Gemini 상태·확인·한도, 동시 워커 수 계산, 설정 저장, 키 보관, `read_status`, 업데이트 알림, 껍데기의 터미널·재검사·에이전트 목록.
- 이식 뒤에 더한 오퍼레이터 컴퓨터 목록 검사는 computers.test.mjs(3)와 services 시험 3개가 같은 경우를 본다. 위 75개에는 들어 있지 않다.
- 골든의 앱 항목은 수를 값으로 비교한다(800과 800.0은 같다). 화면(JS)이 읽는 값이고 Node 대조도 그렇게 본다.

**2026-12-26에 아래 "지울 때"의 1~3을 했다**([ADR 0021](../../adr/0021-remove-electron.md)). 이 문서의 나머지는 지우기 전의 기록이다.

## Electron 판을 지우기 전 상태 (2026-12-21)

아래 "지울 때" 목록을 숨기거나 뺀 상태에서 다음이 통과했다(이 컴퓨터, 한 번). CI는 이 상태를 돌리지 않는다.

- `scripts/check.js`, `run-all.mjs --group core --quick`, `scripts/test.mjs --fast`(633개: 통과 632, 건너뜀 1), `freeze-golden.mjs`(골든 내용 변화 없음), `rust/shell/test/run.mjs`
- `build-release.mjs`(설치 파일 10.3MB)와 `stage-assets.mjs`, `upgrade.mjs` 19항목

| 막던 것 | 고친 것 |
|---|---|
| electron 패키지가 없으면 설치 파일 만들기가 실패 | `build-release.mjs`에 `electronVersion`(문제 기록 64) |
| `run-all.mjs`의 무작위 앱 로직 대조가 `app/lib`를 읽음 | `app/lib`가 있을 때만 돌린다 |
| `freeze-golden.mjs` 전체 실행이 `app/lib`를 읽음 | 없으면 `fn-app.jsonl`과 manifest 항목을 그대로 둔다 |
| 앱 시험 목록이 파일 이름을 하나씩 적음(`scripts/test.mjs`에는 `workerlimit`이 빠져 있었다) | `app/test/*.test.mjs`를 폴더에서 읽는다 |
| `node-inventory`가 `extraResources`를 요구 | `electron`이 의존성에 있을 때만 |
| 릴리스 절차와 문서가 Electron 판을 기본으로 적음 | Rust 판을 기본으로, Electron 줄은 `app/main.js`가 있는 동안만 |

### 지울 때

1. 파일: `app/main.js`, `app/preload.cjs`, `app/lib/`, `app/test/smoke.mjs`, `app/test/{agents,computers,flow,gemini,lib,limits,links,robust,testgo,updater,workerlimit}.test.mjs`, `scripts/shell/record-ipc.cjs`, `rust/shell/test/keys-compat.cjs`, `scripts/parity/fuzz-app.mjs`
2. `app/package.json`: `main`, `devDependencies.electron`, `dependencies`의 `electron-updater`·`node-pty`, `scripts`의 `start`·`smoke`·`predist`·`dist`, `build`의 `directories`·`files`·`asarUnpack`·`npmRebuild`·`extraResources`. 그 뒤 `npm install`로 `package-lock.json`을 새로 쓴다.
3. 문서의 "Electron 판"·"`app/main.js`가 있는 동안" 줄: `.claude/skills/`의 `release`, `issue-flow`, `ci-batch-flow`, README 두 벌, CONTRIBUTING 두 벌, `docs/app-screen.md`

확인하지 않은 것: 2번 뒤에 `package-lock.json`을 새로 써서 `npm ci`부터 다시 한 것(연습은 패키지 폴더를 숨기기만 했다).

| Rust 시험 | 전 | 지금 |
|---|---|---|
| `bridge.test.mjs` | `preload.cjs`와 직접 대조 | `bridge-contract.json`(Electron에서 뽑음)과 대조. `preload.cjs`가 있으면 그것도 계약과 대조 |
| `statusline.mjs` | `app/lib/statusline.mjs`와 직접 대조 | `statusline-golden.json`과 대조. 원본이 있으면 함께 대조 |
| `keys-compat.mjs` | Electron의 safeStorage로 쓰고 읽음 | 같은 저장 모양(DPAPI 열쇠 + AES-256-GCM)을 직접 쓰고 읽음. `electron`이 있으면 진짜와 서로 읽히는지도 확인 |
| `upgrade.mjs` | 지금 `app/`로 Electron 판을 만듦 | `v0.3.15` 태그에서 Electron 판을 만듦(npm ci로 내려받기 필요) |
| `pair.mjs`, `compare.ps1` | Electron과 화면을 눈으로 대조 | 지웠다. 대조할 상대가 Electron뿐이고, 새 설정 화면과 이름이 맞지 않아 이미 낡았다(`capture.ps1`은 `window.mjs`가 써서 남김) |

`app/`에서 Electron을 지워도 남는 것: `tower/`, `renderer/`, `assets/`, `package.json`(설치 정보와 `electron-builder`), `test/tower.test.mjs`, `test/fake-coordinator.mjs`·`test/fake-agy.mjs`(Rust 스모크가 쓴다).

## lib.test.mjs (12)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| 코디네이터 터미널 인자는 README 실행 절과 같은 설정이고 대화형이다(-p 없음, 결정 8-18) | 옮김 | `term::coordinator_args_…, only_a_uuid_…` | Rust 판은 --settings를 늘 넘기고, 이상한 id는 던지지 않고 거른다 |
| 터미널: 처음엔 앱이 정한 세션 id로 띄우고, 끝난 뒤에는 그 id로 이어 연다(--continue를 쓰지 않는다) | 일부 | `term::nonsense_sizes_are_ignored` | 이어 열기, 닫은 터미널의 종료 안 알림, 트리째 끝내기는 창(App) 안이라 단위 시험이 없다 |
| 터미널: 이어 열 대화가 없으면(신뢰 확인에서 끝낸 첫 실행) 새 세션 id로 바로 다시 띄운다 | 일부 | `term::starts_fresh_when_…` | 판정만. 다시 띄우는 동작은 App 안 |
| 터미널 환경: 앱을 띄운 Claude Code 세션의 표지는 지우고 사용자 설정과 키는 둔다 | 옮김 | `term::coordinator_env_drops_…` |  |
| 터미널: 저장된 세션 id가 이상하면 버리고 새로 띄운다 | 옮김 | `term::only_a_uuid_is_…` |  |
| 키 보관: 이름은 정해진 둘만, 값은 암호화해 쓰고, 상태에는 있음/없음만 보인다 | 옮김 | `services::keys_keep_only_…` |  |
| 진행 표시: 이슈 상태 라벨, 하달, 조언 판정, 훅 거부를 읽기만 한다 | 옮김 | `status::reads_labels_handoffs_…` |  |
| 설치: 비공개가 아닌 저장소는 setup을 부르지 않고 막는다. 비공개면 --project와 함께 setup.mjs를 부른다 | 옮김 | `services::a_repository_that_is_not_private_…` |  |
| 설치(결정 8-28): 저장소가 없으면 동의(createRepo) 없이는 setup을 부르지 않고 missing을 알린다. 동의하면 --create-repo를 넘긴다. 다른 실패는 동의가 있어도 막는다 | 옮김 | `services::a_missing_repository_…` |  |
| 하달 기록 읽기: 팀 없는 옛 하달도 읽고(팀 없음, 워커 모름), 모델을 못 골라 end만 있는 이슈와 깨진 줄은 워커로 세지 않는다 | 옮김 | `status::old_handoffs_have_no_team_…` |  |
| 하달: 끝난 시각이 없어도 적힌 프로세스가 다 죽었으면 도는 중이 아니라 orphaned. 드라이버만 살아 있어도 도는 중 | 옮김 | `status::a_handoff_whose_processes_died_…` |  |
| 설치(결정 8-32): 대상 프로젝트 origin이 GitHub면 대상 저장소로 넘기고, 동의했을 때만 --add-workflows(아니면 --no-workflows) | 옮김 | `services::a_github_origin_…` |  |

## robust.test.mjs (18)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| 실행 폴더 바꾸기: 도는 세션이 있으면 묻고, [돌아가기]면 바꾸지 않는다 | 일부 | `handlers::switching_asks_only_…` | 물을 창을 만드는 부분만. 답에 따라 바꾸는 단계는 App 안 |
| 탭 닫기: 지금 탭을 닫으려는데 바꾸기를 거절하면 탭이 남는다 | 옮김(화면) | `app/test/tower.test.mjs` | 원문 그대로 |
| 메뉴: 다시 읽기는 터미널이 쓰는 Ctrl+R을 잡지 않는다 | 옮김 | `handlers::reload_is_f5_…` | preload.js·main.rs의 글자 대조 |
| 진행 기록: 하네스의 모든 상태와 결정 이슈 라벨을 안다 | 옮김 | `status::knows_every_harness_state_…` |  |
| 키 파일이 깨져도 읽기는 던지지 않고, 새 값을 저장할 수 있다 | 옮김 | `services::a_broken_key_file_…` |  |
| 터미널 시작이 던지면 오류를 보이고, Enter로 다시 시도할 수 있다 | 옮김(화면) | `app/test/tower.test.mjs` | 원문 그대로 |
| 바깥 명령이 시간 초과면 그렇다고 알린다 | 옮김 | `services::a_command_that_takes_too_long_…` |  |
| 설정 저장: 합쳐 쓰고, 쓰다 실패해도 있던 설정은 남는다 | 옮김 | `services::prefs_are_merged_…` |  |
| 규칙 확인과 적용: 옛 규칙이면 알리고, 적용하면 백업을 남기고 같아진다 | 옮김 | `services::outdated_rules_…` | setup.mjs의 답은 정해 둔다. 실제 실행은 껍데기 스모크가 본다 |
| 규칙 확인: 다른 하네스 폴더를 쓰는 실행 폴더는 건드리지 않는다 | 옮김 | `services::a_run_folder_of_another_harness_…` |  |
| 관제탑: [적용]이 성공하면 백업 위치를 알리고, 거절하면 알림이 남는다 | 옮김(화면) | `app/test/tower.test.mjs` | 원문 그대로 |
| 관제탑: 화면 미리보기 동안에만 설명 띠를 켠다 | 옮김(화면) | `app/test/tower.test.mjs` | 원문 그대로 |
| 사전 점검 통과는 통과한 앱 버전에서만 통한다: 업데이트하면 다시 해야 한다 | 옮김 | `services::a_preflight_pass_holds_…` |  |
| 업데이트 뒤: 지난 통과 기록이면 사전 점검을 스스로 돌리고 통과를 새 버전으로 적는다 | 일부 | `handlers::a_passing_recheck_…` | 결과 해석만. 기록 쓰기와 알림은 App 안 |
| 업데이트 뒤: 이 버전에서 통과했거나 통과한 적이 없으면 돌리지 않는다 | 일부 | `handlers::a_recheck_runs_only_…` | 판정 함수(preflight_state)만. recheck()의 분기는 App 안 |
| 업데이트 뒤: 점검에 실패하면 필수 실패 항목을 알리고 실패로 적는다 | 일부 | `handlers::a_failing_recheck_…` | 알림 글과 통과 여부만. 기록 쓰기는 App 안 |
| 업데이트 뒤: 점검을 돌리지 못하면 적지 않아 다음 시작에 다시 한다 | 일부 | `handlers::a_recheck_that_could_not_run_…` | "다음 시작에 다시"는 적지 않는 것으로만 확인 |
| 업데이트 뒤: 점검 중에 또 불러도 점검은 한 번이고, 부른 쪽마다 안내를 받는다 | 일부 | `handlers::callers_during_a_recheck_…` | 점검이 한 번인지만. 부른 쪽마다의 알림은 App 안 |

## gemini.test.mjs (7)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| 설정 쓰기: 다른 값은 두고 gemini.cli만 합친다. 하네스가 그대로 읽는다 | 옮김 | `services::choosing_agy_…` |  |
| 설정 쓰기: 파일이 깨졌으면 덮어쓰지 않고 알린다 | 옮김 | `services::a_broken_local_config_…` |  |
| 상태: 꺼짐, 확인 필요, 확인됨, 버전 바뀜, 설치 안 됨 | 옮김 | `services::gemini_state_goes_…` |  |
| 상태: 하달이 도는 중이면 busy, 끝났거나 죽었으면 아니다 | 옮김 | `services::a_running_handoff_…` |  |
| 확인 단추: 실행 폴더의 agy-verify를 돌리고, 하달 중이거나 이미 도는 중이면 돌리지 않는다 | 일부 | `services::verify_runs_agy_verify_…` | "이미 확인하는 중" 거절은 App의 표시라 단위 시험이 없다 |
| 한도: agy usage의 Gemini 줄만 읽는다. 못 읽으면 null | 옮김 | `services::quota_reads_only_…` |  |
| 앱의 사전 점검 문구는 명령 대신 [agy 확인하기] 단추를 가리킨다 | 옮김 | `services::preflight_wording_…` |  |

## limits.test.mjs (8)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| 한도 창: 읽을 수 있는 한도는 막대로, 못 읽는 계정은 상태와 이유만 | 옮김 | `ui::readable_limits_…` |  |
| 한도 창: 아무것도 못 읽으면 모름과 할 일을 적는다 | 옮김 | `ui::nothing_readable_…` |  |
| 한도 창: 실행 폴더가 agy면 Antigravity 줄에 쓴 양 막대를 5시간, 주간 순으로 보인다 | 옮김 | `ui::an_agy_folder_…` |  |
| 한도 요약: Claude의 대표 %는 컨텍스트를 뺀 창 중 가장 높은 값이고, 남은 시간은 그 창의 것이다 | 옮김 | `ui::the_headline_percent_…` |  |
| 한도 요약: 남은 시간 표기는 일+시간, 시간+분, 분이고, 지났거나 모르면 비운다 | 옮김 | `ui::remaining_time_…` |  |
| 한도 요약: 못 읽은 계정은 대표 %가 없고, 오른쪽에 보일 짧은 이유가 있다 | 옮김 | `ui::unread_accounts_…` |  |
| 한도 요약: 한 줄 요약에는 Claude와, agy를 켠 Antigravity만 넣는다 | 옮김 | `ui::the_top_line_…` |  |
| 한도 창: 지난 초기화 시각(쓰지 않은 창의 1970년 값)은 적지 않는다 | 옮김 | `ui::a_past_reset_time_…` |  |

## links.test.mjs (2)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| 터미널 링크: http·https만 기본 브라우저로 연다(로컬 개발 서버 포함) | 옮김 | `ui::terminal_links_…` |  |
| 터미널 링크: 다른 프로토콜·계정 정보·이상한 값은 열지 않는다 | 옮김 | `ui::terminal_links_…` |  |

## testgo.test.mjs (10)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| /testgo: 어드바이저 3, 오퍼레이터 다섯 팀, 워커는 한 명씩 늘어 n번째 팀 아래 n명, 20초 안에 다 뜨고 1분 뒤 끝 | 옮김 | `ui::preview_spawns_…` |  |
| /testgo: Jev는 일정 간격으로 어드바이저 쪽과 오퍼레이터 쪽이 번갈아 켜진다 | 옮김 | `ui::preview_alternates_jev_…` |  |
| /testgo 줄은 코디네이터에 보내지 않고(친 글자는 지움), 다른 줄은 그대로 보낸다 | 옮김 | `ui::the_preview_line_is_erased_…` |  |
| 마우스·포커스·붙여넣기 표시는 친 글자가 아니다: 화면 기록 줄에 들어가지 않는다 | 옮김 | `ui::mouse_focus_and_paste_…` |  |
| /testgo를 치는 사이에 마우스를 움직여도 /testgo로 알아본다(마우스는 그대로 보낸다) | 옮김 | `ui::moving_the_mouse_…` |  |
| 배치: 워커는 한 줄에 셋, 넷째부터 아랫줄. 창끼리 겹치지 않고 연결선이 창을 지나지 않는다 | 옮김(화면) | `app/test/tower.test.mjs` | 원문 그대로 |
| 배치: 워커 셋까지는 한 줄 | 옮김(화면) | `app/test/tower.test.mjs` | 원문 그대로 |
| 배치: 어드바이저는 세로 셋, 넷째부터 옆에 새 줄. 연결선이 창을 지나지 않는다 | 옮김(화면) | `app/test/tower.test.mjs` | 원문 그대로 |
| 배치: 오퍼레이터 줄과 그 연결선은 어드바이저 아래에 있다(코디네이터 창이 작아도) | 옮김(화면) | `app/test/tower.test.mjs` | 원문 그대로 |
| /tpreview가 사용자 명령이고 /testgo도 그대로 된다 | 옮김 | `ui::tpreview_is_the_user_command_…` |  |

## flow.test.mjs (9)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| 흐름(결정 8-38): 워커가 묻고 답을 받지 못한 채 오퍼레이터가 끝나면 그 워커는 오류로 닫힌다(일하는 중으로 남지 않는다) | 옮김 | `flow::a_worker_left_asking_…` |  |
| 흐름: 하달한 팀의 오퍼레이터와 하달 이슈의 워커만 뜬다(어드바이저 1, 개발 하달 워커 2, 테스터 하달 워커 0) | 옮김 | `flow::only_the_dispatched_…` |  |
| 흐름: 앱을 켜기 전에 끝난 하달은 다시 그리지 않고, 도는 하달은 이어서 그린다 | 옮김 | `flow::finished_handoffs_…` |  |
| 흐름: 하위 세션 없이 답한 차례는 세션 0, 잠잠해지면 READY. 새로 친 줄은 화면을 비우지 않는다 | 옮김 | `flow::a_turn_without_subsessions_…` |  |
| 흐름: 멈춘 하달·끊긴 하달은 오류, 같은 차례에 병렬로 부른 어드바이저는 둘 다 돌다가 함께 끝난다 | 옮김 | `flow::stopped_and_cut_off_…` |  |
| 흐름: 조언이 Jev를 통과하면 어드바이저는 사라지고, 다시 부르면 새로 뜬다. 리뷰어 판정 동안 오퍼레이터 쪽 Jev가 켜진다 | 옮김 | `flow::a_passed_advisor_…` |  |
| 흐름: 새 지시가 와도 남은 세션은 그대로 있고, 새 세션만 더해진다(오류 창 유지, 어드바이저 번호 이어 감) | 옮김 | `flow::a_new_order_…` |  |
| 기록 읽기: 쓰는 도중의 반쪽 줄은 세지 않고, 완성되면 그 줄을 놓치지 않는다. 새로 붙은 줄만 읽는다 | 옮김 | `flow::a_half_written_line_…` |  |
| 기록 읽기: 이미 끝난 하달(skip)은 폴더를 읽지 않고 이름만 둔다 | 옮김 | `flow::a_skipped_handoff_…` |  |

## updater.test.mjs (3)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| 업데이트 알림: 확인 주기는 1시간이다 | 옮김 | `updater::checks_hourly` | 앞서 있던 시험 |
| 업데이트 알림: 찾기만 하고 받지도 깔지도 않는다. [업데이트]를 눌러야 받고, 다 받으면 자동으로 깐다 | 옮김 | `updater::finds_only_…` | 앞서 있던 시험 |
| 업데이트 알림: 확인 실패는 조용히, 받는 중 실패만 알린다. 주기 확인을 건다 | 일부 | `updater::check_failures_…` | 앞서 있던 시험. 타이머를 거는 호출은 보지 않고 간격 상수만 본다 |

## workerlimit.test.mjs (3)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| 동시 워커 수: 기본은 자동이고 처음에는 보수적으로 2개 이하, 학습 중이라고 알린다 | 옮김 | `services::worker_limit_starts_…` |  |
| 동시 워커 수: 직접 정하면 그 값이 적용되고, 자동으로 되돌릴 수 있다. 이상한 값은 거부 | 옮김 | `services::a_chosen_worker_limit_…` |  |
| 동시 워커 수: 학습 표본이 쌓이면 자동 한도가 비용에 맞춰 달라지고 문구에 학습 값이 보인다 | 옮김 | `services::learned_samples_…` |  |

## agents.test.mjs (3)

| 원본 시험 | 결과 | Rust 시험 | 비고 |
|---|---|---|---|
| 실행 파일을 찾은 에이전트만 감지됨이고 경로를 보인다 | 옮김 | `handlers::only_found_agents_…` |  |
| 모델은 그 CLI로 도는 하네스 러너의 값이다 | 옮김 | `handlers::only_found_agents_…` |  |
| 설정을 읽지 못해도 목록은 나오고 모델만 비어 있다 | 옮김 | `handlers::an_unreadable_config_…` |  |
