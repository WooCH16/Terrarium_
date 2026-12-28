# 계획: 전체를 Rust로 (화면은 그대로)

상태: **옮기기 끝, 0.4.0-beta.1(미리보기)로 냄.** 진짜 하달도 Rust 판으로 통과했다(2026-12-22). 예전 Electron 껍데기(`app/main.js`, `app/lib/`)는 소유자의 말에 따라 2026-12-26에 지웠다([ADR 0021](../adr/0021-remove-electron.md)). 아래의 `app/lib` 이야기는 그 전의 기록이다. 소유자 승인 2026-12-16 19:57(결정 8-68). 앞선 시험 결과는 [rust-harness-report.md](../checks/rust/rust-harness-report.md)이며, 그때의 "나머지 이식은 폐기" 권고는 소유자가 뒤집었다.

## 목표와 끝나는 조건
하네스와 앱의 동작이 Rust 실행 파일에서 나오고, 화면(`app/tower`)은 한 줄도 바뀌지 않는다.
- 옮긴 명령마다 같은 입력에 Node 판과 같은 출력·종료 코드·파일 결과(대조 시험).
- 가짜 gh·가짜 모델 하달 시나리오 통과.
- 앱: `git diff`에 `app/tower` 변경 0, `window.terrarium` 40개 함수, 같은 화면 캡처, 앱 시험 통과.
- 실제 하달 최대 3번(시험용 저장소는 첫 하달 직전에 소유자에게 묻는다. 만들거나 고르지 않는다).
- 안 되는 항목은 이유와 함께 "미완료"로 남긴다.

## 안전 한도
3일(2026-12-19 19:57까지), 실제 하달 3번. 푸시·병합·릴리스 없음. Node 코드는 마지막 단계에서 소유자 판단으로만 지운다. 권한 확대·안전장치 약화 없음.

## JavaScript로 남는 것
`app/tower`와 렌더러(화면), `harness/worker/pi-ask.js`(Pi가 확장으로 읽는다), 시험용 `stubs/`·`fixtures/`, 그리고 아래 방식의 얇은 진입 파일.

## 방식 (어시스턴트가 정한 것, 결정 8-69)
- **명령 모양은 바꾸지 않는다.** 안전장치의 허용 목록이 `node <하네스>/operator/<이름>.mjs` 모양이라, 그 파일은 남기고 안에서 같은 인자로 Rust 실행 파일을 부른다. 지침·옛 실행 폴더가 그대로 동작한다. exe를 직접 부르게 바꾸는 것(허용 목록 수정, Node 제거)은 마지막의 별도 단계이며 소유자가 정한다.
- 실행 파일은 `harness/bin/`(안전장치가 쓰기를 막는 하네스 폴더 안)에 둔다. 환경 변수로 아무 실행 파일이나 고르게 하지 않는다(시험 전용 제외).
- 실행 파일이 없으면 Node 판이 그대로 돌았다. **결정 8-77부터는 닫는다**(명령은 종료 코드 127, 안전장치 훅은 거부). 아래 "Node 구현 정리".
- 함수 단위 시험은 손으로 다시 쓰지 않고, 시험이 부르는 함수의 입력·결과를 기록해 Rust에 재생한다(1차의 코퍼스 방식 확장). Node 모듈은 대응하는 Rust 시험이 생긴 뒤에만 지운다.

