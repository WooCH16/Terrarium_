// 결정 8-32: 허용된 이슈 브랜치·통합 브랜치를 대상 저장소 원격에 올리고, GitHub Actions가 연 PR과 CI 결과를 기다려 읽는다.
// 사용법: node push-branch.mjs --branch <h<N>/issue-<번호> | integration/h<N>>. 코디네이터가 리뷰어 허용 뒤에 부른다(훅이 이 모양만 허용한다).
// - 이슈 브랜치: 그 이슈의 허용 판정 해시가 브랜치 끝과 같을 때만 올린다. 원격에 통합 브랜치가 없으면 이슈 PR의 대상이 될
//   시작점(main과 통합 브랜치가 갈라진 곳)을 먼저 integration/h<N>으로 올린다. 이슈 PR은 integration/h<N>으로 간다.
// - 통합 브랜치: 통합 브랜치에 합쳐진 이 하달의 이슈가 모두 허용됐고, 그 밖의 커밋은 병합 커밋뿐일 때 올린다. 하달 PR은 main으로 간다.
//   허용과 반려(거부 판정, 미완료·거부목록·막힘)가 섞였으면(결정 8-35) 통합 브랜치를 허용된 이슈만으로 다시 만든다: 시작점(main과 갈라진 곳)에서
//   허용된 이슈 브랜치를 의존 순서대로 합치기 어댑터와 같은 배관 병합(merge-tree + commit-tree)으로 합친다. 반려된 이슈에 기대거나(의존 절) 그 커밋을 품은
//   허용된 이슈도 뺀다(대기로 두고 반려된 이슈와 함께 새 하달로). 반려된 이슈는 미완료 그대로다(재작업은 코디네이터가 새 하달로, 재작업 한도 안).
//   판정 전 이슈가 섞여 있으면 다시 만들지 않고 거부한다(종료 코드 2). 다시 만든 기록은 handoffs/h<N>/rebuilt.json에 남는다.
// - 강제 push는 하나만 한다: 이 스크립트가 다시 만든 integration/h<N>을, 원격 끝이 rebuilt.json에 적힌 옛 끝일 때 --force-with-lease=<그 끝>으로.
//   main, train/*, 다른 브랜치는 올리지 않는다(정규식이 막는다). PR은 Actions가 연다. 이 스크립트는 gh pr을 읽기만 한다.
// - CI가 실패하면 관련 이슈를 미완료로 두고 CI 결과 댓글을 남긴다(재작업은 코디네이터가 새 하달로 시킨다. 다음 보고서가 판정받으면 재작업 한도에 센다).
// 출력: JSON 한 줄 { branch, sha, pushed, pr, ci, checks, failed, issues, rebuilt, reason }. 오류는 stderr에 `오류:` 한 줄.
//   rebuilt: 다시 만든 통합 브랜치면 { from, to, kept, returned: [{ issue, reason }], held: [{ issue, reason }] }, 아니면 null.
// 종료 코드: 0 CI 통과, 1 CI 실패(재작업), 2 설정·인자·검사 실패(올리지 않음), 4 대상 원격·워크플로 없음(로컬 흐름, CI 없음), 5 기다림 한도 초과, 8 분리 실행 진행 중.
// 진입 파일: 실행은 하네스 실행 파일(Rust)이 한다. 실행 파일이 없으면 닫힌다(결정 8-77). Node 구현은 제품 폴더 밖 scripts/parity/oracle/에 시험 기준으로만 있다.
import { pathToFileURL } from 'node:url';
import { runNative } from '../native.mjs';

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = runNative('push-branch', process.argv.slice(2));
}
