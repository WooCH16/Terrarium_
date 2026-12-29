//! 고른 프로젝트 폴더에 하네스가 복제할 `main` 브랜치가 없으면 만든다. 폴더의 파일은 바꾸지 않고, 있는 브랜치와 커밋도 그대로 둔다.
use super::services::{Call, Exec, Out};
use crate::jsx::{js_trim, utf16_prefix};
use std::path::Path;
use std::time::Duration;

/// 첫 커밋에 넣지 않을 것. .gitignore를 새로 만들지 않고 이 폴더의 .git/info/exclude에만 적는다.
const SKIP: &str = "# Terrarium이 저장소를 만들며 적음: 비밀값과 다시 만들 수 있는 폴더\n.env\n.env.*\n!.env.example\n*.pem\n*.key\n*.pfx\n.credentials.json\nauth.json\nnode_modules/\n.venv/\nvenv/\n__pycache__/\n";
const UNITY: &str = "/[Ll]ibrary/\n/[Tt]emp/\n/[Oo]bj/\n/[Ll]ogs/\n/[Uu]ser[Ss]ettings/\n";

struct Git<'a> {
    dir: &'a str,
    exec: Exec<'a>,
}
impl Git<'_> {
    fn run(&self, args: &[&str]) -> Out {
        let args: Vec<String> = ["-C", self.dir].iter().chain(args).map(|a| a.to_string()).collect();
        // 오류 글을 읽어 가르므로 영어로 받는다
        (self.exec)(Call { bin: "git", args: &args, base: None, env: &[("LC_ALL".into(), "C".into()), ("GIT_TERMINAL_PROMPT".into(), "0".into())], cwd: None, timeout: Duration::from_secs(300) })
    }
    fn must(&self, args: &[&str]) -> Result<(), String> {
        let r = self.run(args);
        if r.ok() { Ok(()) } else { Err(format!("git {}: {}", args.iter().find(|a| !a.starts_with('-') && !a.contains('=')).unwrap_or(&""), said(&r))) }
    }
    fn has(&self, name: &str) -> bool {
        self.run(&["rev-parse", "--verify", "-q", &format!("{name}^{{commit}}")]).ok()
    }
    /// 커밋이 하나도 없는 저장소의 첫 커밋을 main에 만든다
    fn first_commit(&self) -> Result<(), String> {
        let at = self.run(&["rev-parse", "--absolute-git-dir"]);
        let exclude = format!("{}/info/exclude", js_trim(&at.stdout));
        let before = std::fs::read_to_string(&exclude).unwrap_or_default();
        if !before.contains(SKIP) {
            let unity = if Path::new(&format!("{}/ProjectSettings/ProjectVersion.txt", self.dir)).exists() { UNITY } else { "" };
            let _ = std::fs::create_dir_all(Path::new(&exclude).parent().unwrap_or(Path::new(".")));
            std::fs::write(&exclude, format!("{before}{SKIP}{unity}")).map_err(|e| format!("제외 목록을 적지 못했습니다: {e}"))?;
        }
        self.must(&["symbolic-ref", "HEAD", "refs/heads/main"])?;
        self.must(&["add", "-A"])?;
        let mut args = vec!["-c", "commit.gpgsign=false"];
        // 이 컴퓨터에 git 이름이 없으면 이 커밋에만 쓴다. 설정에는 적지 않는다
        if !self.run(&["config", "user.email"]).ok() || !self.run(&["config", "user.name"]).ok() {
            args.extend(["-c", "user.name=Terrarium", "-c", "user.email=terrarium@localhost"]);
        }
        args.extend(["commit", "-q", "--no-verify", "--allow-empty", "-m", "프로젝트 첫 커밋 (Terrarium)"]);
        self.must(&args)
    }
}
fn said(r: &Out) -> String {
    let text = if js_trim(&r.stderr).is_empty() { r.error.clone().unwrap_or_default() } else { js_trim(&r.stderr).to_string() };
    utf16_prefix(&text, 400).to_string()
}

/// 한 일을 알리는 글. 이미 갖춰져 있으면 None.
pub fn prepare_project(dir: &str, exec: Exec) -> Result<Option<String>, String> {
    if !Path::new(dir).is_dir() {
        return Err(format!("프로젝트 폴더를 찾지 못했습니다: {dir}"));
    }
    let git = Git { dir, exec };
    let top = git.run(&["rev-parse", "--show-toplevel"]);
    let own = top.ok() && same_folder(js_trim(&top.stdout), dir);
    if !top.ok() && !top.stderr.contains("not a git repository") {
        return Err(format!("프로젝트 폴더의 git 상태를 읽지 못했습니다: {}", said(&top)));
    }
    if top.ok() && !own && !js_trim(&git.run(&["ls-files", "--", "."]).stdout).is_empty() {
        return Err(format!("고른 폴더는 다른 git 저장소의 일부입니다. 저장소의 맨 위 폴더를 고르세요: {}", js_trim(&top.stdout)));
    }
    if !own {
        git.must(&["init", "-q"]).and_then(|_| git.first_commit()).map_err(|e| {
            // 방금 만든 것만 되돌린다. 남기면 다음에 "빈 저장소"로 보인다
            let _ = std::fs::remove_dir_all(format!("{dir}/.git"));
            format!("프로젝트 폴더를 git 저장소로 만들지 못했습니다. {e}")
        })?;
        return Ok(Some("프로젝트 폴더를 git 저장소로 만들고 지금 파일로 main 브랜치에 첫 커밋을 했습니다. .env 같은 비밀 파일과 node_modules는 넣지 않았습니다.".into()));
    }
    if git.has("refs/heads/main") {
        return Ok(None);
    }
    for (from, name) in [("refs/remotes/origin/main", "origin/main"), ("refs/heads/master", "master"), ("HEAD", "지금 커밋")] {
        if git.has(from) {
            git.must(&["branch", "--no-track", "main", from]).map_err(|e| format!("main 브랜치를 만들지 못했습니다. {e}"))?;
            return Ok(Some(format!("프로젝트에 main 브랜치가 없어 {name}에서 만들었습니다. 지금 열려 있는 브랜치는 그대로입니다.")));
        }
    }
    git.first_commit().map_err(|e| format!("프로젝트의 첫 커밋을 만들지 못했습니다. {e}"))?;
    Ok(Some("프로젝트에 커밋이 없어 지금 파일로 main 브랜치에 첫 커밋을 했습니다. .env 같은 비밀 파일과 node_modules는 넣지 않았습니다.".into()))
}
fn same_folder(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
#[path = "prepare_tests.rs"]
mod tests;
