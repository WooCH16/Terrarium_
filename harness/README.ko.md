# 하네스 첫 버전

[English](README.md)

`docs/design/01-overview.md`, ADR 0001(결정 3·4·5), ADR 0002(결정 A·B, 결정 B의 리뷰어 실행 방식은 ADR 0004로 대체됨), ADR 0003(`docs/adr/0003-operator-harness.md`, 되살린 본문. 설계는 `docs/design/operator.md`), ADR 0004(결정 A·B·C)를 따르는 코디네이터 하네스입니다. 이 폴더의 문서가 기준입니다.

## 구성

| 파일 | 하는 일 |
|---|---|
| `coordinator/AGENT.md` | 코디네이터 규칙. 실행 폴더의 `CLAUDE.md`가 됩니다(설계: `docs/design/coordinator.md`) |
| `advisor/AGENT.md` | 어드바이저 정의. 실행 폴더의 `.claude/agents/advisor.md`가 됩니다(설계: `docs/design/advisor.md`) |
| `worker/AGENT.md` | 워커 규칙. `run-worker.mjs`가 워커 입력 맨 앞에 붙입니다(설계: `docs/design/worker.md`) |
| `reviewer/AGENT.md` | 리뷰어(Jev) 규칙과 판정 질문. `run-reviewer`(`rust/src/port/cmd/run_reviewer.rs`)가 질문 절을 읽습니다(설계: `docs/design/reviewer.md`) |
| `advisor/AGENT.md`(`.claude/agents/advisor.md`로 설치) | 하위 에이전트: advisor 하나. ADR 0004 결정 B에 따라 리뷰어는 하위 에이전트가 아니라 별도 실행(`run-reviewer`)이고, 코디네이터는 리뷰어를 하위 에이전트로 부르지 못합니다(훅이 막음). 쓰이지 않던 v1 리뷰어 정의(`reviewer.md`)는 지웠습니다(소유자 결정 5-1). 워커는 하위 에이전트가 아니라 `run-worker`가 띄우는 별도 실행입니다 |
| `operator/AGENT.md`, `operator/skills/operator-{work,research,reflect}/SKILL.md` | 오퍼레이터 세션의 규칙과 모드별 절차(스킬). 오퍼레이터는 하위 에이전트가 아니라 `run-operator`·`run-research`로 시작하는 독립 세션입니다. `rust/src/port/launch.rs`가 AGENT.md 뒤에 그 모드의 스킬 본문을 붙입니다. `operator-reflect`는 `run-reflect`가 코드로 하는 일을 적은 것입니다 |
| `<역할>/skills/<역할>-<일>/SKILL.md` | 역할마다 하는 일의 순서(스킬). AGENT.md는 규칙 원문으로 그대로 두고, 스킬은 순서와 확인할 점을 적으며 AGENT.md 절을 `규칙: "<제목>"`으로 가리킵니다(`test/skills.test.mjs`가 그 제목이 있는지 봅니다). 받는 방법은 역할마다 다릅니다: 코디네이터 스킬은 `setup`이 실행 폴더 `.claude/skills/`에 설치해 Skill 도구로 부르고, 어드바이저 스킬은 같은 곳에 설치해 하위 에이전트 정의의 `skills:` 칸으로 시작할 때 미리 주입합니다(어드바이저에게 Skill 도구는 없음). 오퍼레이터·워커 스킬은 지침 글에 붙습니다(워커는 Claude Code가 아닐 수 있음). 리뷰어 스킬은 코드가 도는 순서를 적은 문서이고 주입되지 않습니다. 훅은 코디네이터가 다른 역할의 스킬을 부르지 못하게 막습니다 |
| `operator/*.mjs` | 오퍼레이터 스크립트(시작, 워커, 리뷰어, 합치기, 반영, 중단). 설정은 `operator/operator.config.json` |
| `operator/push-branch.mjs`, `operator/run-train.mjs`, `rust/src/port/github_flow.rs`, `github/workflows/*.yml` | PR·CI·머지 트레인(결정 8-32). 코디네이터가 허용 뒤 `push-branch --branch <h<N>/issue-<번호>\|integration/h<N>>`로 대상 저장소에 올리고 Actions의 PR·CI 결과를 읽으며, 사용자 승인 뒤 `run-train --handoffs h<N>,...`로 트레인 워크플로를 시작한다. 워크플로 틀은 `setup --target-repo <owner/name> --add-workflows`가 대상 저장소에 PR 하나로 넣는다(`main`에는 쓰지 않음). 대상 원격이 없으면 로컬 흐름(`run-reflect`) |
| `operator/run-reviewer.mjs` | 리뷰어 판정. 리뷰어는 Jev(TypeSafe System One, HTTP API)다(ADR 0008). 코디네이터가 `--issue <번호>`로 결과 보고서를, 어드바이저가 `--advice <실행 폴더>/reviewer-inbox/<파일> --advice-id <id>`로 제안문을 판정받는다. 스크립트가 양식·해시·근거 파일을 먼저 보고, 완료 기준마다 Jev에 묻고(Noul), 모두 0.7 이상일 때만 허용한다(애매하면 거부). 판정 댓글(`## 리뷰어 판정: 허용`, `허용된 커밋:`)과 조언 실행 기록(`advice-log.jsonl`, `handoffs/advice-<해시 8자리>.md`, 같은 id 2번 거부면 종료 코드 7)은 예전 형식 그대로다. 종료 코드는 스크립트 머리말(0 판정, 2 입력 오류·키 없음, 4 제안문 바뀜, 5 게시·기록 실패, 6 Jev 호출 실패, 7 조언 2회 거부) |
| `operator/route-issue.mjs`, `rust/src/port/jev.rs`, `rust/src/port/jev_review.rs` | 라우팅과 Jev 호출(ADR 0008). `route-issue.mjs --draft <이름>`은 `.drafts/`의 이슈 초안을 보고 Jev가 워커 모델과 유형을 고른다(보기 설명은 `operator.config.json`의 `jev.routing`). 키는 `TYPESAFE_API_KEY`(환경 변수 또는 실행 폴더·하네스 저장소의 `.env`) |
| `rust/src/port/worker_slots.rs` | 동시 워커 한도. `run-worker`가 시작 전에 자리를 받고, 한도에 닿으면 실패하지 않고 먼저 온 순서로 기다립니다. 한도는 기본 `auto`(처음 2개 이하, 이후 최근 실행에서 학습한 워커 1개당 메모리·CPU의 중앙값으로 1~6)이거나 실행 폴더 `worker-limit.json`의 고정값 1~6입니다. 자리는 `worker-slots/`, 학습값은 `worker-resources.json`(둘 다 실행 폴더, 추적하지 않음) |
| `operator/run-worker.mjs` | 워커 실행(ADR 0004 결정 A). 모델 값(`claude`, `gemini`, `muse`, `opencode`)별 실행 경로는 `operator.config.json`의 `runners`가 정합니다. 기본 설정에서 claude는 Claude Code(`claude -p`, 계정 로그인)로(ADR 0015), gemini와 muse는 Pi로 띄웁니다(ADR 0009): gemini는 `GEMINI_API_KEY`(환경 변수 또는 `.env`, `runners.gemini.secretEnv`), muse는 Pi 그대로, opencode는 Pi에 `OPENCODE_API_KEY`(OpenCode Go 구독의 API 키, `runners.opencode.secretEnv`)를 넘깁니다. 기본 설정에서 opencode는 Jev 라우팅이 고르지 않아 이슈의 `워커 모델` 줄에 적은 때만 씁니다. 설정의 워커 모델에서 opencode를 켜면 Jev가 고를 수 있습니다(ADR 0017). claude 워커에는 하네스 훅이 걸려 명령이 `node --test`, `npm test`, `npm run test`, `python -m unittest`, `python -m pytest`(옵션 일부), git 일부로 좁고, Claude Code의 어드바이저 도구는 끕니다. Pi 워커도 확장(`worker/pi-ask.js`)이 도구 호출마다 같은 가드를 부르고, 읽기도 작업 폴더 안만 됩니다(ADR 0016). OS 샌드박스는 없어 시험이 돌리는 코드는 사후 검사·합치기 시험·Jev 리뷰어가 봅니다. Pi에 저장된 예전 키는 `.env`보다 먼저 쓰이므로 키를 바꿀 때는 `pi auth logout <제공사>`로 지웁니다. gemini는 실행 폴더 설정으로 `agy`를 고를 수 있습니다(ADR 0014): 가짜 홈(`rust/src/port/agy.rs`)의 훅(`worker/agy-guard.mjs`)·묻기 서버(`worker/agy-mcp.mjs`)와 `agy` 샌드박스를 걸고, `agy-verify.mjs`로 확인한 버전만 씁니다 |
| `guard.mjs`, `rust/src/guard.rs`, `rust/src/policy.rs` | PreToolUse 훅. 코디네이터(`agent_type` 없음)에 허용 목록을 적용하고, 모든 역할에 비밀값·하네스 파일 보호를 적용합니다. advisor는 읽기, `reviewer-inbox/` 안 쓰기, 조언 판정 명령 하나만 됩니다(ADR 0006). 오류가 나면 막습니다 |
| `preflight.mjs` | 사전 점검. 설치·실행에 필요한 도구, 워커 모델(1곳 이상), Jev 키를 확인합니다. `--target-repo`면 대상 저장소의 워크플로와 Actions의 PR 만들기 설정을 읽어 경고로 안내합니다(결정 8-32) |
| `setup.mjs` | 실행 폴더를 만듭니다. 지정 저장소가 `PRIVATE`가 아니면 아무것도 쓰지 않고 종료 코드 2로 끝납니다. `--repo`가 없으면 `<로그인 계정>/harness-issues-<대상 프로젝트 이름>`을 비공개로 만듭니다(같은 폴더면 다시 쓰고 이름만 같으면 `-2`, 결정 8-46). `--repo`로 이름을 준 저장소는 `--create-repo`가 있을 때만 만듭니다(결정 8-28). 공개 저장소는 바꾸지 않습니다. `--advisor-stub`은 advisor 자리에 어드바이저 대역을 설치합니다. 리뷰어 전용 폴더 `reviewer-inbox/`도 만듭니다(`--refresh`로도 생깁니다) |
| `coordinator.config.json` | 코디네이터가 쓰는 수치(overview 8절의 시작값)와 워커 모델 허용 값(`claude`, `gemini`, `muse`, `opencode`). 오퍼레이터가 쓰는 값은 `operator/operator.config.json`에 있습니다 |
| `stubs/` | 시험용 대역: 오퍼레이터 대역(`operator-stub.mjs`), 어드바이저 대역(`advisor-stub.md`, `proposals/`), 어드바이저 목록 예시 |
| `fixtures/memo/` | 시험용 메모 프로그램(정렬 기능 없음) |
| `e2e/verify.mjs` | 종단 시험 결과를 GitHub 이슈·git·테스트로 직접 확인합니다 |

