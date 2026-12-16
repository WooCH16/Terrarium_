//! operator/result-draft.mjs: 결과 보고서 초안. 사실 칸은 워커 기록과 git으로 증명되는 값만 채운다.
use crate::jsx::{get, js_str, js_trim, utf16_prefix};
use crate::port::exec::{exec_file, Env, Opts};
use crate::port::host::Host;
use crate::port::jev_review::issue_criteria;
use crate::port::launch::fwd;
use crate::port::protocol::{ACTUAL_WORKER_MODEL, REPORT_HEAD, REPORT_SECTIONS, REPORT_TABLE};
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::LazyLock;

static FULL_SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{40}$").expect("regex"));
static HANDOFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^h[1-9][0-9]{0,8}$").expect("regex"));
static ISSUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[1-9][0-9]{0,8}$").expect("regex"));

fn sha(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).filter(|s| FULL_SHA.is_match(s)).map(str::to_string)
}

type Git<'a> = &'a mut dyn FnMut(&[&str]) -> Result<String, String>;

struct Facts {
    requested: Option<String>,
    model: Option<String>,
    reason: Option<String>,
    attempts: Option<i64>,
    done: bool,
    files: Option<Vec<String>>,
    main_start: Option<String>,
    main_now: Option<String>,
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l))
}

fn facts_from(events: &[Value], issue: u64, commit: Option<&str>, git: Git) -> Option<Facts> {
    let is = |e: &Value, kind: &str| get(e, "issue").and_then(Value::as_f64) == Some(issue as f64) && get(e, "event").and_then(Value::as_str) == Some(kind);
    let starts: Vec<&Value> = events.iter().filter(|e| is(e, "start")).collect();
    let ends: Vec<&Value> = events.iter().filter(|e| is(e, "end")).collect();
    let (first, last, end) = (*starts.first()?, *starts.last()?, *ends.last()?);
    let text = |v: &Value, k: &str| get(v, k).and_then(Value::as_str).map(str::to_string);
    let requested = text(last, "requestedModel");
    let model = text(end, "model").or_else(|| text(last, "model"));
    let reason = if requested.as_deref().is_some_and(|r| !r.is_empty()) && requested == model {
        Some("대체 없음".to_string())
    } else {
        text(last, "replacedReason").filter(|r| !r.is_empty()).map(|r| format!("대체 사유: {r}"))
    };
    let counts: Vec<Option<i64>> = ends.iter().map(|e| get(e, "attempts").and_then(Value::as_f64).filter(|n| n.fract() == 0.0 && *n >= 0.0).map(|n| n as i64)).collect();
    let attempts = counts.iter().all(Option::is_some).then(|| counts.iter().flatten().sum());
    let main_now = git(&["rev-parse", "--verify", "refs/heads/main"]).ok().filter(|h| FULL_SHA.is_match(h));
    let files = match (commit.filter(|c| !c.is_empty()), sha(get(first, "baseCommit"))) {
        (Some(c), Some(base)) => git(&["diff", "--name-only", "--no-renames", &base, c]).ok().map(|out| lines(&out).map(|l| js_trim(l).to_string()).filter(|l| !l.is_empty()).collect()),
        _ => None,
    };
    let main_start = events.iter().filter(|e| get(e, "event").and_then(Value::as_str) == Some("start")).find_map(|e| sha(get(e, "mainBefore")));
    Some(Facts { requested, model, reason, attempts, done: get(end, "status").and_then(Value::as_str) == Some("완료"), files, main_start, main_now })
}

fn fact_lines(f: Option<&Facts>) -> Vec<String> {
    let Some(f) = f else {
        return vec![
            "- 모델: <지정 모델> → <실제 모델> (대체 사유: run-worker 출력의 replacedReason, 없으면 \"대체 없음\")".into(),
            format!("- {ACTUAL_WORKER_MODEL}: <run-worker 출력의 model 값>"),
            "- 시도 횟수: <워커 시도 횟수>, 막힘 사유: <없으면 \"없음\">".into(),
            "- 사후 검사 자료: <변경 파일 목록, 하달 시작과 지금의 main 해시, 오퍼레이터 편집 여부>".into(),
        ];
    };
    let v = |x: &Option<String>, hole: &str| x.clone().unwrap_or_else(|| hole.to_string());
    let files = match &f.files {
        None => "<변경 파일 목록>".to_string(),
        Some(l) if l.is_empty() => "없음".to_string(),
        Some(l) => l.join(", "),
    };
    vec![
        format!("- 모델: {} → {} ({})", v(&f.requested, "<지정 모델>"), v(&f.model, "<실제 모델>"), v(&f.reason, "대체 사유: <run-worker 출력의 replacedReason>")),
        format!("- {ACTUAL_WORKER_MODEL}: {}", v(&f.model, "<run-worker 출력의 model 값>")),
        format!("- 시도 횟수: {}, 막힘 사유: {}", f.attempts.map(|n| n.to_string()).unwrap_or_else(|| "<워커 시도 횟수>".into()), if f.done { "없음" } else { "<막힘 사유>" }),
        format!("- 사후 검사 자료: 변경 파일 {files}; main 하달 시작 {}, 지금 {}; 오퍼레이터 편집 여부: <있음 또는 없음>", v(&f.main_start, "<해시>"), v(&f.main_now, "<해시>")),
    ]
}

