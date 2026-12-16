//! operator/handoff.mjs: 하달 이름과 그 하달이 가진 경로.
use crate::jsx::js_str;
use crate::policy::is_inside;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

fn base(run_dir: Option<&Value>) -> String {
    js_str(run_dir).replace('\\', "/").trim_end_matches('/').to_string()
}

fn check_handoff(handoff: Option<&Value>) -> Result<String, String> {
    let h = js_str(handoff);
    let ok = h.strip_prefix(['h', 'H']).is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| h.clone()).ok_or_else(|| format!("하달 이름이 올바르지 않습니다: {h}"))
}

/// handoffs/h<N> 폴더를 mkdir로 점유한다. 이미 있으면 다음 번호.
pub fn next_handoff(run_dir: &str) -> std::io::Result<String> {
    let parent = format!("{}/handoffs", base(Some(&Value::String(run_dir.into()))));
    fs::create_dir_all(Path::new(&parent))?;
    let mut n = 1u64;
    loop {
        match fs::create_dir(format!("{parent}/h{n}")) {
            Ok(()) => return Ok(format!("h{n}")),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

pub fn handoff_names(handoff: Option<&Value>, issue: Option<&Value>, run_dir: Option<&Value>) -> Result<Value, String> {
    let h = check_handoff(handoff)?;
    let r = base(run_dir);
    let issue = issue.filter(|v| !v.is_null()).map(|v| js_str(Some(v)));
    Ok(json!({
        "integrationBranch": format!("integration/{h}"),
        "issueBranch": issue.as_ref().map(|i| format!("{h}/issue-{i}")),
        "worktree": issue.as_ref().map(|i| format!("{r}/worktrees/{h}/issue-{i}")),
        "integrationFolder": format!("{r}/worktrees/{h}/integration"),
        "logDir": format!("{r}/logs/{h}"),
        "sessionFile": format!("{r}/handoffs/{h}/session.json"),
    }))
}

/// 해당 하달의 worktrees/<h>와 logs/<h> 안(또는 그 자체)이면 소유한다.
pub fn owns_path(handoff: Option<&Value>, p: Option<&Value>, run_dir: Option<&Value>) -> Result<bool, String> {
    let h = check_handoff(handoff)?;
    let r = base(run_dir);
    let p = js_str(p);
    Ok(is_inside(&p, &format!("{r}/worktrees/{h}")) || is_inside(&p, &format!("{r}/logs/{h}")))
}