## 준비

```bash
node harness/preflight.mjs   # 사전 점검
# 지정 저장소는 설치할 때 <로그인 계정>/harness-issues-<대상 프로젝트 이름>으로 알아서 비공개로 만든다
node harness/setup.mjs --run C:/Users/<you>/terrarium-run [--project <대상 프로젝트 git 폴더>]
# 이름을 직접 정하려면: --repo <owner/name> [--create-repo]
```

사전 점검(`preflight.mjs`)은 node 22 이상, git, `gh` 설치와 로그인, 지정 저장소 비공개 여부, Claude Code(2.1.295 이상), Pi로 띄우는 모델마다의 계정 준비(`pi auth check --model`)와 접근 권한(짧은 요청을 한 번 보냄, 아주 적은 요금이 듦), Jev 키(`TYPESAFE_API_KEY`)가 있는지를 보고, 쓸 수 있는 워커 모델이 없거나 키가 없으면 실패합니다. 리뷰어는 Jev라 워커 모델은 1곳이면 됩니다(결정 9-3 바뀜, ADR 0008). 다른 모델로 대체하려면 2곳 이상이 낫습니다. 실패한 항목마다 할 일을 알려 줍니다. `--json`은 같은 결과를 JSON으로 냅니다. CLI의 계정 로그인 여부까지는 보지 않습니다. 다만 `--run <실행 폴더>`를 주면 그 폴더의 `operator.local.json`으로 점검하고, `agy`를 켠 gemini는 확인한 버전과 로그인(`agy usage`)을 봅니다. 확인은 `node harness/agy-verify.mjs --run <실행 폴더>`입니다(`agy`를 2번 부름. 로그인하지 않았으면 부르지 않고 알린다).

