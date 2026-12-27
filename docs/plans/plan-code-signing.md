# 계획: SignPath로 코드 서명

**2026-12-26: 계획에서 뺐다.** 소유자: "센트리, 코드 서명은 일단 계획에서 빼고". 다시 꺼내기 전에는 할 일로 보지 않는다. 준비한 워크플로는 남아 있고, 변수가 없으면 서명 단계를 건너뛴다. 아래는 그 전의 상태다.

**상태: 거절됨(2026-12-23).** SignPath Foundation이 밝힌 까닭은 프로젝트의 품질이 아니라 공개 인지도(별, 포크, 기여자, 바깥 글)가 아직 모자란다는 것이다. 인지도가 쌓이면 다시 신청할 수 있다고 했다. 준비한 워크플로와 설정은 그대로 두고, SignPath 변수가 없으면 서명 단계는 건너뛴다. 아래는 신청 전에 적은 계획이다.

**처음 계획(2026-12-22, 소유자 지시).** 서명 없는 실행 파일은 스마트 앱 컨트롤이 켜진 Windows에서 빌드마다 막히기도 하고, 설치할 때 경고가 뜬다. SignPath Foundation의 오픈소스용 무료 서명을 신청한다. 공개 문서는 [code-signing-policy.md](../code-signing-policy.md)다.

## 순서

1. 이 변경을 커밋하고 `main`에 병합한다. 정책 문서와 워크플로가 공개돼 있어야 하고, `workflow_dispatch`는 기본 브랜치에 있어야 누를 수 있다.
2. GitHub Actions에서 **Release build**를 한 번 돌려 서명 없이 끝까지 가는지 본다(SignPath 변수가 없으면 서명 단계를 건너뛴다).
3. 소유자가 <https://signpath.org/apply>에서 신청한다.
4. 승인되면 SignPath에서 프로젝트를 만들고 아래 값을 넣는다.
5. 서명한 `terrarium-harness.exe`가 스마트 앱 컨트롤이 켜진 PC에서 도는지 먼저 확인한다. 그다음 릴리스에 쓴다.

## 신청서에 쓸 내용

| 항목 | 값 |
|---|---|
| 이름 | Terrarium |
| 저장소·홈페이지 | <https://github.com/WooCH16/Terrarium_> |
| 내려받기 | <https://github.com/WooCH16/Terrarium_/releases> |
| 라이선스 | MIT |
| 정책 문서 | <https://github.com/WooCH16/Terrarium_/blob/main/docs/code-signing-policy.md> |
| 설명 | A Windows desktop app and harness that splits software work across layered coding agents: one coordinator you talk to, and operators and workers that work on GitHub issues in separate git worktrees. |

신청 화면은 자동으로 읽지 못해 칸 이름은 다를 수 있다.

## 승인된 뒤 넣을 값

- SignPath 프로젝트: GitHub를 신뢰하는 빌드 시스템으로 연결하고, 아티팩트 설정 두 개를 `app`(`.signpath/app.xml`)과 `installer`(`.signpath/installer.xml`)라는 이름으로 만든다.
- GitHub 저장소 변수: `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_POLICY_SLUG`
- GitHub 저장소 비밀값: `SIGNPATH_API_TOKEN`(제출 권한만 있는 사용자의 토큰)

## 조건 점검

| SignPath 조건 | 상태 |
|---|---|
| OSI 승인 라이선스, 공개 저장소 | MIT, 공개 |
| 서명할 형태로 이미 릴리스됨 | Rust 판 0.4.0-beta.1(미리보기) |
| 제품 이름과 버전이 모든 파일에 같게 적힘 | `terrarium-harness.exe`에 없던 것을 `rust/build.rs`로 더함 |
| 정책·역할·개인정보 문서, README 링크 | 이 변경으로 만듦 |
| GitHub 러너에서 빌드, 릴리스마다 사람이 승인 | `release-build.yml` |
| 다단계 인증 | **소유자가 GitHub 설정에서 확인** |
| 모든 구성 요소가 OSI 승인 라이선스 | **걸릴 수 있음:** 함께 넣는 스킬 `task-observer`가 CC-BY-4.0(문서용 라이선스, OSI 목록에 없음). 심사에서 문제가 되면 설치 파일에서 빼고 따로 받게 한다 |

## 정한 것

- **서명은 두 번에 나눈다.** SignPath는 NSIS 설치 파일 안을 서명하지 못한다. 실행 파일 두 개를 먼저 서명해 설치 파일에 넣고, 설치 파일을 서명한다(`build-release.mjs --prepare`, `--from`).
- **서명한 뒤 `seal-release.mjs`를 돌린다.** 서명하면 파일이 바뀌어, `latest.yml`의 해시를 다시 만들지 않으면 설치된 앱이 업데이트를 버린다.
- 워크플로는 릴리스를 만들지 않는다. 릴리스는 지금처럼 사람이 시킬 때만 한다.

## 남는 한계

- 제거 프로그램(`Uninstall Terrarium.exe`)은 electron-builder가 설치 파일 안에서 만들어 서명되지 않는다. 스마트 앱 컨트롤이 켜진 PC에서 막힐 수 있는지는 확인하지 않았다.
- SignPath 인증서가 스마트 앱 컨트롤을 통과하는지는 서명한 파일로 확인해야 한다. 통과 조건으로 알려진 RSA 서명인지는 워크플로가 검사한다.
