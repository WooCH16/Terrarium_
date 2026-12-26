# 계획: 앱 오류 보고(Sentry)

**2026-12-26: 계획에서 뺐다.** 소유자: "센트리, 코드 서명은 일단 계획에서 빼고". 다시 꺼내기 전에는 할 일로 보지 않는다. 만든 코드는 남아 있고, 주소 없이 만든 앱은 아무것도 보내지 않는다. 이 PC에 남기는 오류 기록은 그대로 쓴다. 아래는 그 전의 상태다.

**상태: 만들었다(2026-12-25). Sentry 가입과 주소(DSN) 넣기만 남았다.** 결정은 [ADR 0018](../adr/0018-error-reports.md)에 있다. 가짜 서버로만 시험했고 진짜 Sentry로는 아직 보내지 않았다. 주소 없이 만든 앱은 아무것도 보내지 않는다.

## Sentry가 무엇인가

앱이 돌다가 오류가 나면 그 기록(어느 버전, 어느 파일 몇째 줄, 몇 번)을 받아 같은 것끼리 묶어 보여 주고 메일로 알리는 서비스다. 실제로 **일어난** 오류만 모은다. 코드를 읽고 버그를 미리 찾지는 않고, 오류 없이 결과만 틀린 버그도 모른다.

| 요금제(2026-12-25 공식 페이지) | 값 | 들어 있는 것 |
|---|---|---|
| Developer | 무료 | 사용자 1명, 한 달 오류 5,000건, 메일 알림. 넘으면 더 받지 않는다 |
| Team | 월 29달러(월 결제) | 사용자 제한 없음, 오류 50,000건, 외부 서비스 연동 |
| 오픈소스 후원 | 무료(신청) | MIT 같은 라이선스의 공개 프로젝트가 신청한다. 승인 기준은 적혀 있지 않다 |

## 가입하고 나서 할 일 (소유자)

1. <https://sentry.io>에서 가입하고 조직을 만든다. 처음 14일은 Business 체험이고, 유료를 고르지 않으면 무료 요금제로 바뀐다. **자료를 둘 곳(Data Storage Location)은 이때만 고를 수 있고 나중에 바꿀 수 없다.** EU(독일)를 권한다.
2. 프로젝트를 만든다. 플랫폼은 Rust를 고른다. 화면에 나오는 설치 코드는 따라 하지 않아도 된다.
3. 프로젝트 설정 → **Security & Privacy**에서 **Prevent Storing of IP Addresses**를 켠다.
4. 프로젝트 설정 → **Client Keys (DSN)**의 DSN을 복사한다. `https://<키>@<호스트>/<번호>` 모양이다.
5. GitHub 저장소 → Settings → Secrets and variables → Actions → **Variables** 탭에 `TERRARIUM_SENTRY_DSN`이라는 이름으로 넣는다. **Release build** 워크플로가 다음 설치 파일부터 넣는다.
6. 새 설치 파일로 앱을 깔고, 설정 → **오류 기록**에서 **오류를 개발자에게 보내기**를 켠다.

주소가 맞는지만 먼저 보려면 시험용 오류 한 건을 보낸다(cargo가 있는 PC, 저장소 루트의 PowerShell).

```powershell
$env:TERRARIUM_SENTRY_DSN = '<DSN>'
cargo test --release --manifest-path rust/shell/Cargo.toml live_sentry -- --ignored --nocapture
```

이 PC에서 설치 파일을 직접 만들 때도 같은 환경 변수를 둔 채 `node scripts/build-release.mjs`를 돌리면 주소가 들어간다. DSN 모양이 아니면 빌드가 멈춘다.

DSN은 비밀번호가 아니다. 배포한 실행 파일에서 꺼낼 수 있고, 가진 사람은 오류를 보내는 것만 할 수 있다. 저장소에 적지 않는 것은 다른 사람이 고친 판의 오류까지 무료 한도를 쓰지 않게 하려는 것이다.

## 만든 것

