//! 명령이 쓰는 이슈 읽기·쓰기: 시험이 넣은 가짜(호스트) 또는 실제 gh 배선.
//! 원본처럼 fetchIssue와 setState가 둘 다 주입되면 그쪽을 쓰고, 그때는 주입된 것만 "있는" 기능이다.
use crate::port::exec::Env;
use crate::port::gh_deps::GhDeps;
use crate::port::host::Host;
use serde_json::{json, Value};

pub enum Issues {
    Injected,
    Real(Box<GhDeps>),
}

fn number(v: &Value) -> usize {
    v.as_f64().unwrap_or(0.0) as usize
}

impl Issues {
    pub fn new(host: &dyn Host, repo: &str, env: &Env) -> Issues {
        if host.injected("fetchIssue") && host.injected("setState") {
            Issues::Injected
        } else {
            Issues::Real(Box::new(GhDeps::new(repo, env.clone())))
        }
    }
    pub fn has(&self, host: &dyn Host, name: &str) -> bool {
        match self {
            Issues::Injected => host.injected(name),
            Issues::Real(_) => true,
        }
    }
    pub fn prefetch(&mut self, host: &mut dyn Host, numbers: &[u64]) -> Result<(), String> {
        match self {
            Issues::Real(g) => g.prefetch(numbers),
            Issues::Injected if host.injected("prefetch") => {
                host.call("prefetch", json!([numbers]))?;
            }
            Issues::Injected => {}
        }
        Ok(())
    }
    pub fn prefetch_failures(&self, host: &mut dyn Host) -> Vec<Value> {
        match self {
            Issues::Real(g) => g.prefetch_failures(),
            Issues::Injected if host.injected("prefetchFailures") => host.call("prefetchFailures", json!([])).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default(),
            Issues::Injected => Vec::new(),
        }
    }
    pub fn refresh(&mut self, host: &mut dyn Host) -> Result<(), String> {
        match self {
            Issues::Real(g) => g.refresh(),
            Issues::Injected if host.injected("refresh") => {
                host.call("refresh", json!([]))?;
            }
            Issues::Injected => {}
        }
        Ok(())
    }
    pub fn ensure_labels(&mut self, host: &mut dyn Host) -> Result<(), String> {
        match self {
            Issues::Real(g) => g.ensure_labels(),
            Issues::Injected => {
                if host.injected("ensureLabels") {
                    host.call("ensureLabels", json!([]))?;
                }
                Ok(())
            }
        }
    }
    pub fn fetch_issue(&mut self, host: &mut dyn Host, n: u64) -> Result<Value, String> {
        match self {
            Issues::Real(g) => g.fetch_issue(n),
            Issues::Injected => Ok(host.call("fetchIssue", json!([n]))?),
        }
    }
    pub fn count_reports(&mut self, host: &mut dyn Host, n: u64) -> Result<usize, String> {
        match self {
            Issues::Real(g) => g.count_reports(n),
            Issues::Injected => Ok(number(&host.call("countReports", json!([n]))?)),
        }
    }
    pub fn count_reviewed(&mut self, host: &mut dyn Host, n: u64) -> Result<usize, String> {
        match self {
            Issues::Real(g) => g.count_reviewed(n),
            Issues::Injected => Ok(number(&host.call("countReviewed", json!([n]))?)),
        }
    }
    /// 의존 칸을 읽지 못하는가. 시험이 넣은 가짜는 본문이 없어 늘 읽힌 것으로 본다.
    pub fn depends_unreadable(&mut self, n: u64) -> Result<bool, String> {
        match self {
            Issues::Real(g) => g.depends_unreadable(n),
            Issues::Injected => Ok(false),
        }
    }
    pub fn fetch_depends_on(&mut self, host: &mut dyn Host, n: u64) -> Result<Vec<u64>, String> {
        match self {
            Issues::Real(g) => g.fetch_depends_on(n),
            Issues::Injected => Ok(host.call("fetchDependsOn", json!([n]))?.as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default()),
        }
    }
    pub fn fetch_team(&mut self, host: &mut dyn Host, n: u64) -> Result<Option<String>, String> {
        match self {
            Issues::Real(g) => Ok(g.fetch_team(n)?.map(str::to_string)),
            Issues::Injected => Ok(host.call("fetchTeam", json!([n]))?.as_str().map(str::to_string)),
        }
    }
    pub fn fetch_issue_data(&mut self, host: &mut dyn Host, n: u64) -> Result<Value, String> {
        match self {
            Issues::Real(g) => g.fetch_issue_data(n),
            Issues::Injected => Ok(host.call("fetchIssueData", json!([n]))?),
        }
    }
    pub fn set_state(&mut self, host: &mut dyn Host, n: u64, state: &str) -> Result<(), String> {
        match self {
            Issues::Real(g) => g.set_state(n, state),
            Issues::Injected => {
                host.call("setState", json!([n, state]))?;
                Ok(())
            }
        }
    }
    pub fn create_issue(&mut self, host: &mut dyn Host, title: &str, body: &str, labels: &[String]) -> Result<u64, String> {
        match self {
            Issues::Real(g) => g.create_issue(title, body, labels),
            Issues::Injected => Ok(number(&host.call("createIssue", json!([{ "title": title, "body": body, "labels": labels }]))?) as u64),
        }
    }
    pub fn comment(&mut self, host: &mut dyn Host, n: u64, body: &str) -> Result<(), String> {
        match self {
            Issues::Real(g) => g.comment(n, body),
            Issues::Injected => {
                host.call("comment", json!([n, body]))?;
                Ok(())
            }
        }
    }
}

/// 시험이 넣을 수 있는 이슈 쪽 가짜의 이름
pub const NAMES: [&str; 14] = ["fetchIssue", "setState", "prefetch", "prefetchFailures", "refresh", "ensureLabels", "countReports", "countReviewed", "fetchDependsOn", "fetchTeam", "fetchIssueData", "createIssue", "comment", "exec"];
