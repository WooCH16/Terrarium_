---
name: release
description: Use when the user asks to release or publish a new version of this repository's Windows desktop app - e.g. "릴리스 해줘", "릴리스 만들어", "0.3.0 내줘", "미리보기 올려", "설치 파일 올려", "release 0.3.0" - or asks why installed apps do not auto-update after a release. Not for merging into main without a release.
metadata:
  requires: "binary:git; binary:gh; binary:node; binary:npm"
---

# 릴리스 (release)

설치판은 GitHub 릴리스의 `latest.yml`을 보고 업데이트한다. 파일 하나가 빠지거나 이름이 다르면 **사용자 쪽에서만** 드러난다. 그래서 파일 확인은 눈이 아니라 `stage-assets.mjs`가 한다.

## 시작 전에 확인 (한 번에 묻는다)

- 버전 번호. 정식(`X.Y.Z`)인지 미리보기(`X.Y.Z-beta.N`)인지.
- 릴리스에는 `main` 병합이 들어간다는 것. 사용자의 말에 없으면 승인을 받는다.

요청에 이미 있는 것은 묻지 않는다.

## 순서

1. **상태 확인:** `git fetch`, `gh release list --limit 3`, 열린 PR, `git log origin/main..origin/WooCH16/beta`. 같은 버전의 태그나 릴리스가 있으면 멈춘다.
2. **버전 커밋 (beta에서):**
   - `app/package.json`의 `version`
   - `app/package-lock.json`의 `version` 두 곳
   - `CHANGELOG.md`: `[Unreleased]` 아래 내용을 `[<버전>] - <오늘> (Windows)`로 묶고 릴리스 노트 링크를 단다
   - `docs/releases/v<버전>.md`(영어, 맨 위에 `[한국어](v<버전>.ko.md)`)와 `v<버전>.ko.md`(한국어, 맨 위에 `[English](v<버전>.md)`). 직전 노트의 절 순서(고침, 바뀜, 설치, 알려진 한계)를 따른다. 실제로 돌려 보지 않은 것은 알려진 한계에 적는다.
   - README 두 벌의 설치·업데이트 설명이 바뀐 동작과 맞는지 본다
   - `Cargo.lock`이 바뀌었으면 `node scripts/rust-licenses.mjs`를 돌려 함께 커밋한다
3. **PR → `main`:** beta를 push하고 `main` 대상 PR을 연다. 전체 CI가 통과하면 그 커밋만 병합한다(`gh pr merge <N> --merge --match-head-commit <시험한 커밋>`). 병합 커밋 해시를 적어 둔다. `main`에서는 CI가 다시 돌지 않으므로(결정 8-89) `git fetch` 뒤 `git rev-parse origin/main^{tree} <시험한 커밋>^{tree}`의 두 줄이 같은지 대조한다.
4. **빌드:** `git fetch` 뒤 작업 폴더가 병합 커밋과 같은지 `git diff --quiet origin/main`으로 확인한다. 의존성이 바뀌었으면 먼저 `app/`에서 `npm ci`(electron-builder와 화면 라이브러리). 저장소 루트에서 `node scripts/build-release.mjs`(cargo가 PATH에 없으면 `%LOCALAPPDATA%\terrarium-rust`를 쓴다). 결과는 `rust/shell/dist/release`.
5. **앱 확인:** `app/`에서 `npm test`. 저장소 루트에서 `node rust/shell/test/run.mjs`, `node rust/shell/test/upgrade.mjs <없는 폴더>`(둘 다 창이 뜨고 cargo가 PATH에 있어야 한다. 하네스의 Rust 시험은 3단계의 CI가 돌린다). 창 시험은 가끔 흔들린다. 전체 출력을 파일에 남기고, 실패하면 한 번 더 돌린다. 같은 항목이 또 실패하면 멈춘다.
6. **파일 준비:**

   ```bash
   node <이 스킬 폴더>/stage-assets.mjs --out <임시 폴더>
   ```

   `latest.yml`의 버전·파일 이름·SHA-512를 설치 파일과 대조하고, 대시 이름으로 세 파일을 모으고, 릴리스 설명(영어 + "한국어로 보기" 접기)을 `notes.md`로 만든다. 그 전에 올릴 바로 그 설치 파일을 풀어(`inspect-installer.mjs`) 안의 버전, 꼭 있어야 할 파일, 이 컴퓨터의 사용자 이름·폴더·이메일, `.env`와 로그, 시험용 통로를 본다. 소스를 훑은 것으로 대신하지 않는다: 컴파일러가 넣은 경로는 커밋에 보이지 않는다. 출력의 파일 수가 직전 릴리스(0.4.1은 719개)와 크게 다르면 까닭을 찾는다. 0이 아닌 종료 코드면 올리지 않는다. 빌드 폴더에는 옛 버전 파일이 남을 수 있으므로 손으로 고르지 않는다.
7. **올리기:**

   ```bash
   gh release create v<버전> --target <병합 커밋> --title "Terrarium <버전>" --notes-file <임시 폴더>/notes.md --latest <임시 폴더>/Terrarium-Setup-<버전>.exe <임시 폴더>/Terrarium-Setup-<버전>.exe.blockmap <임시 폴더>/latest.yml
   ```

   미리보기면 `--latest` 대신 `--prerelease`, 제목 끝에 ` (미리보기)`.
8. **올린 뒤 확인:** `gh release view v<버전> --json tagName,isPrerelease,assets`로 자산 이름 세 개를 본다. `gh release download v<버전> --pattern latest.yml`을 빈 임시 폴더에 받아 6단계의 것과 같은지 본다.
9. **보고:** 링크, 자산 3개, 돌린 시험, 확인하지 않은 것(설치판 자동 업데이트는 사용자의 설치본에서만 확인된다).

## 멈추는 조건

- 파일 확인 스크립트나 CI, 빌드가 실패했다.
- 태그·릴리스가 이미 있다. 지우거나 덮어쓰지 않고 묻는다.
- 병합 커밋이 CI가 시험한 커밋이나 작업 폴더와 다르다. 다르면 `main`을 `beta`에 합치고 새 PR로 CI를 다시 받는다.

## 자주 하는 실수

| 실수 | 결과 |
|---|---|
| `latest.yml`을 빼고 올림 | 설치판이 업데이트를 찾지 못함 |
| `Terrarium Setup <버전>.exe`(공백 이름)를 올림 | `latest.yml`의 파일 이름과 달라 내려받기 실패 |
| `docs/releases`의 상대 링크를 그대로 설명에 씀 | 릴리스 화면에서 링크가 깨짐(스크립트가 바꾼다) |
| 커밋만 훑고 설치 파일은 열어 보지 않음 | 0.4.0이 빌드한 사람의 사용자 이름이 든 채로 나감 |
| 코드 서명이 없다는 안내를 뺌 | 사용자가 Windows 경고에서 멈춤 |
