# ADR 0021. Electron 판을 지우고 앱은 Rust 판 하나로 한다

- 상태: **채택됨**
- 날짜: 2026-12-26
- 정한 사람: 소유자("일렉트론 지우기 진행하고")
- 대체: [0010](0010-desktop-app.md) 결정 1의 Electron, [0011](0011-tower-terminal.md)의 node-pty

## 왜 바꾸는가

앱 껍데기와 본체 로직을 Rust로 옮긴 뒤에도 Electron 판을 함께 두었다. 화면 하나를 고칠 때마다 두 껍데기의 연결부를 맞춰야 했고, 새 기능은 이미 Rust 판에만 있었다. Rust 판은 진짜 하달까지 통과했다(2026-12-22).

## 결정

1. `app/main.js`, `app/preload.cjs`, `app/lib/`와 그것을 보던 시험, `electron`·`electron-updater`·`node-pty` 의존성을 지운다. 앱은 `rust/shell/`(껍데기)과 `rust/src/app/`(본체 로직), `app/tower/`·`app/renderer/`(화면)이다.
2. `app/package.json`은 남긴다. 화면이 쓰는 라이브러리와 설치 정보(appId, 제거 정보, 배포처)가 있고, 설치 파일은 전처럼 `electron-builder`의 NSIS로 만든다. 설치돼 있는 0.3.15가 업데이트로 올라오려면 이 정보가 같아야 한다.
3. 하네스에서 Electron 앱만 직접 불러 쓰던 Node 파일 5개는 `scripts/parity/oracle/operator/`로 옮긴다(시험의 기준 구현이 쓴다).
4. 0.3.15에서 온 것을 읽는 코드는 남긴다: 저장한 키의 모양(safeStorage), 앱 데이터 폴더, 실행 폴더.

## 결과와 위험

- 되돌아갈 코드는 `v0.3.15` 태그에 있다. 업데이트 연습(`rust/shell/test/upgrade.mjs`)도 그 태그에서 Electron 판을 만든다.
- 앱 로직의 얼린 기대값(`rust/tests/golden/fn-app.jsonl`)은 원본이 없어 다시 만들 수 없다. 동작을 바꾸면 달라지는 줄을 손으로 고친다.
- `window.terrarium` 계약(`bridge-contract.json`)은 이제 `preload.js`에서 뽑는다. 통로가 실수로 사라지는 것은 막지만, 옛 판과 같은지는 더 보지 않는다.