fn draft_text(criteria: &[String], commit: Option<&str>, facts: Option<&Facts>) -> String {
    let mut out = vec![
        REPORT_HEAD.to_string(),
        format!("커밋 해시: {}", commit.unwrap_or("없음")),
        String::new(),
        format!("### {}", REPORT_SECTIONS[0]),
        format!("| {} |", REPORT_TABLE.join(" | ")),
        "|---|---|---|".into(),
    ];
    out.extend(criteria.iter().map(|c| format!("| {} | <충족 또는 미충족> | <파일:줄, 테스트 이름, 명령과 결과> |", c.replace('|', "\\|"))));
    out.extend([String::new(), format!("### {}", REPORT_SECTIONS[2]), "<무엇을 바꿨나, 합친 커밋>".into(), String::new(), "### 사실 칸".into()]);
    out.extend(fact_lines(facts));
    out.extend([String::new(), format!("### {}", REPORT_SECTIONS[3]), "<없으면 \"없음\">".into(), String::new()]);
    out.join("\n")
}

pub fn main(argv: &[String], env: &Env, host: &mut dyn Host) -> Result<i32, String> {
    let fail = |host: &mut dyn Host, m: String| {
        host.write(&format!("오류: {m}"));
        Ok(2)
    };
    let ok = matches!(argv, [a, h, b, i] if a == "--handoff" && b == "--issue" && HANDOFF.is_match(h) && ISSUE.is_match(i));
    if !ok {
        return fail(host, "사용법: node result-draft.mjs --handoff h<N> --issue <번호>".into());
    }
    let (handoff, issue) = (argv[1].clone(), argv[3].parse::<u64>().expect("확인한 숫자"));
    let run = super::run_dir(env);
    if !Path::new(&format!("{run}/harness.json")).exists() {
        return fail(host, format!("실행 폴더에 harness.json이 없습니다: {run}"));
    }
    let config = super::read_json(&format!("{run}/harness.json"))?;
    let body = if host.injected("fetchBody") {
        host.call("fetchBody", json!([issue])).map_err(|e| e.message)
    } else {
        super::gh_exec(env, "gh", &["issue", "view", &issue.to_string(), "--repo", &js_str(config.get("designatedRepo")), "--json", "body"])
            .and_then(|out| serde_json::from_str::<Value>(&out).map_err(|e| e.to_string()))
            .map(|v| v.get("body").cloned().unwrap_or(Value::Null))
    };
    let body = match body {
        Ok(b) => b,
        Err(e) => return fail(host, format!("이슈 #{issue}을 읽지 못했습니다: {}", utf16_prefix(&e, 200))),
    };
    let criteria = issue_criteria(&crate::jsx::str_or_empty(Some(&body))).filter(|c| !c.is_empty());
    let Some(criteria) = criteria else { return fail(host, format!("이슈 #{issue}에 완료 기준 표(| 기준 | 확인 방법 |)가 없습니다.")) };

    let memo = fwd(&js_str(config.get("targetProject")));
    let mut git = |args: &[&str]| -> Result<String, String> {
        if host.injected("git") {
            return host.call("git", json!([args])).map(|v| js_str(Some(&v))).map_err(|e| e.message);
        }
        let mut full = vec!["-C".to_string(), memo.clone()];
        full.extend(args.iter().map(|a| a.to_string()));
        exec_file("git", &full, Opts::default()).map(|o| js_trim(&o).to_string()).map_err(|e| e.stderr)
    };
    let branch = format!("refs/heads/{handoff}/issue-{issue}");
    // 브랜치 끝이 main이나 다른 이슈 브랜치 끝과 같으면 워커가 커밋을 못 낸 것이다
    let commit = (|| -> Result<Option<String>, String> {
        let commit = git(&["rev-parse", "--verify", &branch])?;
        let others = git(&["for-each-ref", "--format=%(objectname)", "refs/heads/main", &format!("refs/heads/{handoff}/")])?;
        let own = git(&["rev-parse", "--verify", &branch])?;
        let same = lines(&others).filter(|h| !h.is_empty() && *h == own).count() > 1;
        Ok((!(same || git(&["rev-parse", "--verify", "refs/heads/main"])? == commit)).then_some(commit))
    })();
    // 확인 중에 실패하면 읽은 커밋 값이 남는다(원본과 같다): 첫 읽기가 실패했을 때만 없음
    let commit = match commit {
        Ok(c) => c,
        Err(_) => git(&["rev-parse", "--verify", &branch]).ok(),
    };
    let dir = format!("{}/.drafts", fwd(&js_str(config.get("issuesClone"))));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = format!("{dir}/result-{issue}-{handoff}.md");
    let events: Vec<Value> = std::fs::read(format!("{run}/handoffs/{handoff}/workers.jsonl"))
        .map(|b| lines(&String::from_utf8_lossy(&b)).filter(|l| !l.is_empty()).map(|l| serde_json::from_str(l).unwrap_or(Value::Null)).collect())
        .unwrap_or_default();
    let facts = facts_from(&events, issue, commit.as_deref(), &mut git);
    std::fs::write(&file, draft_text(&criteria, commit.as_deref(), facts.as_ref())).map_err(|e| e.to_string())?;
    host.write(&file);
    Ok(0)
}
