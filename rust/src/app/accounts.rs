//! 설정 화면의 계정 탭: 로그인 상태 읽기, 로그인 창에서 돌릴 스크립트, 앱을 켠 뒤 깐 프로그램을 찾는 PATH.
use super::services::{run_agy, Call, Out};
use crate::jsx::js_trim;
use crate::port::agy::{signed_in, SignedIn, LOGIN_STATUS};
use crate::port::exec::Env;
use crate::port::launch::tmp_dir;
use crate::port::model_exec::launcher;
use serde_json::{json, Map, Value};
use std::time::Duration;

/// 앱이 대신 까는 Pi. CI가 시험하는 버전(.github/ci-tools/package.json)과 같게 둔다.
pub const PI_PACKAGE: &str = "@earendil-works/pi-coding-agent@1.12.0";
/// 화면의 줄. pi는 계정이 아니라 Antigravity·Meta·OpenCode 워커가 쓰는 프로그램이다.
pub const IDS: [&str; 5] = ["claude", "gh", "agy", "pi-meta", "pi"];

pub struct Ask<'a> {
    pub env: &'a Env,
    /// 앱에 넣어 둔 API 키
    pub keys: &'a [(String, String)],
    pub exec: &'a (dyn Fn(Call) -> Out + Sync),
}

fn missing() -> Value {
    json!({ "installed": false, "ok": false, "name": null, "why": null })
}
fn yes(name: Option<String>) -> Value {
    json!({ "installed": true, "ok": true, "name": name, "why": null })
}
/// why가 없으면 로그인하지 않은 것, 있으면 읽지 못한 것이다. 둘을 섞으면 네트워크가 끊긴 때에 다시 로그인하게 된다.
fn no(why: Option<&str>) -> Value {
    json!({ "installed": true, "ok": false, "name": null, "why": why })
}
const UNREAD: &str = "확인하지 못함";

impl Ask<'_> {
    fn call(&self, name: &str, args: &[&str]) -> Option<Out> {
        let l = launcher(name, self.env)?;
        let args: Vec<String> = l.args.iter().cloned().chain(args.iter().map(|a| a.to_string())).collect();
        let cwd = tmp_dir(self.env);
        Some((self.exec)(Call { bin: &l.bin, args: &args, base: Some(self.env), env: self.keys, cwd: Some(&cwd), timeout: Duration::from_secs(25) }))
    }
    fn claude(&self) -> Value {
        let Some(r) = self.call("claude", &["auth", "status"]) else { return missing() };
        let Ok(v) = serde_json::from_str::<Value>(js_trim(&r.stdout)) else { return no(Some(UNREAD)) };
        match v.get("loggedIn").and_then(Value::as_bool) {
            Some(true) => yes(v.get("email").and_then(Value::as_str).map(str::to_string)),
            Some(false) => no(None),
            None => no(Some(UNREAD)),
        }
    }
    fn gh(&self) -> Value {
        let Some(r) = self.call("gh", &["api", "user", "--jq", ".login"]) else { return missing() };
        let name = js_trim(&r.stdout).to_string();
        if r.ok() && !name.is_empty() {
            return yes(Some(name));
        }
        // 로그인하지 않았거나 토큰이 죽었으면 gh가 "gh auth login"을 하라고 하거나 401을 낸다
        no(if r.stderr.contains("gh auth login") || r.stderr.contains("401") { None } else { Some(UNREAD) })
    }
    fn meta(&self) -> Value {
        let Some(r) = self.call("pi", &["auth", "check", "--provider", "meta"]) else { return missing() };
        match r.status {
            Some(0) => yes(None),
            Some(1) => no(None),
            _ => no(Some(UNREAD)),
        }
    }
    /// 앱에 넣어 둔 키를 넘기지 않는 길(run_agy)로만 부른다
    fn agy(&self) -> Value {
        let Some(r) = run_agy(self.env, &LOGIN_STATUS, &[], self.exec) else { return missing() };
        match signed_in(r.ok(), &r.stdout, &r.stderr) {
            SignedIn::Yes(name) => yes(name),
            SignedIn::No => no(None),
            SignedIn::Unknown => no(Some(UNREAD)),
        }
    }
    /// ids에 있는 줄만 함께 읽는다
    pub fn state(&self, ids: &[&str]) -> Value {
        let read = |id: &str| match id {
            "claude" => self.claude(),
            "gh" => self.gh(),
            "agy" => self.agy(),
            "pi-meta" => self.meta(),
            _ => if launcher("pi", self.env).is_some() { yes(None) } else { missing() },
        };
        std::thread::scope(|s| {
            let jobs: Vec<_> = IDS.iter().filter(|id| ids.contains(id)).map(|id| (*id, s.spawn(move || read(id)))).collect();
            Value::Object(jobs.into_iter().map(|(id, j)| (id.to_string(), j.join().unwrap_or_else(|_| no(Some(UNREAD))))).collect::<Map<_, _>>())
        })
    }
}