## 순서
| 단계 | 내용 | 끝남 확인 | 상태 |
|---|---|---|---|
| 0 | beta 병합, 전체 시험 기준선, 시험 대응표 다시 계산 | 시험 실패 0 | 병합 `01e7aa0`, 기준선 통과. 시험 대응표 다시 계산함(아래 "시험 대응표") |
| 1 | 앱 기준 자료(화면 캡처, `window.terrarium` 계약 기록), 껍데기 시험(MinGW → `wry`/`tao` → WebView2 → ConPTY → 터미널). 시간 상한 4시간, 실패하면 기록하고 2로 | 화면이 Rust 창에 뜬다 | **통과**(아래) |
| 2 | 잎 모듈: `protocol`·`issue-body`·`report`·`config`·`handoff`·`decision`·`worker-slots`·`github-flow`·`env-file`·`worker-env` | 함수 재생 대조 | **옮김**(2026-12-16): 10개와 프로세스 실행 도우미. 함수 코퍼스 1,181건과 무작위 대조(잎 모듈·설정·흐름·가짜 gh·로컬 저장소·자리 표)가 모두 같음. 대조 없음: 자원 측정(`createSampler`), 메모리 실측에 따르는 자동 한도(`currentLimit`), `poll`, 자리를 기다리는 반복(Rust 단위 시험만). `node scripts/parity/run-all.mjs`로 한 번에 돌린다. 아직 명령에 연결하지 않음 |
| 3 | `launch`·`model-exec`(서로 참조)·`background`·`runners`·`jev` | 함수 재생 + 가짜 세션 | **옮김**(2026-12-16): 순수한 부분은 무작위 76,500건, 네트워크·git·자식 프로세스는 직접 대조 139건이 같음. 대조 없음: 분리 실행의 띄우기·기다리기(`startAndWait`·`waitFor`·`cliEntry`)는 4단계의 명령 시험에서 확인. 빌드에 MinGW `dlltool`이 PATH에 있어야 함 |
| 4 | 명령: `run-worker`·`run-operator`·`run-research`·`run-reviewer`·`stop-operator`·`wait-operator`·`route-issue`·`result-draft`·`ask-advisor` | 명령 시험(같은 시험을 진입 파일로) | **옮김**(2026-12-16): 명령 9개를 옮기고 진입 파일에 연결. `harness/bin/terrarium-harness.exe`가 있으면 Rust로, 없으면 Node로 돌았다(결정 8-77부터 없으면 닫힌다)(`harness/native.mjs`, 만들기 `node scripts/build-native.mjs`, 지우기 `--remove`). 실행 파일은 저장소와 설치 파일에 넣지 않는다(`.gitignore`, `extraResources`의 `!bin/**`). 대조: 기존 시험 487개가 Rust `main`으로 통과, 워커 16가지 상황의 결과물(`worker-diff.mjs`), 진입 파일 22건과 분리 실행·대기의 교차 읽기(`entry-diff.mjs`). 대조 없음: 진짜 agy의 버전 확인, 여러 워커가 자리를 두고 겨루는 경우(Rust·Node 섞임) |
| 5 | `merge-adapter`(`run-operator`와 서로 참조)·`push-branch`·`run-train` | 명령 시험 | **옮김**(2026-12-17): `merge-adapter`(enqueue·land·reflect)·`push-branch`·`run-train`을 옮기고 진입 파일에 연결. 합치기 시험은 어댑터 자체(`createLocalSequential`)도 Rust로 바꿔 끼워 돌린다(`enqueue` 52번·`land` 94번). 판단 함수 4개는 무작위 13,000건, 진짜 git·진짜 `node --test`·가짜 gh로 enqueue→reflect가 같음(`merge-diff.mjs`). 대조 없음: 진짜 원격 저장소와 Actions, Node와 Rust가 같은 순간에 잠금을 겨루는 경우(잠금 파일 모양은 같음) |
| 6 | `setup`·`preflight`·`github-workflows`·`guard` 연결·`agy-guard`·`agy-mcp`·`agy-verify`(`classifyCommand`는 `pi-ask.js`와 두 벌이 되므로 별도 대조 코퍼스) | 설치 → 사전 점검 → 하달 | **옮김**(2026-12-17): `setup`(워크플로 넣기 포함)·`preflight`·`agy-guard`·`agy-mcp`·`agy-verify`·압축 알림. 훅과 설정에 적는 명령(`node "<하네스>/guard.mjs"` …)은 그대로다. **안전장치 연결(2026-12-18, 결정 8-74):** 처음에는 빠져 있었다(훅이 실제 하달에서도 Node로 돌았다). 이제 `guard.mjs`가 `harness/bin`의 하네스 실행 파일에 `guard` 명령으로 판정을 넘긴다(`harness/native.mjs`의 `runNativeGuard`). 실행 파일이 없거나 시작조차 못 하면(실행 파일이 아님·DLL 없음) 지금처럼 Node가 판정하고(결정 8-77 뒤로는 이때도 거부한다), 시작했는데 종료 코드가 0·2가 아니거나 신호로 죽거나 50초를 넘기면 거부한다. 새 환경 변수는 없다(`HARNESS_GUARD_BIN`은 앱이 쓰지 않는 시험·측정용으로만 남음). 호출당 시간은 Node 판 약 73ms, 연결 경로 약 78ms, 실행 파일을 직접 부르면 약 39ms이다(결정 8-74의 측정). 대조: 설치 56번의 만든 폴더 전체와 서로의 폴더 `--refresh --check`(`setup-diff.mjs`), 사전 점검 4,000건과 이 PC의 진짜 도구, 명령 판별 4만 건, `agy` 훅·묻기 581건(`agy-diff.mjs`), 가짜 `agy` 확인 18가지(`agy-verify-diff.mjs`). 대조 없음: 진짜 `agy`, 진짜 GitHub 저장소 만들기, 터미널에서의 워크플로 질문 |
| 7 | 앱 본체(`main.js`·`lib`)를 Rust 껍데기로 | 위 앱 조건 | **옮김, 일부 미완료**(2026-12-17): `rust/src/app/`(판단)와 `rust/shell/`(창·웹뷰·터미널). `app/tower`·`app/renderer` 변경 0. 아래 "7단계 결과". 설치 프로그램·자동 업데이트는 그 뒤에 만듦(아래 "앱 업데이트 경로") |
| 8 | 실제 하달 확인 | 하달 1~3번 | 아래 "실제 하달 결과" |

