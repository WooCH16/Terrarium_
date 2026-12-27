//! operator/run-operator.mjs의 makeGhDeps: 지정 저장소의 이슈 읽기·쓰기. 하달 준비의 읽기는 GraphQL 한 번으로 모은다.
use super::background::ms_from_iso;
use super::exec::{env_get, exec_file, script_aware, Env, ExecError, Opts};
use super::github_flow::one_line;
use super::issue_body::{depends_unreadable, parse_depends_on, parse_team};
use super::launch::{fwd, tmp_dir};
use super::proven::{normalize_rest_comments, parse_paginated};
use super::protocol::{ensured_labels, NO_LABEL, REPORT_HEAD, STATES, VERDICT_HEAD};
use crate::jsx::{get, is_js_ws, js_str, js_trim, str_or_empty};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::LazyLock;

static REPO_SHAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("regex"));
static TOKEN_SHAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(gh[pousr]_|github_pat_)[A-Za-z0-9_]{16,}").expect("regex"));
static ISSUE_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/issues/([1-9][0-9]*)$").expect("regex"));
const GRAPHQL_ISSUE: &str = "number title state body url labels(first:100){pageInfo{hasNextPage} nodes{id name description color}} comments(first:100){pageInfo{hasNextPage} nodes{databaseId author{login __typename} body url createdAt updatedAt}}";

fn color(name: &str) -> &'static str {
    match name {
        "진행중" => "1D76DB",
        "리뷰대기" => "FBCA04",
        "허용됨" => "0E8A16",
        "미완료" => "D93F0B",
        "막힘" => "B60205",
        "거부목록" => "5319E7",
        "보류" => "C5DEF5",
        "반영됨" => "006B75",
        "대기" => "BFD4F2",
        "결정대기" => "F9D0C4",
        "결정필요" => "E99695",
        _ => "EDEDED",
    }
}

/// gh 호출. 실패하면 stdout·stderr까지 돌려준다.
pub struct GhExec {
    env: Env,
    timeout: Option<std::time::Duration>,
}
impl GhExec {
    pub fn new(env: Env) -> GhExec {
        GhExec { env, timeout: None }
    }
    fn command(&self) -> (String, Vec<String>) {
        match env_get(&self.env, "HARNESS_GH_BIN").filter(|c| !c.is_empty()) {
            Some(custom) => script_aware(custom),
            None => ("gh".into(), Vec::new()),
        }
    }
    pub fn raw(&self, args: &[String]) -> Result<String, ExecError> {
        let (file, mut full) = self.command();
        full.extend(args.iter().cloned());
        // 이슈 여러 개를 한 번에 읽으면 응답이 1MB를 넘을 수 있다
        exec_file(&file, &full, Opts { env: None, timeout: self.timeout, max_buffer: 16 * 1024 * 1024, ..Default::default() })
    }
    pub fn run(&self, args: &[&str]) -> Result<String, String> {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        self.raw(&args).map_err(|e| {
            let (file, prefix) = self.command();
            let all: Vec<String> = prefix.into_iter().chain(args.iter().cloned()).collect();
            format!("Command failed: {file} {}\n{}", all.join(" "), e.stderr)
        })
    }
}

/// 결과 보고서 뒤, 다음 보고서 전에 리뷰어 판정이 있는 보고서 수.
pub fn reviewed_reports(comments: &[Value]) -> usize {
    let heads: Vec<&str> = comments.iter().map(|c| get(c, "body").and_then(Value::as_str).map(|b| b.trim_start_matches(is_js_ws)).unwrap_or("")).collect();
    heads.iter().enumerate().filter(|(_, h)| h.starts_with(REPORT_HEAD)).filter(|(i, _)| heads[i + 1..].iter().take_while(|h| !h.starts_with(REPORT_HEAD)).any(|h| h.starts_with(VERDICT_HEAD))).count()
}

/// Date.parse(ISO 8601). 읽지 못하면 None(원본의 NaN).
pub fn date_parse(v: Option<&Value>) -> Option<i64> {
    let s = v.and_then(Value::as_str)?;
    let (body, offset) = if let Some(b) = s.strip_suffix('Z') {
        (b, 0)
    } else {
        let at = s.len().checked_sub(6)?;
        let (b, z) = (s.get(..at)?, s.get(at..)?);
        let sign = match &z[..1] {
            "+" => 1,
            "-" => -1,
            _ => return None,
        };
        (b, sign * (z.get(1..3)?.parse::<i64>().ok()? * 60 + z.get(4..6)?.parse::<i64>().ok()?) * 60_000)
    };
    let (main, fraction) = body.split_once('.').unwrap_or((body, ""));
    let millis: String = fraction.chars().chain(std::iter::repeat('0')).take(3).collect();
    ms_from_iso(&format!("{main}.{millis}Z")).map(|t| t - offset)
}

