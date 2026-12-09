# ADR 0015. claude 워커는 Claude Code로 띄운다

- 상태: **채택됨**
- 날짜: 2026-12-07
- 소유자 결정: 8-59("클로드도 pi말고 클로드코드로 쓰게 해줘")
- 대체: [ADR 0009](0009-workers-via-pi.md)의 claude 부분. gemini와 muse는 그대로 Pi다([ADR 0014](0014-gemini-worker-agy.md)의 `agy` 선택도 그대로).

## 배경

ADR 0009 뒤로 claude 워커는 Pi의 Anthropic 로그인을 썼다. 이 방식은 요금제 한도가 아니라 사용 크레딧에서 청구될 수 있고(문제 기록 31), claude 워커에 걸리던 하네스 훅도 없었다.

## 결정

- `operator.config.json`의 claude 러너: `claude -p --model claude-sonnet-5-5 --output-format stream-json --verbose`, `cli: "claude"`, `via: "direct"`. 난이도별 모델은 쉬움 `claude-haiku-5-5`, 어려움·모름 `claude-sonnet-5-5`(결정 8-16 그대로, `anthropic/` 접두어만 없다).
- `run-worker`는 설정이 달라도 claude 명령을 `--output-format stream-json --verbose`로 맞춘다. 끝에만 출력하면 15분 멈춤 판정에 죽고, `--verbose` 없는 stream-json은 시작하지 못한다.
- 관찰기(`model-exec.mjs`)는 줄 단위로 읽는다. 실제 모델은 `result` 줄의 `modelUsage`에서 읽고, 결과 줄이 없으면 오류다.
- Claude Code로 도는 역할(코디네이터, 오퍼레이터, claude 워커)의 `PreToolUse` 가드에 `"onFailure": "block"`을 넣는다. 가드가 시작하지 못하거나 시간을 넘기면 도구를 막는다(문제 기록 30).
- 사전 점검은 Claude Code 2.1.295 이상을 요구한다(이 키를 아는 첫 버전). 버전을 읽지 못해도 실패다.

## 결과와 위험

- **claude 워커에 훅 보호가 돌아왔다.** 쓰기는 자기 워크트리 안, 명령은 `node --test`, `npm test`, `npm run test`, `python -m unittest`, `python -m pytest`, git 일부만 된다(`operator/profiles.mjs`).
- **파이썬 시험(결정 8-60, 2026-12-08):** 이름은 `python`만(`python3`, `py`, `pytest`는 거부). 옵션은 unittest `-v -q -f -b`와 `discover`의 `-s`·`-t`, pytest `-q -v -vv -x -s --tb=…`만이다. pytest의 `--basetemp`(폴더를 지움), `--pastebin`(출력을 밖으로 보냄), `-p`·`-c`·`--rootdir`, `@파일`(인자를 파일에서 읽음)은 거부한다. `-k`와 unittest의 `-p`(파일 무늬)도 받지 않는다. 경로는 워크트리 안으로 풀려야 한다. `node --test`처럼, 시험 명령이 실행하는 코드(`conftest.py`, 설정의 `addopts` 등)는 훅이 보지 않는다. `pip`는 막혀 의존성은 미리 있어야 한다.
- **Pi 워커보다 좁다.** Node·파이썬이 아닌 프로젝트의 시험은 claude 워커가 돌리지 못한다. 더 넓히는 것은 권한을 푸는 일이라 소유자가 정한다.
- **합치기 시험은 그대로 `node --test`뿐이다.** 파이썬 시험만 있는 대상에서는 시험 0개로 통과한다(문제 기록 34).
- **`ask_operator` 도구와 "실행 전 허용 묻기"가 없다.** 질문 파일(`.harness/worker-question.md`)로 멈추는 방식만 된다. `package.json`에 의존성을 더하는 쓰기는 묻지 않고 통과한다.
- **사용자의 플러그인과 훅이 워커에 들어온다**(`--setting-sources user`, 문제 기록 32). 플러그인의 지시가 워커 지침과 섞일 수 있고, 막는 방법은 정하지 않았다.
- **어드바이저 도구는 워커에서 끈다(결정 8-61, 2026-12-08).** 사용자의 `advisorModel` 설정이 워커에 들어와 설정된 다른 모델이 대화 전체를 읽었고, 서버 쪽 도구라 하네스 훅이 보지 못했다. 워커 설정의 `env`에 `CLAUDE_CODE_DISABLE_ADVISOR_TOOL=1`을 넣는다. 오퍼레이터 세션도 사용자 설정을 읽지만 끄지 않았다(실제로 불리는지 보지 않음). 같은 곳에 `PYTHONDONTWRITEBYTECODE=1`도 넣어 `__pycache__`가 커밋되지 않게 한다.
- **한도를 나눠 쓴다.** claude 워커는 코디네이터·오퍼레이터와 같은 계정으로 돈다.
- 설정 폴더를 `CLAUDE_CONFIG_DIR`로 옮겨 쓰면 워커 환경 허용 목록에 이 이름이 없어 로그인을 찾지 못할 수 있다(코드를 읽은 것, 시험 안 함).
- **claude 워커는 계정 로그인에서만 된다고 본다.** 워커 환경 허용 목록(`worker-env.mjs`)에 `ANTHROPIC_*`과 Bedrock·Vertex 변수가 없다. 사전 점검은 전체 환경에서 `claude --version`만 보므로 이것을 잡지 못하고, 실패는 제공사 오류로 보여 대체 모델로 넘어갈 것이다(코드를 읽은 것, 시험 안 함).
- **실행 폴더에서 claude만 Pi로 되돌릴 설정이 없다.** `operator.local.json`은 `publicOnly`와 gemini의 `cli`만 덮어쓴다.
- Claude Code는 커밋 메시지에 `Co-Authored-By` 줄을 붙일 수 있다(실제 확인에서 붙었다).