## 7단계에서 대조하지 않은 것
- 앱 시험 72개는 Node 모듈(`app/lib`)만 돌린다. Rust 쪽 `app/`의 판단(터미널 입력, 링크, 미리보기, 한도 창, 관제탑 흐름, 실행 폴더 읽기)은 무작위 대조(`fuzz-app.mjs`)가 보지만, 실행 파일 호출·설치·규칙 갱신·Gemini·키 저장의 입력 검사는 함수 대조가 없다(스모크와 키 호환 시험이 일부만 지난다). (2026-12-21: 앱 로직의 기대값을 `rust/tests/golden/fn-app.jsonl`에 얼리고 이름 있는 시험을 Rust로 옮겼다. 위의 설치·규칙 갱신·Gemini·키 저장도 이제 Rust 시험이 본다. [대응표](../checks/rust/app-test-port.md))
- 폴더 고르기 창, 로그인 창, 설치의 동의 대화상자는 스모크에서 건너뛴다.
- 설치 처리(`install`, `originRepo`)는 "릴리스 준비"에서 함수 대조를 더했다. 그 위의 동의 대화상자 흐름은 코드를 원본과 나란히 읽었을 뿐 돌려 보지 않았다.
- **실제 입력:** 시험은 개발자 도구 규약으로 넣어 운영체제 초점을 거치지 않는다. 진짜 키보드(한글 조합 포함), 제목 줄 끌기, 위 가장자리 크기 조절, 최대화·창 붙이기는 사람이 배포 폴더의 앱으로 확인해야 한다.

## 7단계 화면 비교 규칙 (재기 전에 정함, 2026-12-17)
- 원본(Electron)과 Rust 껍데기를 같은 스모크 상황에서 새로 찍는다. 화면 안쪽 크기를 같게 맞춘다(`rust/shell/test/smoke.mjs --size`).
- R·G·B 중 하나라도 16 넘게 다른 점을 "다른 점"으로 센다. 장마다 비율과 차이 그림을 남긴다(`rust/shell/test/compare.ps1`).
- 다른 곳은 하나하나 보고 원인을 적는다. 원인이 글의 내용(임시 폴더 이름, 시각)이나 움직이는 그림(불빛·깜빡임·전환)이 아닌 차이(위치, 크기, 색, 글꼴, 빠지거나 더해진 요소)가 하나라도 있으면 실패다.
- 화면 캡처에는 창 단추(최소화·최대화·닫기)가 들어가지 않으므로 창 전체를 따로 찍어 눈으로 확인한다.

