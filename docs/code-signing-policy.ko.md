# 코드 서명 정책 (Code signing policy)

[English](code-signing-policy.md)

**상태: 아직 릴리스에 서명하지 않습니다.** SignPath Foundation에 처음 낸 신청은 프로젝트가 아직 널리 알려지지 않아 받아들여지지 않았습니다(2026-12-23). 나중에 다시 신청할 수 있습니다. 이 문서는 승인된다면 릴리스에 어떻게 서명하는지를 적습니다.

> Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)

## 서명하는 파일

이 저장소의 소스로 만든 파일만 서명합니다.

| 파일 | 만드는 곳 |
|---|---|
| `Terrarium.exe` | `rust/shell` |
| `terrarium-harness.exe` | `rust` |
| `Terrarium-Setup-<버전>.exe`(설치 파일) | `scripts/build-release.mjs` |

세 파일 모두 제품 이름은 `Terrarium`이고 버전이 같습니다. 설치 파일에 든 다른 프로젝트의 파일(예: `WebView2Loader.dll`)은 이 인증서로 서명하지 않습니다. [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)를 보세요.

## 서명하는 순서

1. [Release build](../.github/workflows/release-build.yml) 워크플로가 이 저장소의 커밋을 GitHub의 러너에서 빌드합니다.
2. 워크플로가 SignPath에 서명을 요청하고, SignPath는 파일이 그 실행에서 나왔는지 확인합니다.
3. 승인자가 요청마다 직접 보고 승인합니다. 자동으로 서명되는 것은 없습니다.

## 역할

| 역할 | 구성원 |
|---|---|
| 작성자(커밋할 수 있음) | [WooCH16](https://github.com/WooCH16) |
| 검토자(외부 기여를 검토) | [WooCH16](https://github.com/WooCH16) |
| 승인자(서명 요청을 승인) | [WooCH16](https://github.com/WooCH16) |

다른 사람이 제안한 변경은 검토자가 본 뒤에 병합합니다. 구성원은 GitHub와 SignPath에 다단계 인증을 씁니다.

## 개인정보

Terrarium은 사용 정보를 모으지 않고, 데이터를 받는 서버도 운영하지 않습니다. 오류 보고는 직접 켜기 전에는 꺼져 있습니다. 다른 곳에 연결하는 것은 다음 경우뿐입니다.

| 연결하는 곳 | 언제 | 보내는 것 |
|---|---|---|
| GitHub(이 저장소의 릴리스) | 앱이 업데이트를 확인할 때 | 보통의 내려받기 요청. 개인정보를 더하지 않음 |
| GitHub(사용자의 저장소, `gh`와 `git`으로) | 하네스를 쓸 때 | 고른 저장소의 이슈, 댓글, 라벨, 브랜치 |
| 연결한 AI 제공사(Anthropic, Google, Meta, OpenCode) | 코디네이터·오퍼레이터·워커가 돌 때 | 지시와, 에이전트가 읽은 대상 프로젝트의 내용 |
| TypeSafe(Jev) | 제안문·보고서를 판정하거나 이슈를 배정할 때 | 이슈 글과 판정할 보고서나 제안문 |
| 직접 등록한 컴퓨터(SSH) | 원격 오퍼레이터를 켰을 때만 | 대상 프로젝트의 `main`, 하네스 파일, 그 하달에 쓰는 토큰 |
| Sentry(오류 보고) | **설정 → 오류 기록 → 오류를 개발자에게 보내기**를 켰을 때만. 보낼 주소 없이 만든 앱은 보낼 수 없음 | 앱 버전, Windows 버전, 오류 종류, 오류가 난 소스 파일과 줄, 횟수와 시각, 건마다 새로 만드는 번호. 오류 메시지, 대화, 프로젝트 내용, 폴더 경로, 이름, 키는 보내지 않음 |

각 서비스의 개인정보 정책은 그 서비스를 따릅니다: [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement), [Anthropic](https://www.anthropic.com/legal/privacy), [Google](https://policies.google.com/privacy), [Meta](https://www.facebook.com/privacy/policy/), [Sentry](https://sentry.io/privacy/). 그 밖의 제공사는 해당 사이트를 보세요.

앱은 API 키를 이 컴퓨터에 Windows 암호화로 보관합니다. 앱 없이 하네스만 쓰면 키는 직접 만든 `.env` 파일에 있습니다.

## 시스템에 바꾸는 것

설치 파일은 고른 폴더에 앱을 복사하고, 바로 가기를 만들고, 제거 프로그램을 등록합니다. 지우려면 **설정 → 앱 → 설치된 앱 → Terrarium → 제거**를 씁니다. 사용자가 만든 실행 폴더는 사용자의 자료라 지우지 않습니다.

## 문제 알리기

서명된 파일이 악성이거나 이 저장소에서 만든 것이 아니라고 생각되면 [SECURITY.ko.md](../SECURITY.ko.md)의 방법으로 알려 주세요.