대상 프로젝트를 지정하려면 `--project <git 폴더>`를 붙입니다(main 브랜치 필요). 그 저장소를 실행 폴더 안 `<폴더 이름>/`으로 복제하고 원래 저장소와의 연결(origin)은 끊어, 하네스가 원래 저장소에 쓰지 않습니다. 결과는 복제본의 main에서 가져갑니다. 지정하지 않으면 시험용 메모 프로그램(`fixtures/memo`)을 씁니다. 기록 문서는 `issues/records/<폴더 이름>.md`입니다.

실행 폴더는 Terrarium **바깥**에 둡니다. 상위 폴더의 `CLAUDE.md`는 설정(`claudeMdExcludes`)으로도 빼지만, 하네스 저장소 안에 두면 하네스 문서와 섞이기 쉽습니다. 역할 문서만 바꿨을 때는 `--refresh`를 붙이면 `CLAUDE.md`, 에이전트, 설정만 다시 씁니다.

## 실행

```bash
cd C:/Users/<you>/terrarium-run
claude --setting-sources project,local --allowedTools "Bash Write Edit Read Glob Grep Agent TodoWrite Skill CronCreate CronList CronDelete"
```

- `--setting-sources project,local`: 사용자 전역 설정의 플러그인과 훅을 끕니다. 전역 `~/.claude/CLAUDE.md`·`~/.claude/rules/`와 실행 폴더 상위 폴더의 `CLAUDE.md`는 `setup`이 실행 폴더 설정에 넣는 `claudeMdExcludes`가 뺍니다(오퍼레이터·워커 세션도 같음). 조직이 배포한 관리 정책 `CLAUDE.md`는 뺄 수 없습니다.
- 처음 실행하면 Claude Code가 이 폴더를 신뢰할지 묻습니다. **신뢰를 수락해야 합니다.** 권한 훅(`guard.mjs`)을 포함한 설정의 명령 실행은 신뢰한 폴더에서만 돕니다. 신뢰는 폴더마다 한 번만 묻습니다.
- `--allowedTools`: 신뢰를 수락하기 전에는 설정 파일의 허용 목록이 무시되므로 명령에서 넘깁니다. 실제 금지는 훅이 합니다.
- 진행 상황은 지정 저장소의 GitHub 이슈 목록에서 봅니다. 훅의 판정은 `<실행 폴더>/guard.log`에 남습니다.
- Muse(처음에 쓴 Contributor 등급은 입력이 학습에 쓰일 수 있었습니다. 지금 기본 모델은 일반 등급 `muse-spark-1.3`이고 제한은 그대로 둡니다)에는 기본적으로 `공개 가능: 예`인 내용만 넘깁니다. 비공개 내용도 넘겨도 된다면 실행 폴더에 `operator.local.json`을 직접 만듭니다: `{ "runners": { "muse": { "publicOnly": false } } }`. 이 파일은 git에 없고 하네스의 어떤 역할도 쓸 수 없습니다(ADR 0007).