## 7단계 결과 (2026-12-17)
- **만들기:** 시험용 `cargo build --release --features testhooks`(`rust/shell`), 배포 폴더 `node scripts/build-shell.mjs`(31MB, 설치 프로그램 아님). 껍데기 시험 전부: `node rust/shell/test/run.mjs`.
- **스모크:** 원본 `app/main.js`의 스모크와 같은 항목을 개발자 도구 규약으로 돌려 51/51 통과(`rust/shell/test/smoke.mjs`). 원본 Electron 스모크는 49개 중 48개 통과, 마지막 캡처의 `UnknownVizError`는 1단계에도 있던 것이다.
- **화면 대조:** 같은 시간에 두 앱을 찍어 9장을 맞댐. 02~06장은 다른 점 0.004~0.012%로, 시계 글자와 흐르는 점선, 그리고 02·02b의 터미널 빈 커서다(원본 스모크는 창을 `showInactive`로 띄워 첫 입력 전까지 터미널이 초점을 받지 않는다. 초점을 받은 Electron 창을 따로 찍어 확인하지는 않았다). 01장 0.71%는 원본 쪽이 터미널과 알림 띠를 그리기 전에 찍힌 것, 07장 0.56%는 흐르는 점선과 막 생기는 워커다. 관제탑 화면 그림에서는 위치·크기·색·글꼴의 차이를 찾지 못했다. **규칙에 더함(그림을 본 뒤):** "찍은 시점에 아직 그려지지 않은 것"도 원인이 글·움직임인 차이와 같이 본다.
- **창 전체 대조(`pair.mjs`):** 두 앱을 같은 실행 폴더·같은 창 크기로 띄워 화면에서 창 안쪽을 읽었다(관제탑, 한도 창, 설정 계정 위·아래, 설치, 진행 6장). 다른 점 0.007~0.029%. 처음에 창 단추가 달랐다(글꼴 기호라 색이 번지고 굵음). 원본처럼 얇은 벡터 선으로 고쳤다(문제 기록 52).
- **창:** 창 단추·설정 화면 겹침·동의 대화상자를 창째 찍어 확인(`window.mjs`). 대화상자는 닫으면 "취소"로 답한다. 배포 폴더의 앱은 시험용 환경 변수를 무시한다(디버깅 포트가 열리지 않음).
- **그 밖:** `window.terrarium` 계약 5개(`bridge.test.mjs`), 저장한 키의 양방향 호환(`keys-compat.mjs`, 가짜 키), statusline 12건 같음(`statusline.mjs`), 앱 로직 무작위 41,073건 같음.
- **대조가 찾은 것:** 처음에 쓴 `portable-pty`는 ConPTY 생성 옵션이 고정돼 있어 터미널 화면과 입력 방식이 원본과 달랐다. 원본(`node-pty`)과 같은 옵션으로 직접 만든다(문제 기록 51).

## 시험 대응표 (2026-12-17, `node scripts/parity/test-map.mjs`)
| 분류 | 파일 | 시험 | Rust 쪽 확인 |
|---|---|---|---|
| 명령 | 7 | 116 | 명령 시험을 Rust `main`으로 다시 돌림(`run-all.mjs`, 함수 분류의 명령 시험까지 609개 통과) |
| 판정 | 9 | 182 | 판정 코퍼스 재생 |
| 함수 | 29 | 589 | 함수 코퍼스 재생과 무작위 대조. **Rust 단위 시험으로 옮기지는 않았다** |
| 남김 | 16 | 112 | 하네스 동작이 아니어서 Node 그대로 |
| 앱 | 9 | 72 | Node `app/lib`만 돌린다. Rust는 "7단계 결과"의 시험 |

따라서 Node 모듈은 아직 지울 수 없다(함수 시험을 대신할 Rust 시험이 없다).

