https://github.com/user-attachments/assets/51b5a980-d97b-46d3-b984-6d4dc0a4acc1

<p align="center"><img src="app/tower/icon.png" width="160" alt="Terrarium 아이콘"></p>

# Terrarium

[English](README.md)

Terrarium은 Claude Code 에이전트를 계층으로 나눠 일을 맡기는 개인용 하네스입니다. 사용자는 코디네이터 한 명과만 대화합니다.

| 역할 | 하는 일 | 실행 |
|---|---|---|
| 코디네이터 | 사용자와 대화하고, 요구를 정리하고, 작업을 이슈로 쪼개 하달하고, 결과를 대조해 보고합니다 | Claude Code 세션(실행 폴더의 `CLAUDE.md`) |
| 어드바이저 | 대상 프로젝트를 읽고 작업 분해 제안문을 씁니다. 조언만 합니다 | 코디네이터의 하위 에이전트 |
| 오퍼레이터 | 이슈를 받아 워커에게 맡기고, 결과를 합치고, 보고서를 씁니다 | 별도 Claude Code 세션 |
| 워커 | 실제 작업을 합니다. 작업마다 워크트리 하나를 씁니다 | claude는 Claude Code, gemini·muse는 Pi. gemini는 [설정으로 `agy`](#3-선택-gemini-워커를-구독-한도로-agy)도 가능 |
| 리뷰어 | 제안문과 보고서를 허용/거부합니다. 이슈마다 워커 모델·유형·난이도도 고릅니다(라우팅) | Jev(TypeSafe System One API). 판단은 Jev, 결정은 스크립트 |

결과는 오퍼레이터 보고서 → 리뷰어 허용/거부 → 코디네이터 완료 기준 대조 → 사용자 보고 순서로 올라옵니다. 사용자가 반영을 결정해야만 대상 프로젝트의 `main`이 바뀝니다. 대상 프로젝트에 GitHub 원격과 하네스 워크플로가 있으면 이슈 PR·하달 PR·CI·머지 트레인은 그 저장소의 GitHub Actions가 하고(하네스는 브랜치를 올리고 결과를 읽기만, 트레인은 승인 뒤에만), 원격이 없으면 지금처럼 로컬 흐름(`run-reflect`)으로 돕니다(결정 8-32, [docs/adr/workflow.md](docs/adr/workflow.md)). 자세한 정의는 [docs/design/00-definition.md](docs/design/00-definition.md)를 봅니다.

## 범위 (v0)

- **프로토콜이 한국어입니다.** 역할 문서, 이슈 양식, 판정 댓글이 한국어이고 스크립트가 그 글자를 읽습니다(`rust/src/port/protocol.rs`).
- **Windows에서 시험했습니다.** 다른 운영체제는 시험하지 않았습니다.
- **필요한 계정:** GitHub(`gh` 로그인, 비공개 지정 저장소), Claude Code 로그인, 워커 모델 1곳 이상(Claude Code 로그인만으로 claude 워커가 됩니다. Gemini API 키 등을 더하면 대체 모델이 생깁니다), TypeSafe Jev 키(`TYPESAFE_API_KEY`).
- 받기 전에 [알려진 한계](docs/known-limitations.md)를 읽으세요. Pi 워커에는 OS 샌드박스가 없고, 같은 `gh` 계정으로 판정을 꾸밀 수 있습니다.

## 이슈 흐름만 필요하다면

앱·훅·스크립트 없이 이슈 흐름 부분만 담은 글 스킬 하나가 Agensi에 있습니다(영문, 지금은 무료): [Code Review & Merge Approval for Coding Agents](https://www.agensi.io/skills/code-review-merge-approval-for-coding-agents). 지시문만으로 되어 있어 코드로 강제하는 것은 없습니다.

## 먼저 필요한 것: 비공개 지정 저장소

이 하네스를 쓰려면 **사용자마다 자기 비공개 GitHub 저장소(지정 저장소)가 하나 필요합니다.** 하네스는 이 저장소 없이 돌지 않습니다.

- **담는 것:** 작업 이슈, 어드바이저 제안문, 리뷰어 판정, 오퍼레이터 결과 보고서, 기록 문서(`records/`).
- **비공개여야 하는 이유:** 지시 원문과 대상 프로젝트의 내용이 그대로 쌓입니다. 공개 저장소면 `setup`, `preflight`, 코디네이터가 멈추고 아무것도 쓰지 않습니다.
- **혼자 씁니다:** 여러 사람이 한 저장소를 같이 쓰지 않습니다.
- **직접 만들 필요가 없습니다:** 설치할 때 `--repo`를 주지 않으면 `<로그인 계정>/harness-issues-<대상 프로젝트 폴더 이름>`을 비공개로 알아서 만들고 이름을 알려 줍니다. 두 번째 프로젝트도 같습니다. 같은 폴더를 다시 설치하면 그 저장소를 다시 쓰고, 이미 공개인 저장소는 바꾸지 않고 멈춥니다.
- **이름을 직접 정하려면:** `--repo <owner/name>`을 줍니다(없는 저장소면 `--create-repo`도 붙입니다). 앱의 설치 화면은 지금은 저장소 이름을 받고, 없으면 만들지 묻습니다.

## 쓰는 방법: 앱 버전과 Claude CLI 버전

하네스를 쓰는 방법은 두 가지입니다. 어느 쪽이든 코디네이터는 실행 폴더에서 도는 같은 대화형 Claude Code 세션입니다. 같은 규칙(`CLAUDE.md`)과 같은 훅을 쓰므로 하는 일은 같습니다. 다른 것은 창과 준비 과정뿐입니다.

| | 앱 버전 | Claude CLI 버전 |
|---|---|---|
| 코디네이터와 대화하는 곳 | 앱 관제탑 화면 가운데의 코디네이터 창 | 터미널에 직접 띄운 `claude` |
| 사전 점검, 실행 폴더 설치 | 관제탑 오른쪽 위 톱니 → [설정 열기]의 화면에서 누름 | `preflight.mjs`, `setup.mjs`를 직접 실행 |
| API 키(`TYPESAFE_API_KEY`, `GEMINI_API_KEY`) | 앱이 이 컴퓨터의 암호화 저장소에 두고 코디네이터에 환경 변수로 넘김 | 저장소 루트의 `.env` |
| 진행 확인 | [설정]의 진행 탭(이슈·하달·판정, 읽기 전용) | GitHub 이슈와 실행 폴더의 기록 파일 |
| 맞는 경우 | 터미널 없이 설치해서 쓸 때 | 하네스를 고치거나 시험할 때, 앱을 설치하지 않을 때 |

두 버전 모두 Node 22 이상, git, [GitHub CLI](https://cli.github.com/)(`gh auth login`), [Claude Code](https://claude.com/claude-code) 2.1.295 이상(로그인)이 있어야 합니다. gemini나 muse 워커를 쓰려면 Pi(`npm install -g @earendil-works/pi-coding-agent`, muse 워커는 `pi auth login meta`)도 설치합니다. 지정 저장소는 비공개여야 합니다.

같은 실행 폴더를 두 버전에서 번갈아 열 수 있습니다. 터미널에서 만든 실행 폴더는 관제탑 왼쪽 위 실행 폴더 단추의 **다른 폴더 열기…**(또는 설정 창 위쪽의 **열기…**)로 고르면 됩니다. 다만 한 실행 폴더에 코디네이터를 둘 띄우지는 마세요. 앱과 터미널에서 동시에 열면 하달이 겹칩니다.

### 1. 앱 버전

`app/`에 Windows 데스크톱 앱이 있습니다(ADR 0010, 0011, 0013). 본창은 관제탑 화면(`app/tower/`)입니다. 가운데 코디네이터 창 안에 진짜 Claude Code 코디네이터 터미널이 뜨고, 코디네이터가 실제로 부른 세션만 그 둘레에 창으로 뜹니다: 어드바이저는 오른쪽, 하달 한 번이 오퍼레이터 창 하나(그 팀 이름), 그 하달에서 워커를 부른 이슈가 그 아래 워커 창입니다. 하달하지 않은 팀이나 하달에 없는 이슈는 뜨지 않습니다. 화면은 실행 폴더의 기록(`guard.log`, `advice-log.jsonl`, `handoffs/`)을 읽기만 합니다(`rust/src/app/flow.rs`, 이벤트 모양은 [docs/app-screen.md](docs/app-screen.md)). 배경을 끌면 화면이 움직이고, 휠로 확대·축소, 오퍼레이터 창을 두 번 누르면 그 하달의 워커와 모델이 보입니다. 위쪽 칸의 사용량은 코디네이터의 statusline에서 읽은 값입니다(Claude Pro·Max 구독에서, 첫 응답 뒤에 보임). 사용량 단추를 누르면 계정별 한도 창이 열립니다: Claude(5시간·주간·컨텍스트)와 GitHub(API 남은 횟수)는 막대로, Antigravity·Jev는 연결 상태만 보입니다(Pi는 한도도 연결 상태도 알려 주지 않아 이 창에 넣지 않았습니다)(제공사가 남은 한도를 알려 주지 않음. `agy`를 켠 실행 폴더의 Antigravity는 5시간·주간 한도 막대를 보입니다). 왼쪽 위·오른쪽 위 칸은 끌어 옮길 수 있고, 창 크기나 해상도가 바뀌어도 화면 안에 남습니다. 오퍼레이터 창 이름은 맡은 팀입니다(`개발 Operator`, `디자인 Operator`, `테스터 Operator`, `기획 Operator`, `보안 Operator`). 일이 끝난 세션(조언이 통과한 어드바이저, 끝난 워커, 하달이 끝난 오퍼레이터)은 ✓를 잠깐 보인 뒤 사라지고, 다시 부르면 새로 뜹니다. 오류로 끝난 세션은 남습니다. 새 지시를 보내도 화면을 처음부터 다시 그리지 않고 남은 창에 새 세션만 더합니다. JEV 표시는 Jev가 판정하는 동안 켜집니다(어드바이저 쪽은 조언 판정, 오퍼레이터 쪽은 리뷰어 판정과 워커 모델 고르기). 세션이 도는 중에 창을 닫으면 "진행중인 세션이 있습니다." 경고와 [확인]·[돌아가기]가 뜹니다(이미 하달된 오퍼레이터·워커는 앱을 닫아도 따로 돌며 끝까지 갑니다).

```bash
cd app
npm install          # 앱 의존성(화면이 쓰는 것, 설치 파일을 만드는 electron-builder)
npm test             # 앱 논리 시험
cd ..
node scripts/build-shell.mjs        # 앱을 rust/shell/dist/Terrarium에 만든다(cargo 필요)
./rust/shell/dist/Terrarium/Terrarium.exe   # 실행
node rust/shell/test/run.mjs        # 진짜 창을 띄우는 앱 시험
node scripts/build-release.mjs      # Windows 설치 파일: rust/shell/dist/release
```

정식 릴리스 0.3.15까지는 Electron 판이었습니다. 그 코드는 `v0.3.15` 태그에 있습니다.

**화면 미리보기 `/tpreview`:** 일이 돌아갈 때 화면이 어떤 모습인지 미리 볼 수 있습니다. 코디네이터 터미널에 `/tpreview`를 치고 Enter를 누르면 1분 동안 가짜 세션으로 보여 주고, 화면 위쪽에 무엇을 보고 있는지 설명이 뜹니다. 실제 작업은 하지 않습니다. 어드바이저 3명과 다섯 팀 오퍼레이터가 모두 뜨고, 워커는 0.8초마다 한 명씩 늘어(n번째 팀 아래 n명, 모두 15명, 약 15초 안에 다 뜸), JEV 표시가 6초마다 어드바이저 쪽과 오퍼레이터 쪽을 번갈아 켭니다. 1분이 지나면 모두 사라지고 미리보기 전 화면으로 돌아갑니다. 그 줄은 코디네이터에 보내지 않고, 모델·GitHub를 부르지 않으며, 실행 폴더에 아무것도 쓰지 않습니다. 코디네이터가 떠 있지 않을 때도 됩니다. 자세한 것은 [docs/app-screen.md](docs/app-screen.md)의 "화면 미리보기 `/tpreview`"를 보세요.

처음 쓸 때 순서:

프로젝트가 여럿이면 왼쪽 위 **[모든 프로젝트]**에서 한눈에 봅니다. 카드를 누르면 그 프로젝트의 오퍼레이터, 워커, 이슈가 펼쳐지고, **[코디네이터 화면 열기]**를 눌러야 그 프로젝트로 바뀝니다.

관제탑 오른쪽 위 톱니를 누르고 **[설정 열기]**를 누르면 본창이 설정 화면으로 바뀝니다. 실행 폴더 선택, API 키, 지정 저장소는 오른쪽 위 **[저장]**을 누르고 "저장하기"를 골라야 적용되고, 저장하면 관제탑으로 돌아옵니다. **[앱으로 돌아가기]**, ✕, Esc는 저장하지 않고 돌아옵니다.

1. **[설정]의 계정 탭**: **[로그인]**으로 Claude Code, GitHub, Antigravity, Meta에 로그인합니다(쓰는 것만). 로그인 창이 닫히면 "연결됨"으로 바뀝니다. Pi가 필요한데 없으면 앱이 설치합니다(Node.js가 있어야 합니다). API 키를 넣고 **사전 점검**을 누릅니다. 저장소는 고른 실행 폴더나 프로젝트 폴더에서 스스로 찾고, 무엇으로 인식했는지 결과 맨 위에 보입니다. 입력란은 따로 확인할 이름이 있을 때만 적습니다. 점검을 통과해야 코디네이터 터미널이 뜹니다. 앱을 업데이트한 뒤에는 코디네이터를 처음 띄울 때 점검을 자동으로 다시 하고, 실패하면 실패 항목을 보여 줍니다. Gemini를 구독 한도로 쓰려면 [3번](#3-선택-gemini-워커를-구독-한도로-agy)을 봅니다. **동시 워커 수**는 **에이전트** 탭에 있습니다. 기본은 **자동**입니다: 처음에는 보수적으로(동시에 최대 2개) 시작하고, 앱으로 개발하는 동안 워커 1개가 이 컴퓨터의 메모리와 CPU를 얼마나 쓰는지 재서 한도를 맞춰 갑니다(최대 6개). 1~6개로 직접 정할 수도 있고 고르는 즉시 적용됩니다. 한도에 닿으면 새 워커는 실패하지 않고 자리가 날 때까지 기다립니다. 측정값은 컴퓨터 전체의 변화로 어림한 것이라(다른 프로그램도 섞입니다), 정확히 바꾸고 싶으면 직접 정하세요.
2. **왼쪽 위 [+](새 프로젝트 만들기) 또는 [설정]의 설치 탭**: 실행 폴더 이름과 대상 프로젝트 폴더(비우면 시험용 메모 프로그램)를 넣고 **생성**(설치 탭은 **설치**)을 누릅니다. 폴더가 git 저장소가 아니거나 `main` 브랜치가 없으면 앱이 만들고, 폴더의 파일은 바꾸지 않습니다. 지정 저장소를 비우면 이 프로젝트의 비공개 저장소 `<내 계정>/harness-issues-<프로젝트 이름>`을 알아서 만듭니다. 직접 적은 저장소가 없으면 비공개로 만들지 묻습니다(1번 점검이 저장소가 없어 실패했다면, 만든 뒤 사전 점검을 다시 누릅니다).
3. 본창 가운데 **코디네이터 창**: 터미널이 뜨면 코디네이터에게 바로 말합니다. 처음에는 폴더 신뢰 질문이 나옵니다. **기본 선택이 "No"라서 Enter만 누르면 No가 됩니다. 아래 화살표로 "Yes, I trust this folder"를 고른 뒤 Enter를 누르세요.** No면 허용 목록이 적용되지 않고, 하네스 훅도 돌지 않을 수 있습니다.
   - Esc로 턴을 끊고, `/compact` 같은 Claude Code 명령을 그대로 씁니다. 하달이 도는 중에 Esc를 눌러도 하달은 계속 돌고, 다음 턴에 코디네이터가 이어서 기다립니다. 하달을 멈추려면 Esc가 아니라 코디네이터에게 멈춰 달라고 말합니다(`stop-operator`).
   - 코디네이터가 끝나면 터미널에서 Enter를 누르면 이어서 다시 열리고, N을 누르면 새 대화가 열립니다.
   - 앱을 다시 켜면 그 실행 폴더의 앞 대화가 이어서 열립니다.

설치 파일은 [GitHub 릴리스](https://github.com/WooCH16/Terrarium_/releases)에서 최신 `Terrarium-Setup-<버전>.exe`를 받습니다. 설치 파일은 코드 서명이 없습니다(소유자 결정 8-13). 처음 실행할 때 Windows가 "Windows의 PC 보호" 경고를 띄우면 **추가 정보 → 실행**을 누릅니다.

업데이트(0.2.0-beta.4부터 설치판): 앱을 켜고 10초 뒤, 그리고 1시간마다 GitHub 릴리스에서 새 버전을 확인합니다. 새 버전이 있으면 관제탑 위쪽에 알리기만 하고, 받지도 깔지도 않습니다. **[업데이트]**를 한 번 누르면 받아서 자동으로 깔고 다시 켭니다. **[나중에]**를 누르면 알림만 숨기고, 앱을 닫아도 몰래 깔리지 않습니다. 다시 설치할 필요가 없고, 설정(`%APPDATA%\Terrarium`)은 그대로 남습니다. 세션이 도는 중에 [업데이트]를 누르면 창 닫기와 같은 "진행중인 세션이 있습니다." 경고가 뜹니다. 하네스 스크립트(훅·실행 스크립트)는 실행 폴더가 앱 설치 폴더의 것(`resources/harness`)을 가리키므로 앱과 함께 바뀝니다. 실행 폴더에 복사된 규칙·에이전트·설정(`CLAUDE.md`, `.claude/`)은 바뀌지 않으니, 0.3.1부터는 규칙이 지금 앱과 다르면 관제탑 위쪽에 알림이 뜨고, **[적용]**을 누르면 옛 파일을 실행 폴더의 `.harness-backup/`에 남긴 뒤 갱신하고 코디네이터를 다시 띄웁니다(터미널에서 만든, 다른 하네스 폴더를 쓰는 실행 폴더에는 알리지 않습니다). 직접 하려면 `node <앱 설치 폴더>/resources/harness/setup.mjs --run <실행 폴더> --refresh`를 실행합니다. 0.2.0-beta.3 이하에는 이 기능이 없어서 beta.4는 한 번 직접 설치해야 합니다.

오류 기록: 앱에서 난 오류는 이 컴퓨터의 `%APPDATA%\Terrarium\reports`에 남고, **설정 → 오류 기록**에서 보고 지울 수 있습니다. 개발자에게 보내기는 처음에 꺼져 있습니다. 켜면 버전과 오류가 난 파일·줄 같은 [정해 둔 칸](docs/code-signing-policy.ko.md#개인정보)만 Sentry로 보냅니다.

### 2. Claude CLI 버전

터미널에서 스크립트를 직접 실행하고, 실행 폴더에서 `claude`를 띄워 코디네이터와 대화합니다.

```bash
# 1. 키: 저장소 루트의 .env에 넣습니다(git에 올라가지 않음)
#    TYPESAFE_API_KEY=...      (필수, 리뷰어·라우팅)
#    GEMINI_API_KEY=...        (gemini 워커를 쓸 때)

# 2. 사전 점검 (지정 저장소는 3번에서 알아서 만듭니다)
#    하네스 명령은 Rust 실행 파일이 돌립니다. 방금 받은 저장소에서는 먼저 만드세요(cargo 필요):
#      node scripts/build-native.mjs
#    harness/bin/terrarium-harness.exe가 없으면 명령은 종료 코드 127로 끝나고 안전장치 훅은 모든 도구 호출을 거부합니다.
node harness/preflight.mjs

# 3. 실행 폴더 설치 (대상 프로젝트를 주지 않으면 시험용 메모 프로그램)
node harness/setup.mjs --run C:/Users/<you>/my-run --project C:/path/to/your/git/project
#    지정 저장소 이름을 직접 정하려면 --repo <owner/name> [--create-repo]

# 4. 실행: 실행 폴더에서 코디네이터를 띄웁니다(앱이 띄우는 것과 같은 설정)
cd C:/Users/<you>/my-run
claude --setting-sources project,local --allowedTools "Bash Write Edit Read Glob Grep Agent TodoWrite Skill CronCreate CronList CronDelete"
#    이어서 하려면 같은 명령에 --continue 또는 --resume <세션 id>를 붙입니다

# 5. 확인 (실행이 끝난 뒤)
node harness/e2e/verify.mjs --run C:/Users/<you>/my-run --since <시작 시각 ISO>
```

`--project`는 대상 저장소를 실행 폴더 안으로 복제하고 `origin`을 끊어, 하네스가 원래 저장소에 쓰지 않게 합니다. 대상 프로젝트마다 지정 저장소를 따로 만드세요. 자세한 설명(신뢰 질문, Muse 공개 제한, 시험)은 [harness/README.ko.md](harness/README.ko.md)에 있습니다.

### 선택: 쓸 모델 고르기

설정 → 모델에 코디네이터, 오퍼레이터, 워커 탭이 있습니다. 회사를 펼쳐 쓸 모델을 체크하고 [저장]을 누릅니다. 고른 실행 폴더에만 적용됩니다.

- 연결되지 않은 회사는 "비활성화"와 이유가 보입니다. 그래도 펼쳐서 모델을 미리 골라 둘 수 있습니다. 연결한 뒤부터 쓰이고, 그전에는 체크해 둔 다른 회사가 대신합니다. OpenCode에는 검색창이 있습니다. 코디네이터와 오퍼레이터는 Claude, Antigravity, Meta, OpenCode에서 고릅니다(연결한 뒤에만. Antigravity는 [3번](#3-선택-gemini-워커를-구독-한도로-agy)대로 `agy`를 켜고 확인한 실행 폴더에서, [ADR 0025](docs/adr/0025-coordinator-on-agy.md), [ADR 0026](docs/adr/0026-operator-on-agy.md)). Antigravity 오퍼레이터는 이 PC에서만 돕니다. Claude가 아닌 모델은 Pi나 `agy`로 돌고, 막는 규칙은 같습니다. 조사 하달과 이슈 loop는 Claude만 됩니다([ADR 0023](docs/adr/0023-operator-on-other-models.md), [ADR 0024](docs/adr/0024-coordinator-on-other-models.md)). 앱 없이 쓸 때는 실행 폴더에서 `<하네스>/bin/terrarium-harness.exe pi-coordinator`(Antigravity면 `agy-coordinator`)를 부릅니다.
- 워커는 회사마다 두 개까지 고릅니다. 하나면 모든 일을 하고, 둘이면 쉬운 일과 어려운 일로 나눕니다. 체크하지 않은 회사는 쓰지 않습니다. 이슈를 어느 회사에 맡길지는 전처럼 Jev가 정합니다.
- 하달이 도는 동안에는 저장되지 않습니다. 아무것도 고르지 않으면 전과 같습니다([ADR 0017](docs/adr/0017-models-per-role.md)).

### 3. 선택: Gemini 워커를 구독 한도로 (`agy`)

기본은 Pi와 `GEMINI_API_KEY`입니다. 원하면 실행 폴더마다 [Antigravity CLI](https://antigravity.google/docs/cli/reference/)(`agy`)로 바꿔 Antigravity 구독 한도를 씁니다(ADR 0014).

1. **설치와 로그인:** `agy`를 설치하고, 앱은 설정 → 계정의 Antigravity [로그인]으로, 터미널에서는 `agy login`으로 로그인합니다.
2. **켜기와 확인(앱):** 설정 → 에이전트의 `Antigravity CLI`를 펼쳐 `agy`를 고르고 [저장]한 뒤, 설정을 다시 열어 **[agy 확인하기]**를 누릅니다. `agy`를 2번 부릅니다(구독 한도를 씁니다).
3. **켜기와 확인(CLI):** 실행 폴더의 `operator.local.json`에 `{"runners":{"gemini":{"cli":"agy"}}}`를 적고(있는 값은 남깁니다) `node harness/agy-verify.mjs --run <실행 폴더>`, 이어서 `node harness/preflight.mjs --run <실행 폴더>`를 돌립니다.

`agy`가 스스로 업데이트하거나 앱 업데이트로 확인 항목이 바뀌면, 다시 확인할 때까지 다른 모델이 대신합니다. 대상 저장소에 `.agents/` 같은 `agy` 설정 폴더가 있어도 그렇습니다.

**남는 한계** (자세히는 [ADR 0014](docs/adr/0014-gemini-worker-agy.md))

- 보호는 `agy`의 샌드박스에 기댑니다. 문서상 Windows 11 24H2 이상(2026년 8월 업데이트 이후)에서만 됩니다. 확인은 `agy` 1.5.24, PC 한 대에서만 했습니다(1.5.25에서는 확인 명령과 워커 1번만 돌렸습니다).
- Pi 워커와 달리 대상 저장소의 `AGENTS.md`, `GEMINI.md`를 읽습니다.
- `agy` 1.5.25는 안전장치 훅이 고장 나면 도구를 통과시킵니다. 명령은 훅이 승인해야만 실행되게 막았지만, 그때도 작업 폴더 안 파일 쓰기, 웹 검색, 하위 에이전트는 막지 못합니다([T9](docs/checks/T9-agy-hook-failure.md)).
- 워커의 셸이 읽을 수 있는 파일 범위와, 허용하지 않은 네트워크가 막히는지는 확인하지 않았습니다. 믿지 않는 저장소에는 쓰지 마세요.
- 같은 하달의 다른 이슈 브랜치는 워커가 쓸 수 있습니다. `%TEMP%` 안에도 쓸 수 있습니다.
- 설치한 앱의 실행 폴더에서 실제 `agy`로 [agy 확인하기]를 눌러 보지는 않았습니다.

## 폴더

| 경로 | 내용 |
|---|---|
| `harness/` | 하네스 코드와 역할 문서(기준). 역할마다 `harness/<역할>/AGENT.md`(코디네이터, 어드바이저, 오퍼레이터, 워커, 리뷰어)가 있고 설계는 `docs/design/<역할>.md`입니다. 코디네이터 문서는 실행 폴더의 `CLAUDE.md`가 됩니다 |
| `app/` | 데스크톱 앱의 화면: 관제탑은 `app/tower/`, 설정 화면은 `app/renderer/`. 앱 껍데기는 `rust/shell/` |
| `rust/` | 앱 껍데기(`rust/shell/`)와 하네스 실행 파일(Rust) |
| `docs/` | 설계(`design/`), 결정(`adr/`), 계획(`plans/`), 확인과 실행 기록(`checks/`), 릴리스 노트(`releases/`). 목록은 [docs/README.md](docs/README.md) |
| `scripts/` | 시험 실행(`test.mjs`), CI 검사(`check.js`) |

## 시험

```bash
node scripts/test.mjs --fast   # 빠른 시험
node scripts/test.mjs          # 전체(10분 넘게 걸림)
node scripts/check.js          # CI 검사
```

## 기여와 보안

- 이슈·PR 보내는 방법: [CONTRIBUTING.ko.md](CONTRIBUTING.ko.md)
- 보안 문제는 공개 이슈 대신 비공개로: [SECURITY.ko.md](SECURITY.ko.md)
- 행동 강령: [CODE_OF_CONDUCT.ko.md](CODE_OF_CONDUCT.ko.md)
- 변경 기록: [CHANGELOG.md](CHANGELOG.md)

## 코드 서명 정책 (Code signing policy)

아직 릴리스에 서명하지 않습니다. 앞으로 어떻게 서명하고 누가 승인하는지, 개인정보를 어떻게 다루는지는 [코드 서명 정책](docs/code-signing-policy.ko.md)에 있습니다.

## 라이선스

[MIT](LICENSE). 하네스에는 각자의 라이선스(MIT, CC-BY-4.0)를 따르는 외부 에이전트 스킬 몇 개도 들어 있습니다. [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)를 보세요.

## 문서

전체 목록은 [docs/README.md](docs/README.md)에 있습니다. 어떤 문서가 지금 기준이고 어떤 것이 지난 기록인지도 거기에 적혀 있습니다.

| 찾는 것 | 문서 |
|---|---|
| 알려진 한계 | [docs/known-limitations.md](docs/known-limitations.md) |
| 정의와 역할별 설계 | [docs/design/](docs/design/): [정의](docs/design/00-definition.md), [전체 설계](docs/design/01-overview.md), [코디네이터](docs/design/coordinator.md), [어드바이저](docs/design/advisor.md), [오퍼레이터](docs/design/operator.md), [워커](docs/design/worker.md), [리뷰어](docs/design/reviewer.md) |
| 관제탑 화면 | [docs/app-screen.md](docs/app-screen.md) |
| 결정과 그 까닭 | [ADR 색인](docs/adr/README.md), [소유자 결정](docs/checks/owner-decisions.md) |
| 계획과 진행 상태 | [docs/plans/](docs/plans/) |
| 생긴 문제와 해결 | [docs/checks/problem-log.md](docs/checks/problem-log.md) |
| 시험·실행 기록 | [docs/checks/](docs/checks/), Rust 이식 기록은 [docs/checks/rust/](docs/checks/rust/) |
| 버전별 변경 | [CHANGELOG.md](CHANGELOG.md), [docs/releases/](docs/releases/) |
| 하네스 사용법 | [harness/README.ko.md](harness/README.ko.md) |
| 에이전트가 따르는 규칙 | [AGENT.md](AGENT.md)(이 저장소에서 일할 때. `CLAUDE.md`와 `AGENTS.md`는 이 파일을 가리키기만 합니다), `harness/<역할>/AGENT.md`(하네스의 각 역할) |