/// 로그인 창에서 돌릴 cmd 스크립트. 성공하면 창이 저절로 닫히고, 실패하면 까닭을 읽을 때까지 남는다.
/// 줄을 건너뛰는 goto는 쓰지 않는다: 한글이 든 UTF-8 배치에서 cmd가 자리를 잘못 찾는 일이 있다.
pub fn login_script(id: &str) -> Option<String> {
    let stop = "echo.& echo 아무 키나 누르면 창이 닫힙니다.& pause >nul & exit /b 1";
    let need = |program: &str, say: &str| format!("where {program} >nul 2>nul || (echo {say}& {stop})");
    let run = |command: &str| format!("call {command} || (echo.& echo 로그인을 끝내지 못했습니다. 위의 글을 확인하세요.& {stop})");
    let pi = [
        need("npm", "Node.js가 없어 Pi를 설치할 수 없습니다. https://nodejs.org 에서 설치한 뒤 다시 누르세요."),
        "where pi >nul 2>nul || echo Pi를 설치합니다. 1분쯤 걸릴 수 있습니다.".into(),
        format!("where pi >nul 2>nul || call npm install -g --ignore-scripts {PI_PACKAGE} || (echo.& echo Pi를 설치하지 못했습니다. 위의 글을 확인하세요.& {stop})"),
    ];
    let lines: Vec<String> = match id {
        "claude" => vec![need("claude", "Claude Code를 찾지 못했습니다. https://claude.com/claude-code 에서 설치한 뒤 다시 누르세요."), run("claude auth login")],
        "gh" => vec![need("gh", "GitHub CLI를 찾지 못했습니다. https://cli.github.com 에서 설치한 뒤 다시 누르세요."), run("gh auth login")],
        "agy" => vec![need("agy", "Antigravity CLI를 찾지 못했습니다. https://antigravity.google/docs/cli 에서 설치한 뒤 다시 누르세요."), run("agy login")],
        "pi-meta" => pi.into_iter().chain([run("pi auth login meta")]).collect(),
        "pi" => pi.into(),
        _ => return None,
    };
    let head = ["@echo off".to_string(), "chcp 65001 >nul".into(), "title Terrarium".into()];
    let tail = ["echo.".to_string(), "echo 끝났습니다. 이 창은 곧 닫힙니다.".into(), "ping -n 3 127.0.0.1 >nul".into(), "exit /b 0".into()];
    Some(head.into_iter().chain(lines).chain(tail).map(|l| l + "\r\n").collect())
}

/// now에 없는 폴더만 뒤에 더한 PATH. 이미 있는 폴더의 차례는 바꾸지 않는다.
pub fn wider_path(now: &str, more: &[String]) -> String {
    let same = |a: &str, b: &str| a.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(b.trim_end_matches(['\\', '/']));
    let mut dirs: Vec<&str> = now.split(';').filter(|d| !d.is_empty()).collect();
    for dir in more.iter().flat_map(|m| m.split(';')).map(str::trim).filter(|d| !d.is_empty()) {
        if !dirs.iter().any(|d| same(d, dir)) {
            dirs.push(dir);
        }
    }
    dirs.join(";")
}

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