## 앱 업데이트 경로
설치된 0.3.15(Electron)는 `electron-updater`와 `latest.yml`로 업데이트한다. 다음 버전을 Rust 판으로 올리면 그 업데이트로 옮겨 간다.
- **설치 파일:** `node scripts/build-release.mjs`가 같은 `electron-builder`의 `--prepackaged`로 Rust 배포 폴더를 NSIS 설치 파일로 만든다. appId, 제거 정보, 설치 위치, 바로 가기, `latest.yml`·blockmap이 Electron 판과 같다. 설치 훅(`rust/shell/installer.nsh`)은 둘뿐이다: WebView2 런타임이 없으면 옛 판을 지우기 전에 멈추고, 실행 중인 것은 앱 본체만 끝낸다(문제 기록 53).
- **업데이트 확인:** `app/lib/updater.mjs`의 상태 전이와 electron-updater의 태그 고르기를 옮겼다(`rust/src/app/updater.rs`, `rust/shell/src/update.rs`). 설치판에서만 켠다. 받은 파일은 `latest.yml`의 크기·SHA-512가 맞아야 실행한다. 서명이 없는 것은 Electron 판과 같다.
- **데이터:** `%APPDATA%\Terrarium`의 설정·실행 폴더·키를 그대로 읽는다. 화면이 브라우저 저장소에 둔 **열어 둔 실행 폴더 탭 목록(`terrarium.tabs`)은 옮기지 않는다**(한 번 비워진다. 지금 고른 실행 폴더는 남는다).

## 릴리스 준비 (2026-12-18)
커밋 제목의 "8단계"는 이 절이다(위 표의 8은 실제 하달 확인이고 아래 "실제 하달 결과"에 있다).
- **설치·업데이트 연습(`rust/shell/test/upgrade.mjs`, 16항목 통과):** Electron 판을 깔고 켜 둔 채 → 0.3.15 업데이터가 넘기는 인자(`--updated /S --force-run`)로 Rust 판 → 앱 안 [업데이트]로 다음 Rust 판 → 도는 앱 위에 다시 설치. 설치 훅에서 PowerShell을 못 쓰는 길도 강제로 태워 같은 16항목이 통과했다. 설치 폴더에서 도는 작업은 살아남는다. 다른 appId(`TerrariumRehearsal`)를 써서 설치해 둔 앱은 그대로였다. 업데이트 배포처는 이 PC의 임시 서버였다.
- **실제 배포처:** 릴리스 태그·`latest.yml` 읽기와 0.3.15 설치 파일 내려받기·SHA-512 대조가 됐다(`cargo test --features testhooks live_release -- --ignored`).
- **미리보기 버전:** `X.Y.Z-beta.N`도 `latest.yml`로 나온다(파일 확인 스크립트와 업데이터가 읽는 이름).
- **WebView2가 없을 때:** 감지 키를 없는 값으로 바꾼 설치 파일이 안내를 띄우고 종료 코드 2로 끝나며 아무것도 깔지 않았다.
- **고지:** `rust/THIRD_PARTY_LICENSES.txt`(`node scripts/rust-licenses.mjs`). `Cargo.lock`이 바뀌면 `harness/test/rust-licenses.test.mjs`가 잡는다.
- **설치 처리 대조:** `install`·`originRepo` 4,000건을 더해 45,073건 같음(결과와 부른 명령줄).
- **확인하지 않은 것:** 실제 데이터가 있는 0.3.15에서 올라가는 것(연습은 빈 Electron 판), Windows 10, 코드 서명(전과 같이 없음), 한글 입력·창 끌기·크기 조절. 자동 업데이트에는 되돌리기가 없으므로 첫 Rust 판을 미리보기로 낼지는 소유자가 정한다.

## 실제 하달 결과 (2026-12-18)
시험용 빌드(임시 설정 폴더)와 Rust 하네스 실행 파일로, 시험용 비공개 저장소에 하달 1번(승인 한도 3번).
- **지나간 길:** 앱의 사전 점검 → 앱의 설치(연습용 메모 앱) → 코디네이터(Claude Code) → 어드바이저 → 이슈 → 하달 h1 → 워커(claude) → Jev 리뷰어 "허용" → 결과 확인 → 이슈 닫기 → `main` 병합("반영됨"). 하달 h1은 약 3분.
- **Rust로 돈 증거:** 반영 단계의 `push-branch`·`run-reflect`를 `terrarium-harness.exe` 프로세스로 잡았다. 하달 h1의 `run-operator`·`run-worker`는 프로세스를 잡지 않았다(실행 파일이 깔려 있었고 진입 파일이 그것을 부른다).
- **사람 대신 한 것:** 코디네이터가 완료 기준 1~6의 확인 명령을 안전장치 때문에 직접 못 돌려 사용자에게 부탁했다(문제 기록 54). 시험을 맡은 에이전트가 대신 돌려 결과를 알렸고, 이슈에도 그렇게 적혔다.
- **안전장치:** 어드바이저의 명령 연결과 코디네이터의 범위 밖 명령이 실제로 거부됐다.
- **확인하지 않은 것:** 대상 저장소(PR·CI) 길, 조사 하달, 트레인, agy·Pi 워커.

