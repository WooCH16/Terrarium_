//! operator/protocol.mjs: 기계가 읽는 한국어 문자열. 한 글자라도 다르면 판정·합치기·라우팅이 틀어진다.
pub const STATES: [&str; 10] = ["진행중", "리뷰대기", "허용됨", "미완료", "막힘", "거부목록", "보류", "반영됨", "대기", "결정대기"];
pub const CANCEL_LABEL: &str = "취소";
pub const DECISION_LABEL: &str = "결정필요";
pub const FIX_SELF: &str = "[스스로 고침]";
pub const FIX_OWNER: &str = "[사용자 결정]";
pub const DECISION_LINKS_HEAD: &str = "## 결정 이슈";
pub const OWNER_DECISION_HEAD: &str = "## 사용자 결정";
pub const ORIGIN_ISSUE: &str = "원래 이슈";
pub const NO_LABEL: &str = "라벨 없음";
pub const REPORT_HEAD: &str = "## 결과 보고서";
pub const REPORT_SECTIONS: [&str; 4] = ["기준별 충족 여부", "근거 위치", "변경 요약", "남은 문제"];
pub const REPORT_TABLE: [&str; 3] = ["기준", "충족", "근거 위치"];
pub const VERDICT_HEAD: &str = "## 리뷰어 판정";
pub const VERDICT_ALLOW: &str = "## 리뷰어 판정: 허용";
pub const VERDICT_REJECT: &str = "## 리뷰어 판정: 거부";
pub const ALLOWED_COMMIT: &str = "허용된 커밋";
pub const REVIEWER_MODEL: &str = "리뷰어 모델";
pub const CHECK_HEAD: &str = "## 코디네이터 대조 결과";
pub const CI_HEAD: &str = "## CI 결과";
pub const REBUILD_HEAD: &str = "## 통합 브랜치 다시 만듦";
pub const TRAIN_RESULT_MARK: &str = "HARNESS_TRAIN_RESULT";
pub const WORKER_MODEL: &str = "워커 모델";
pub const ACTUAL_WORKER_MODEL: &str = "실제 워커 모델";
pub const ISSUE_KIND: &str = "유형";
pub const DIFFICULTY: &str = "난이도";
pub const PUBLIC_OK: &str = "공개 가능";
pub const RESULT_FIELDS: [&str; 4] = ["이슈 번호", "변경 요약", "테스트 명령과 결과", "커밋 해시"];
/// report.mjs의 ENSURED_LABELS: 상태 라벨 + 취소 + 결정필요
pub fn ensured_labels() -> Vec<&'static str> {
    STATES.iter().copied().chain([CANCEL_LABEL, DECISION_LABEL]).collect()
}