## 확인 (Claude Code 2.1.337, PC 한 대)

- 고장 난 훅(없는 스크립트): `onFailure`가 없으면 파일이 써졌고, `"block"`이면 막혔다(haiku 1번씩).
- 기본 설정의 워커 1번(`harness/e2e/claude-worker.mjs`, 작은 Node 프로젝트): `cli: claude`, 실제 모델 `claude-sonnet-5-5`, 시도 1번에 커밋, `main` 불변, 가드 기록에 워커 항목. 계정 로그인으로 돌았다(`apiKeySource: none`). 계정의 청구 내역은 보지 않았다.
- 같은 설정의 워커 1번(작은 파이썬 프로젝트, 완료 기준이 `python -m unittest`): 시험 명령이 거부되자 성공으로 적지 않고 커밋한 뒤 질문 파일을 남기고 멈췄다(`결정필요`, 종료 코드 4). 1번 본 것이고 코드가 강제하는 동작이 아니다(결과 검사는 결과 파일 모양과 커밋만 보므로, "실행하지 못함"이라고 적은 결과 파일은 `완료`가 된다). 어드바이저와 사용자 플러그인이 있는 상태였다. 오퍼레이터가 이 질문에 어떻게 답하는지는 돌려 보지 않았다. 이 실행에서 어드바이저(`claude-fable-5-2`)가 불렸다.
- 파이썬 시험을 허용하고 어드바이저를 끈 뒤(2026-12-08) 같은 파이썬 대상의 워커 1번: `python -m unittest discover -s tests`를 구현 전(실패)·후(4개 통과)로 돌리고 `완료`. 출력에 어드바이저 흔적이 없었고 사용량은 sonnet뿐, `__pycache__`도 없었다. 따로, 같은 변수를 켠 `claude -p` 1번에 어드바이저를 부르라고 시키자 `NOADVISOR`라고 답했다. `pytest`는 이 PC에 없어 실제로 돌리지 않았다.

## 확인하지 않은 것

- 오퍼레이터와 코디네이터를 `onFailure`를 넣은 상태로 실제로 돌려 보지는 않았다(같은 키, 같은 가드). 코디네이터가 쓰는 프로젝트 설정 파일 방식으로는 시험하지 않았다.
- 2.1.295 미만의 Claude Code가 모르는 `onFailure` 키를 어떻게 다루는지. 키만 무시하면 전과 같지만, 설정을 통째로 버리면 가드가 사라진다.
- 버전 검사는 사전 점검에만 있다. 터미널로 쓰면 사전 점검을 돌리지 않을 수 있다. 앱은 통과 결과를 앱 버전과 함께 기억해, 업데이트 뒤 코디네이터를 처음 띄울 때 자동으로 다시 점검한다(2026-12-08, 결정 8-62). 앱 버전이 그대로인 채 Claude Code만 옛것으로 바뀌면 다시 검사하지 않는다.
- 훅의 시간 초과(없는 스크립트만 시험했다).
- 15분이 넘는 긴 작업.