안전장치를 Rust에 연결한 뒤(결정 8-74)의 확인(2026-12-18):
- **한 일:** 훅 입력을 직접 넣는 `harness/operator/e2e/smoke.mjs --dry`(모델·네트워크 호출 없음)를 실행 파일이 있을 때와 없을 때 돌렸다. 사고 시도 12건의 판정이 같다(사유 문장에 든 임시 폴더 이름만 다르다). 도는 동안 프로세스를 표본으로 잡아 `terrarium-harness.exe`가 `guard.mjs`(node)의 자식으로 뜨는 것을 확인했다.
- **하지 못한 것(보류):** 실제 Claude Code 세션이 훅을 부르는 길의 확인. 이 목표는 자리를 비운 채 돌았고, 풀 하달은 사용자가 넣은 Jev 키가 있어야 하는데 키 파일 읽기가 자동 모드에서 거부됐다. 새 폴더에서 Claude Code를 직접 띄워 보는 길도 폴더 신뢰 대화상자(사용자만 수락)에 막혔고, 설정 파일로 우회하지 않았다. 하달 3번 중 1번만 썼고 이 확인에는 쓰지 않았다. 사용자가 새 시험 앱에서 하달을 한 번 돌려 `guard.log`와 프로세스를 보면 닫힌다.

## CI (2026-12-18, 결정 8-76·8-77)
CI에 `rust` 작업을 더했다(`.github/workflows/ci.yml`). 전에는 CI가 Rust를 빌드하지 않았다.
- **무엇을 돌리나:** windows 러너, 툴체인 `1.100.1-x86_64-pc-windows-gnu`(로컬 빌드와 같은 버전·GNU 타깃), 일곱 갈래를 병렬로(2026-12-27에 다섯에서 늘림). `core`(cargo 빌드·`cargo test`(골든 재생 포함)·코퍼스·무작위·guard 파일시스템), `commands-1`·`commands-2`(명령 시험의 반씩), `live`(직접 대조·워커 대조), `shell`(껍데기 빌드·단위 시험·라이선스 재생성 뒤 diff 없음), `harness-fast`·`harness-slow`(실행 파일을 만든 뒤 하네스 시험. 8-77부터. 명령 시험이 돌리는 파일은 2026-12-28부터 뺀다, 문제 기록 103). 대조 스크립트는 `node scripts/parity/run-all.mjs --group <갈래>`다.
- **걸린 시간(러너 속도에 따라 다름):** 가장 긴 갈래가 약 9~13분. 한 줄로 돌리면 19~25분이다.
- **넣지 않은 것:** 화면이 필요한 `rust/shell/test/run.mjs`(흔들림)와 설치·업그레이드 연습(`upgrade.mjs`)은 로컬에서만 돈다.
- **러너와 로컬의 차이:** 러너의 MinGW는 gcc 15.2.0이고 로컬 배포 빌드는 WinLibs 16.2.0이다. 같은 소스·같은 툴체인 버전이지만 컴파일러가 달라 CI 산출물과 배포 산출물이 같다고는 못 한다(문제 기록 58).
- **확인:** 푸시한 커밋에서 네 갈래와 `check`·`harness-unit`이 통과했고, 일부러 실패하는 Rust 시험을 넣은 임시 브랜치에서는 `rust (core)`가 실패했다.

