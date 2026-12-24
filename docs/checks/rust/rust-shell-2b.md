# Rust 하네스 시험 2-b: 앱 껍데기를 Rust 웹뷰로 바꾸는 시험 (막힘)

날짜: 2026-12-16. 계획: [plan-rust-harness.md](../../plans/plan-rust-harness.md), 결정 8-64.
**결과: 막힘(실패로 기록). 2-a의 결과는 그대로 둔다.** 앱 화면(`app/tower/`)과 앱 코드는 한 줄도 바꾸지 않았다.

## 한 일 (도구 체인 시험, 상한 45분 중 약 5분)
`wry 0.50`(웹뷰)과 `tao 0.32`(창)으로 `with_html`만 띄우는 최소 창을 이 PC의 Rust 도구(`stable-x86_64-pc-windows-gnu`, 결정 8-66의 범위)로 빌드하려 했다.

```
error: error calling dlltool 'dlltool.exe': program not found
error: could not compile `windows-result` (lib) due to 1 previous error
error: could not compile `windows-strings` (lib) due to 1 previous error
```

`windows-*` 바인딩 크레이트가 GNU 대상에서 가져오기 라이브러리를 만들려고 MinGW의 `dlltool.exe`를 요구한다. 이 PC에는 없다(Rust 도구 폴더, Git for Windows, MSYS2, LLVM 어디에도 없음). 순수 Rust 코드(하네스)는 링크됐지만 Windows 웹뷰 스택은 아니다.

## 풀려면 (하지 않음, 허용 범위 밖)
1. MinGW 바이너리 도구(`dlltool` 포함, 예: llvm-mingw)를 사용자 범위로 설치하거나,
2. Visual Studio 2022의 "C++를 사용한 데스크톱 개발" 구성 요소와 Windows SDK를 설치(수 GB, 관리자 권한, PC 전체 변경)하고 MSVC 호스트로 바꾸기.
결정 8-66은 `rustup` 사용자 범위 설치만 허용했고, 어드바이저 권고도 "Build Tools는 설치하지 않는다"였다. 소유자가 원하면 허용해 달라고 하면 된다.

## 도구가 풀려도 남는 일 (코드와 문서로 센 것, 실행해 본 값은 아님)
- `app/preload.cjs`의 `window.terrarium` 연결 함수 약 40개를 같은 이름으로 구현해야 한다. `app/main.js`에는 이에 대응하는 처리기 약 34개가 있다(파일·프로세스·설정·업데이트·터미널).
- 터미널은 Electron에서 `node-pty` 1.1.0을 쓴다. Rust 쪽에서는 Windows 의사 콘솔(ConPTY)을 직접 다뤄야 한다.
- 설치판 자동 업데이트는 `electron-updater`(`latest.yml` + NSIS 설치 파일 + blockmap)를 쓴다. Rust 껍데기로는 같은 파일 형식을 읽는 업데이트 코드를 새로 만들고 설치판에서 확인해야 하며, 이 PC의 설치판 하나로만 확인할 수 있다.
- 화면은 Chromium(Electron 번들)이 아니라 Edge WebView2로 그려져 글꼴·스크롤·CSP(`script-src 'self'`) 동작이 달라질 수 있다. "화면 캡처가 같음"을 통과 기준으로 둔 이유다.
- 앱 쪽 모듈 약 2,100줄과 스모크 시험을 Rust로 다시 만들어야 한다.

## 판단
2-a의 안전장치 이식과 달리 2-b는 얻는 것(설치 크기·메모리)이 분명하지 않고 드는 것이 크다. 기준선에서 시간 병목은 모델이라 껍데기 언어는 하달 시간에 영향이 없다. 이번 시험에서는 2-b를 도구 체인 단계에서 막힘으로 닫는다.
