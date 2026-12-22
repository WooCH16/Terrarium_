// 리뷰어 실행. 리뷰어는 TypeSafe System One 모델 Jev다(이슈 #44, ADR 0008). 두 모드가 있다.
//   결과 보고서 판정: node run-reviewer.mjs --issue <n> [--worker-model claude|gemini|muse|opencode]
//   조언 판정:       node run-reviewer.mjs --advice <제안문 파일> --advice-id <id>
//
// 판단은 Jev, 결정은 코드(jev-review.mjs). 기계적으로 볼 수 있는 기준은 코드가 보고, 문제가 있으면 Jev를 부르지 않고 거부한다.
// 그다음 완료 기준 한 줄마다 Jev에 Noul로 묻고, 모두 예(설정 jev.yes 이상)일 때만 허용한다. 아니오나 애매(jev.no와 jev.yes 사이)는 거부다.
// Jev 호출이 실패하면(키 없음 제외) 판정이 아니라 종료 코드 6이다. 실패를 거부로 읽지 않는다.
// 리뷰어는 늘 워커(claude, gemini, muse)와 다른 제공사다(ADR 0004의 규칙은 저절로 지켜진다). 리뷰어 순환과 공개 가능 표시에 따른 건너뛰기는 없다.
//
// 결과 보고서 판정: 이슈의 가장 최근 `## 결과 보고서`를 판정하고 이슈 댓글로 남긴 뒤 stdout에 한 줄만 낸다.
//   <댓글 URL> | 리뷰어 판정: 허용|거부 | 모델: jev (<응답의 모델 ID>)
//   허용 댓글은 `## 리뷰어 판정: 허용`과 `허용된 커밋: <보고서의 커밋 해시>` 두 줄로 시작한다(합치기 스크립트의 collectAllowed가 읽는 형식).
//
// 조언 판정(ADR 0006): 어드바이저가 직접 부른다.
//   - 제안문 파일은 리뷰어 전용 폴더 <실행 폴더>/reviewer-inbox/ 바로 아래에 있어야 한다(setup.mjs가 만든다). 실제 경로(심볼릭 링크를 따라간 것)도 같아야 한다.
//   - 스크립트가 파일 바이트를 한 번 읽어 SHA-256을 계산한다. MAX_ADVICE_CHARS자를 넘거나 UTF-8이 아니면 입력 오류(2)다.
//   - 판정마다 <실행 폴더>/advice-log.jsonl에 JSON 한 줄을 덧붙인다:
//       { time, file, adviceId, sha256, verdict, reasons(거부일 때), malformed(false), reviewer, attempt }
//     그다음 제안문 파일을 지운다. 판정이 나오지 않은 실패(종료 코드 2·4·6)는 기록하지 않고, 파일을 남기고, 한도에 세지 않는다.
//   - 허용: 제안문 바이트를 그대로 <실행 폴더>/handoffs/advice-<해시 앞 8자리>.md에 복사하고(훅이 쓰기를 막는 폴더) stdout에 한 줄을 낸다:
//       리뷰어 판정: 허용 | 허용된 조언: <64자리> | 전달 파일: <경로> | 조언 id: <id> | 모델: jev (<모델 ID>) | 시도: <n>/2
//   - 거부: stdout 첫 줄 `리뷰어 판정: 거부 | 모델: jev (<모델 ID>) | 시도: <n>/2`, 다음 줄부터 거부 이유(어드바이저가 고칠 근거).
//   - 2회 한도: 같은 --advice-id로 거부가 2번 기록되어 있으면 Jev를 부르지 않고 stdout에 한 줄을 낸 뒤 종료 코드 7로 끝난다.
//
// 키: TYPESAFE_API_KEY(환경 변수 → 실행 폴더 .env → 하네스 저장소 .env, jev.mjs). 키는 출력·기록·댓글에 남기지 않는다.
//
// 종료 코드:
//   0 판정을 남겼다(허용이든 거부든. 보고서 판정은 이슈 댓글, 조언 판정은 실행 기록)
//   2 인자·설정·입력 오류(키 없음 포함)
//   4 결과 불인정(판정하는 동안 제안문이 바뀜)
//   5 판정 게시·기록 실패(보고서 판정의 댓글 게시, 조언 판정의 실행 기록·전달 파일·제안문 삭제)
//   6 Jev 호출 실패(네트워크, 시간 초과, 429, 200 아님, 응답 모양 어긋남). 일시적 실패(네트워크, 시간 초과, 429, 5xx)는 2회 다시 부른 뒤다(이슈 #25)
//   7 같은 조언이 이미 2번 거부됨(조언 판정만. 코디네이터가 기록된 해시와 거부 이유로 사용자에게 묻는다)
//   3은 쓰지 않는다. 다른 스크립트에서 3은 "중단"이다(소유자 결정 4-1).
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('run-reviewer', process.argv.slice(2));
}