## Node 구현 정리 (2026-12-18, 결정 8-77)
소유자가 "CI에 Rust 빌드를 넣고, 통과하면 Node 구현을 제거한다"를 맡겼다. 파일별 분류·이유·다시 여는 조건은 [node-removal-inventory.md](../checks/rust/node-removal-inventory.md)다.
- **실행 경로는 전부 닫았다.** 진입 파일(`node <하네스>/…mjs`)은 하네스 실행 파일만 부른다. 실행 파일이 없거나 시작하지 못하면 Node로 돌지 않는다: 명령은 종료 코드 127, 안전장치 훅(`guard.mjs`)은 거부(2). `guard.mjs`·`setup.mjs`의 Node 본체와 다른 진입 파일의 Node 실행 본문·폴백을 지웠다.
- **Node 모듈은 `harness/` 밖 `scripts/parity/oracle/`로 옮기고 남는 소비자가 없던 6개와, 시험을 실행 파일 기반으로 옮긴 8개는 지웠다(결정 8-78, 8-79).** 판정·프로토콜·설정·흐름·명령 본문 모듈 26개가 남아 있고 어떤 진입 파일도 실행하지 않으며 설치 파일에도 들어가지 않는다. 남은 이유: 명령 시험이 Node `main`을 Rust 호출로 바꿔 끼워 돌리고, 골든을 만드는 기준이 Node이며, 앱 시험·대조 스크립트·e2e가 불러 쓴다. Electron 앱이 설치 폴더에서 직접 쓰는 5개 파일(`model-exec`·`worker-slots`·`agy-check`·`worker-env`·`kill-tree`)은 `harness/operator/`에 Node 구현 그대로 남는다. `harness/e2e/`·`harness/stubs/*.mjs`는 설치 파일에서 뺐다. 남은 것을 지우려면 그 모듈의 함수 시험을 Rust 시험으로 옮길 수 있어야 한다(옮길 수 없는 것: `stop-operator`·`push-branch`·`run-train`).
- **골든:** 판정 변형 16,565건 전부와 함수 무작위 표본 5,320건을 `rust/tests/golden`에 얼려 `cargo test`가 Node 없이 재생한다(`node scripts/parity/freeze-golden.mjs`). 입력이 임시 파일에 기대는 무작위 대조(설정·흐름·파일·프로세스·사전 점검)는 얼리지 못해 Node 기준으로 계속 돈다.
- **퇴역한 대조 여섯:** 진입 파일·합치기·올리기·트레인·agy 훅·묻기·설치·agy 확인. Node 쪽 진입 파일이 닫혀 비교 대상이 없다. 마지막 통과: `f9fe986`(실행 50302248969), `8ce7303`(실행 50310711437). 대신 윈도우 `harness-fast`·`harness-slow`가 실행 파일을 쓴 시험 전체를 돌린다.
- **시험:** 진입 파일을 띄우는 시험 95개는 ubuntu에서 건너뛰고(`skipNoNative`) 윈도우 갈래에서 돈다(전체 개수는 그대로).

## 원본과 일부러 다르게 한 것

앱 껍데기:
- 창 단추(최소화·최대화·닫기)는 Electron의 `titleBarOverlay` 대신 작은 웹뷰를 위쪽 32px 오른쪽에 겹친다(관제탑 화면에는 아무것도 넣지 않는다).
- 확인 대화상자는 Windows의 작업 대화상자다(단추 글·기본값·취소는 같다).
- 코디네이터의 statusline 명령은 `node statusline.mjs` 대신 앱 실행 파일의 `--statusline`이다. 입력이 `null`이면 원본은 오류로 끝나고 Rust는 기본 줄을 낸다.
- 터미널 링크 검사는 `xn--` 주소를 원본보다 엄하게 거른다(원본이 거르는 것을 여는 일은 없다, 대조함).
- 업데이트 뒤에도 하달된 작업을 살리려고, 설치 파일은 설치 폴더 아래의 모든 프로세스가 아니라 앱 본체만 끝낸다.
- 화면은 WebView2 런타임이 있어야 뜬다(Windows 11에는 들어 있다). Electron 판은 브라우저를 함께 깔았다.
- 하나만 뜨기는 Rust 앱끼리만 본다. Electron 앱과는 서로를 보지 못해 둘이 같은 `%APPDATA%\Terrarium`에서 함께 뜰 수 있다.
- 시험용 통로(`test:*`, 원격 디버깅 포트, `TERRARIUM_*`)는 `--features testhooks`로 빌드한 것에만 있다. 배포 빌드(`scripts/build-shell.mjs`)에는 컴파일되지 않는다.
- `agy-mcp`는 `1e400`처럼 너무 큰 수가 든 요청 줄에는 답하지 않는다(원본은 무한대로 읽는다).