| 무엇 | 어디 |
|---|---|
| 기록, 가리기, 보낼 내용, DSN 읽기 | `rust/src/app/reports.rs` |
| panic 훅, 화면 오류 받기, 보내기, 설정 화면의 답 | `rust/shell/src/report.rs` |
| 화면 오류를 앱에 넘기기 | `rust/shell/src/preload.js` |
| 설정 → 오류 기록 | `app/renderer/reports.js`, `index.html` |
| 주소 넣기 | `.github/workflows/release-build.yml`, 모양 검사는 `rust/shell/build.rs` |

- **기록:** `%APPDATA%\Terrarium\reports\`에 오류마다 파일 하나. 같은 버전의 같은 자리에서 난 것은 횟수만 올린다. 30일이 지났거나 20가지를 넘은 옛것은 지운다. Sentry와 상관없이 늘 남긴다.
- **무엇을 기록하나:** panic, 화면의 스크립트 오류(1분에 10건까지), 업데이트 확인·받기 실패(인터넷이 끊긴 것은 빼고), 설정을 적지 못함, 화면을 띄우지 못함. 전에는 모두 사라졌다.
- **뒤에서 도는 일이 죽을 때:** 전에는 화면이 답을 끝없이 기다렸다. 이제 실패를 받고, 앱이 한 번 알린다.
- **보내기:** 켜고 5분마다(앱을 켠 뒤 20초에 처음) 밀린 것을 보낸다. 같은 오류는 하루에 한 번이다. 429는 `Retry-After`를 지키고, 그 밖의 실패는 1시간이나 하루 뒤 다시 한다. 앱이 곧바로 죽는 오류는 다음에 켤 때 보낸다.

## 공식 SDK를 쓰지 않은 까닭

| | 직접 보내기(고름) | 공식 Rust SDK 0.49.6 |
|---|---|---|
| 새 의존성 | 없음 | 있음. SDK의 `ureq` 전송은 `ureq` 3이라 우리의 2와 둘이 된다 |
| 보내는 내용 | 우리가 적은 칸뿐이고 시험이 지킨다 | SDK가 채우는 칸(기기 정보, 불러온 DLL 목록 등)을 끄고 지켜봐야 한다 |
| 함수 호출 순서(스택) | 없음. 오류가 난 파일과 줄만 | 있음. 다만 배포 파일은 기호를 지운(`strip`) GNU 빌드이고, Sentry 문서는 Windows의 기호 파일로 PDB만 설명한다. 풀리는지 모른다 |

파일과 줄만으로 모자란 오류가 실제로 나오면 그때 SDK를 다시 본다.

## 얼마나 도움이 되나

지금은 크지 않다. 설치 파일은 릴리스마다 1~6번 내려받혔고, [문제 기록](../checks/problem-log.md) 74개를 제목으로 훑으면 앱이 멈추는 종류는 74번 정도다. 나머지는 거의 판단·설정·시험의 문제라 저절로 잡히지 않는다. 하달 실패(예: 워커가 다른 모델로 넘어감)를 세는 것은 오류가 아니라 사용 정보에 가까워 넣지 않았다.

## 확인하지 못한 것

- 진짜 Sentry가 이 내용을 받아 화면에 어떻게 보이는지. 가입한 뒤 위의 시험용 오류로 본다.
- 무료 요금제의 기록 보관 기간. 다른 사이트들은 30일이라고 하지만 공식 요금 페이지에서 확인하지 못했다.
- SignPath에 다시 신청할 때 이 기능이 걸리는지. 신청하기 전에 조건을 다시 읽는다.

## 근거

[요금](https://sentry.io/pricing/) · [오픈소스 후원](https://sentry.io/for/open-source/) · [자료를 두는 곳](https://docs.sentry.io/organization/data-storage-location/) · [Rust SDK가 모으는 것](https://docs.sentry.io/platforms/rust/data-management/data-collected/) · [네이티브 오류와 덤프](https://docs.sentry.io/platforms/rust/native-crash-reporting/) · [envelope 형식](https://develop.sentry.dev/sdk/foundations/envelopes/) · [DSN과 인증](https://develop.sentry.dev/sdk/foundations/transport/authentication/) · [요청 제한](https://develop.sentry.dev/sdk/foundations/transport/rate-limiting/) · [기호 파일](https://docs.sentry.io/platforms/native/data-management/debug-files/file-formats/)