fn sort_comments(comments: &mut [Value]) {
    comments.sort_by(|a, b| {
        let by_time = match (date_parse(a.get("createdAt")), date_parse(b.get("createdAt"))) {
            (Some(x), Some(y)) => x.cmp(&y),
            _ => std::cmp::Ordering::Equal,
        };
        let id = |v: &Value| v.get("id").and_then(Value::as_f64);
        by_time.then_with(|| id(a).zip(id(b)).map(|(x, y)| x.total_cmp(&y)).unwrap_or(std::cmp::Ordering::Equal))
    });
}

fn array<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    get(v, key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

pub struct GhDeps {
    repo: String,
    exec: GhExec,
    cache: HashMap<u64, Value>,
    repo_labels: Option<HashMap<String, Value>>,
    failures: Vec<Value>,
    after_session: bool,
}

impl GhDeps {
    /// gh 호출에 시간 제한을 둔다(합치기·올리기 스크립트의 ghExec)
    pub fn with_timeout(repo: &str, env: Env, timeout: std::time::Duration) -> GhDeps {
        let mut deps = GhDeps::new(repo, env);
        deps.exec.timeout = Some(timeout);
        deps
    }

    pub fn new(repo: &str, env: Env) -> GhDeps {
        GhDeps { repo: repo.to_string(), exec: GhExec::new(env), cache: HashMap::new(), repo_labels: None, failures: Vec::new(), after_session: false }
    }
    fn view(&self, n: u64, fields: &str) -> Result<Value, String> {
        let out = self.exec.run(&["issue", "view", &n.to_string(), "--repo", &self.repo, "--json", fields])?;
        serde_json::from_str(&out).map_err(|e| e.to_string())
    }
    fn read(&mut self, n: u64) -> Result<Value, String> {
        if let Some(v) = self.cache.get(&n) {
            return Ok(v.clone());
        }
        let v = self.view(n, "number,title,state,labels,comments,url,body")?;
        self.cache.insert(n, v.clone());
        Ok(v)
    }
    fn failed(&mut self, reason: &str, issues: &[u64]) {
        if !issues.is_empty() {
            let when = if self.after_session { "after-session" } else { "prep" };
            self.failures.push(json!({ "when": when, "reason": reason, "issues": issues }));
        }
    }
    pub fn refresh(&mut self) {
        self.cache.clear();
        self.repo_labels = None;
        self.after_session = true;
    }
    pub fn prefetch_failures(&self) -> Vec<Value> {
        self.failures.clone()
    }

    pub fn prefetch(&mut self, numbers: &[u64]) {
        let mut ns: Vec<u64> = Vec::new();
        for &n in numbers {
            if n > 0 && !self.cache.contains_key(&n) && !ns.contains(&n) {
                ns.push(n);
            }
        }
        if ns.is_empty() {
            return;
        }
        if !REPO_SHAPE.is_match(&self.repo) {
            return self.failed("designatedRepo가 owner/name 모양이 아님", &ns);
        }
        let (owner, name) = self.repo.split_once('/').expect("모양 확인");
        let parts: Vec<String> = ns.iter().map(|n| format!("i{n}:issue(number:{n}){{{GRAPHQL_ISSUE}}}")).collect();
        let query = format!("query($owner:String!,$name:String!){{repository(owner:$owner,name:$name){{labels(first:100){{pageInfo{{hasNextPage}} nodes{{name color description}}}} {}}}}}", parts.join(" "));
        let args: Vec<String> = ["api", "graphql", "-f", &format!("query={query}"), "-f", &format!("owner={owner}"), "-f", &format!("name={name}")].iter().map(|a| a.to_string()).collect();
        // 일부 번호를 못 읽으면 gh는 읽힌 값을 stdout에 쓰고도 실패 코드로 끝난다
        let (out, error) = match self.exec.raw(&args) {
            Ok(out) => (out, None),
            Err(e) => {
                let first = e.stderr.split('\n').map(js_trim).find(|l| !l.is_empty()).map(str::to_string);
                let why = first.or_else(|| e.code.map(str::to_string)).unwrap_or_else(|| "알 수 없는 오류".into());
                (e.stdout, Some(one_line(&TOKEN_SHAPE.replace_all(&format!("gh 실패: {why}"), "***"))))
            }
        };
        let found = serde_json::from_str::<Value>(&out).ok().and_then(|v| v.get("data").and_then(|d| d.get("repository")).cloned()).filter(|r| r.is_object() || r.is_array());
        let Some(found) = found else { return self.failed(error.as_deref().unwrap_or("응답을 읽을 수 없음"), &ns) };
        let complete = |v: &Value| v.get("pageInfo").and_then(|p| p.get("hasNextPage")) == Some(&Value::Bool(false));
        let more = |v: Option<&Value>| v.and_then(|v| v.get("pageInfo")).and_then(|p| p.get("hasNextPage")) == Some(&Value::Bool(true));
        if let Some(labels) = found.get("labels").filter(|l| complete(l) && l.get("nodes").is_some_and(Value::is_array)) {
            self.repo_labels = Some(array(labels, "nodes").iter().filter_map(|l| l.get("name").and_then(Value::as_str).map(|n| (n.to_string(), l.clone()))).collect());
        }
        let (mut missing, mut too_many) = (Vec::new(), Vec::new());
        for &n in &ns {
            let issue = found.get(format!("i{n}"));
            let (labels, comments) = (issue.and_then(|i| i.get("labels")), issue.and_then(|i| i.get("comments")));
            if more(labels) || more(comments) {
                too_many.push(n);
                continue;
            }
            let (Some(issue), true, true) = (issue.filter(|i| i.is_object()), labels.is_some_and(complete), comments.is_some_and(complete)) else {
                missing.push(n);
                continue;
            };
            let mut rest: Vec<Value> = array(&issue["comments"], "nodes")
                .iter()
                .filter(|c| c.is_object() || c.is_array())
                .map(|c| {
                    let login = match c.get("author").filter(|a| !a.is_null()) {
                        Some(a) => format!("{}{}", js_str(a.get("login")), if a.get("__typename").and_then(Value::as_str) == Some("Bot") { "[bot]" } else { "" }),
                        None => "ghost".into(),
                    };
                    json!({ "id": c.get("databaseId"), "author": { "login": login }, "body": c.get("body"), "url": c.get("url"), "createdAt": c.get("createdAt"), "updatedAt": c.get("updatedAt") })
                })
                .collect();
            sort_comments(&mut rest);
            let plain: Vec<Value> = rest.iter().map(|c| json!({ "body": c["body"], "url": c["url"], "createdAt": c["createdAt"], "author": c["author"] })).collect();
            let labels: Vec<Value> = array(&issue["labels"], "nodes").iter().filter(|l| crate::jsx::truthy(Some(l))).cloned().collect();
            self.cache.insert(n, json!({ "number": issue["number"], "title": issue["title"], "state": issue["state"], "body": issue["body"], "url": issue["url"], "labels": labels, "comments": plain, "restComments": rest }));
        }
        self.failed(error.as_deref().unwrap_or("응답에 이슈가 없음"), &missing);
        self.failed("라벨·댓글이 100개를 넘음", &too_many);
    }

    /// 상태·취소·결정필요 라벨이 같은 색·설명으로 있게 한다.
    pub fn ensure_labels(&mut self) -> Result<(), String> {
        let mut have = self.repo_labels.take();
        if have.is_none() {
            let list = self.exec.run(&["label", "list", "--repo", &self.repo, "--limit", "200", "--json", "name,color,description"]).ok().and_then(|o| serde_json::from_str::<Value>(&o).ok());
            if let Some(Value::Array(list)) = list {
                have = Some(list.iter().filter_map(|l| l.get("name").and_then(Value::as_str).map(|n| (n.to_string(), l.clone()))).collect());
            }
        }
        for name in ensured_labels() {
            let description = if STATES.contains(&name) { format!("하네스 상태: {name}") } else { format!("하네스: {name}") };
            let current = have.as_ref().and_then(|h| h.get(name));
            if current.is_some_and(|c| str_or_empty(c.get("color")).to_lowercase() == color(name).to_lowercase() && str_or_empty(c.get("description")) == description) {
                continue;
            }
            self.exec.run(&["label", "create", name, "--repo", &self.repo, "--force", "--color", color(name), "--description", &description])?;
        }
        Ok(())
    }

    fn state_label(n: u64, data: &Value) -> Result<String, String> {
        let found: Vec<&str> = array(data, "labels").iter().filter_map(|l| l.get("name").and_then(Value::as_str)).filter(|name| STATES.contains(name)).collect();
        if found.len() > 1 {
            return Err(format!("이슈 #{n}의 상태 라벨이 둘 이상입니다({}개).", found.len()));
        }
        Ok(found.first().copied().unwrap_or(NO_LABEL).to_string())
    }
    fn report_count(data: &Value) -> usize {
        array(data, "comments").iter().filter(|c| c.get("body").and_then(Value::as_str).is_some_and(|b| b.starts_with(REPORT_HEAD))).count()
    }
    pub fn fetch_issue(&mut self, n: u64) -> Result<Value, String> {
        let data = self.read(n)?;
        let state = Self::state_label(n, &data)?;
        let report = array(&data, "comments").iter().rev().find(|c| c.get("body").and_then(Value::as_str).is_some_and(|b| b.starts_with(REPORT_HEAD)));
        let url = report.and_then(|r| r.get("url")).filter(|u| crate::jsx::truthy(Some(u))).or_else(|| data.get("url")).cloned();
        Ok(json!({ "state": state, "url": url }))
    }
    pub fn count_reports(&mut self, n: u64) -> Result<usize, String> {
        Ok(Self::report_count(&self.read(n)?))
    }
    pub fn count_reviewed(&mut self, n: u64) -> Result<usize, String> {
        let data = self.read(n)?;
        Ok(reviewed_reports(array(&data, "comments")))
    }
    pub fn depends_unreadable(&mut self, n: u64) -> Result<bool, String> {
        Ok(depends_unreadable(&str_or_empty(self.read(n)?.get("body"))))
    }
    pub fn fetch_depends_on(&mut self, n: u64) -> Result<Vec<u64>, String> {
        Ok(parse_depends_on(&str_or_empty(self.read(n)?.get("body"))).unwrap_or_default())
    }
    pub fn fetch_team(&mut self, n: u64) -> Result<Option<&'static str>, String> {
        Ok(parse_team(&str_or_empty(self.read(n)?.get("body"))))
    }
    /// 본문·라벨·댓글(수정 시각 포함)
    pub fn fetch_issue_data(&mut self, n: u64) -> Result<Value, String> {
        let mut data = self.read(n)?;
        if let Some(rest) = data.as_object_mut().and_then(|o| o.shift_remove("restComments")) {
            data["number"] = json!(n);
            data["comments"] = rest;
            return Ok(data);
        }
        let out = self.exec.run(&["api", &format!("repos/{}/issues/{n}/comments?per_page=100", self.repo), "--paginate"])?;
        let mut comments = normalize_rest_comments(&parse_paginated(&out)?);
        sort_comments(&mut comments);
        data["number"] = json!(n);
        data["comments"] = Value::Array(comments);
        Ok(data)
    }
    /// 뺄 라벨은 그 순간 새로 읽은 것으로 정한다.
    pub fn set_state(&mut self, n: u64, state: &str) -> Result<(), String> {
        let data = self.view(n, "labels")?;
        let remove: Vec<String> = array(&data, "labels").iter().filter_map(|l| l.get("name").and_then(Value::as_str)).filter(|name| STATES.contains(name) && *name != state).map(str::to_string).collect();
        let number = n.to_string();
        let mut args = vec!["issue", "edit", &number, "--repo", &self.repo, "--add-label", state];
        for l in &remove {
            args.extend(["--remove-label", l]);
        }
        self.exec.run(&args)?;
        self.cache.remove(&n);
        Ok(())
    }
    fn with_body_file<T>(body: &str, env: &Env, f: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
        let dir = format!("{}/run-operator-{}-{}", fwd(&tmp_dir(env)), std::process::id(), super::sys::now_ms());
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = format!("{dir}/body.md");
        let result = std::fs::write(&file, body).map_err(|e| e.to_string()).and_then(|()| f(&file));
        let _ = std::fs::remove_dir_all(&dir);
        result
    }
    pub fn create_issue(&mut self, title: &str, body: &str, labels: &[String]) -> Result<u64, String> {
        let env: Env = std::env::vars().collect();
        Self::with_body_file(body, &env, |file| {
            let mut args = vec!["issue", "create", "--repo", &self.repo, "--title", title, "--body-file", file];
            for l in labels {
                args.extend(["--label", l]);
            }
            let out = self.exec.run(&args)?;
            let url = js_trim(&out).split(is_js_ws).filter(|s| !s.is_empty()).next_back().unwrap_or("").to_string();
            ISSUE_URL.captures(&url).and_then(|c| c[1].parse().ok()).ok_or_else(|| format!("gh issue create가 이슈 주소를 돌려주지 않았습니다: {}", one_line(&url)))
        })
    }
    pub fn comment(&mut self, n: u64, body: &str) -> Result<(), String> {
        let env: Env = std::env::vars().collect();
        Self::with_body_file(body, &env, |file| self.exec.run(&["issue", "comment", &n.to_string(), "--repo", &self.repo, "--body-file", file]))?;
        self.cache.remove(&n);
        Ok(())
    }
}