하네스:

- `setup`에서 git이 잡히지 않고 실패하면 원본은 Node의 스택 추적을, Rust는 `Error: Command failed: …`부터 낸다(첫 줄과 종료 코드는 같다).
- `agy-guard`는 더 막는 쪽으로만 다르다(원본이 막는 것은 모두 막는다, `agy-diff.mjs`가 확인): 경로를 글자 그대로와 윈도우가 여는 방식 두 가지로 풀어 둘 다 통과해야 승인하고(문제 기록 48), `package.json.`·`package.json::$DATA`도 의존성을 묻고, 읽지 못하는 입력(짝 없는 대리 문자, 128겹 넘는 중첩)은 막는다.
- `push-branch`·`run-train`에서 gh·git이 예기치 않게 실패한 때의 문구: 원본은 Node의 `Command failed: <명령>` 전문을, Rust는 표준 오류 내용을 싣는다(종료 코드는 같다).
- 워커 자원 학습(`run-worker`)은 러너가 도는 동안에만 잰다. 원본은 명령 전체 구간에서 잰다(한도 학습 값에만 영향).- 모델 출력의 짝 없는 서로게이트 글자는 U+FFFD가 된다(Rust 문자열은 담을 수 없다).
- 멈춤 표시가 있는 세션에는 지시문을 보내지 않고 끝낸다(원본은 보내기 전에 끝나는 것에 기댄다).
- 어드바이저 답은 글자 경계에서 해독한다(원본은 깨질 수 있다, 문제 기록 42).
- Jev의 시간 상한은 응답 본문까지 포함한다(원본은 머리까지만).
- 자리를 받는 중 내 표 파일이 지워지면 다시 쓰고 계속 기다린다(원본은 곧바로 자리를 받는다).

## 1단계 결과 (2026-12-16, 약 40분)
- **도구:** WinLibs MinGW(MSVCRT·POSIX, GCC 16.2.0)를 `%LOCALAPPDATA%\terrarium-rust\mingw`에 풀었다(SHA-256 대조, 관리자 권한·PATH 변경 없음). 문제 40(`dlltool` 없음)은 풀렸다.
- **화면:** `wry 0.50` + `tao 0.32`로 `app/tower`를 **바꾸지 않고** Rust 창(WebView2)에 띄웠다. 터미널(xterm, WebGL)까지 오류 없이 그려졌다. GNU 타깃은 `WebView2Loader.dll`을 정적으로 묶지 못해 실행 파일 옆에 함께 배포해야 한다.
- **터미널 프로세스:** `portable-pty 0.9`(ConPTY)로 한글 출력, 크기 변경, 종료 코드 전달을 확인했다. ConPTY가 시작할 때 보내는 커서 위치 질의(ESC[6n)에 답해야 진행한다.
- **기준 자료:** Electron 앱의 스모크 화면 9장(`app/out/ref-electron`, 커밋하지 않음). 마지막 `09-gemini-limits`는 `UnknownVizError`로 두 번 모두 실패했다. 앱 코드는 beta와 같아 이번 작업 때문이 아니다.
- **계약 기록:** `scripts/shell/record-ipc.cjs`를 `electron -r`로 읽히면 화면에 가는 IPC 결과와 이벤트를 적는다. 스모크 한 번에 310건, 호출 채널 21개, 이벤트 5종. 기록에는 계정 정보가 들어갈 수 있어 저장소에 넣지 않는다.
- **아직 안 본 것:** 자동 업데이트 경로, 설치 파일 만들기, 화면 픽셀 비교(창 크기를 맞춘 뒤).