## 시험

```bash
node scripts/test.mjs --fast                             # 빠른 시험(1분 안쪽)
node scripts/test.mjs --slow                             # 오래 걸리는 통합 시험(git 저장소·하위 프로세스를 많이 만듦, 수 분)
node scripts/test.mjs                                    # 전체
node harness/e2e/jev-probe.mjs                           # Jev 실제 API 시험(키 필요, 비용 듦)
node harness/e2e/verify.mjs --run <실행 폴더> --since <시작 시각 ISO> [--test-cmd "<대상 프로젝트 시험 명령>"] [--example memo]   # 종단 시험 확인(일반 검사, --example memo는 메모 정렬 검사 추가)
```

`scripts/test.mjs`는 동시 실행을 2개로 두고(더 많으면 Windows에서 `uv_spawn` 오류), 진짜 모델 CLI가 불리지 않게 `HARNESS_PI_BIN`·`HARNESS_AGY_BIN`·`HARNESS_CLAUDE_BIN`의 기본값을 덫으로 둡니다. 시험이 가짜 CLI를 주지 않고 진짜를 부르려 하면 실패로 끝납니다. 10초 넘게 걸리는 시험 파일을 새로 만들면 스크립트의 `SLOW` 목록에 더합니다.

## 플랫폼

프로세스 정리(`taskkill`, 합치기 시험 뒤의 PowerShell 정리)와 일부 sink(`NUL`, `\.\NUL`)는 Windows 우선으로 만들었습니다. 다른 플랫폼은 시험하지 않았습니다.
