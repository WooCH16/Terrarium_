//! 진짜 git으로 임시 폴더에서 돈다.
use super::*;
use crate::app::services::run;
use crate::app::testing::Temp;

fn git(dir: &str, args: &[&str]) -> String {
    let r = Git { dir, exec: &run }.run(&[&["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"], args].concat());
    assert!(r.ok(), "git {args:?}: {}", r.stderr);
    js_trim(&r.stdout).to_string()
}
fn repo(branch: &str) -> Temp {
    let t = Temp::new("prepare");
    git(&t.0, &["init", "-q"]);
    git(&t.0, &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")]);
    t.write("a.txt", "하나");
    git(&t.0, &["add", "-A"]);
    git(&t.0, &["commit", "-q", "-m", "첫"]);
    t
}
fn ready(t: &Temp) -> Option<String> {
    let said = prepare_project(&t.0, &run).expect("준비");
    let copy = Temp::new("prepare-copy");
    git(&copy.0, &["clone", "-q", "-b", "main", &t.0, "it"]); // 설치가 하는 일
    assert_eq!(prepare_project(&t.0, &run), Ok(None), "두 번째에는 할 일이 없다");
    said
}

#[test]
fn a_plain_folder_becomes_a_repository_without_secrets() {
    let t = Temp::new("prepare");
    for (f, text) in [("src/앱.js", "1"), (".env", "KEY=비밀"), (".env.example", "KEY="), ("node_modules/x/i.js", "1"), ("cert.pem", "x")] {
        t.write(f, text);
    }
    assert!(ready(&t).unwrap().contains("git 저장소로 만들고"));
    assert_eq!(git(&t.0, &["-c", "core.quotepath=false", "ls-tree", "-r", "--name-only", "main"]).lines().collect::<Vec<_>>(), [".env.example", "src/앱.js"]);
    assert_eq!(t.read(".env"), "KEY=비밀", "파일은 그대로다");
    assert!(!Path::new(&t.path(".gitignore")).exists(), "폴더에 파일을 더하지 않는다");
    assert_eq!(git(&t.0, &["status", "--porcelain"]), "");
}

#[test]
fn an_empty_folder_and_a_unity_project_also_work() {
    assert!(ready(&Temp::new("prepare")).is_some());
    let t = Temp::new("prepare");
    for f in ["ProjectSettings/ProjectVersion.txt", "Library/big.bin", "Assets/Library/keep.cs", "Assets/a.cs"] {
        t.write(f, "1");
    }
    ready(&t);
    assert_eq!(git(&t.0, &["ls-tree", "-r", "--name-only", "main"]).lines().collect::<Vec<_>>(), ["Assets/Library/keep.cs", "Assets/a.cs", "ProjectSettings/ProjectVersion.txt"]);
}

#[test]
fn a_repository_that_has_main_is_not_touched() {
    let t = repo("main");
    t.write("b.txt", "저장 안 한 일");
    let before = (git(&t.0, &["for-each-ref"]), git(&t.0, &["status", "--porcelain"]));
    assert_eq!(prepare_project(&t.0, &run), Ok(None));
    assert_eq!((git(&t.0, &["for-each-ref"]), git(&t.0, &["status", "--porcelain"])), before);
}

#[test]
fn main_is_made_from_master_and_the_open_branch_stays() {
    let t = repo("master");
    let master = git(&t.0, &["rev-parse", "master"]);
    git(&t.0, &["checkout", "-q", "-b", "일하는-중"]);
    t.write("a.txt", "둘");
    git(&t.0, &["commit", "-q", "-am", "둘"]);
    t.write("a.txt", "저장 안 한 일");
    assert!(ready(&t).unwrap().contains("master에서"));
    assert_eq!(git(&t.0, &["rev-parse", "main"]), master);
    assert_eq!(git(&t.0, &["symbolic-ref", "--short", "HEAD"]), git(&t.0, &["branch", "--show-current"]));
    assert_ne!(git(&t.0, &["branch", "--show-current"]), "main");
    assert_eq!(t.read("a.txt"), "저장 안 한 일");
}

#[test]
fn origin_main_comes_first_and_another_branch_is_the_last_choice() {
    let origin = repo("main");
    let parent = Temp::new("prepare");
    git(&parent.0, &["clone", "-q", &origin.0, "it"]);
    let dir = parent.path("it");
    git(&dir, &["checkout", "-q", "-b", "master"]);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "다른 일"]);
    git(&dir, &["branch", "-q", "-D", "main"]);
    assert!(prepare_project(&dir, &run).unwrap().unwrap().contains("origin/main에서"));
    assert_eq!(git(&dir, &["rev-parse", "main"]), git(&origin.0, &["rev-parse", "main"]));
    assert!(ready(&repo("develop")).unwrap().contains("지금 커밋에서"));
}

#[test]
fn a_repository_without_commits_gets_its_first_one() {
    let t = Temp::new("prepare");
    git(&t.0, &["init", "-q"]);
    t.write("a.txt", "1");
    t.write(".env", "비밀");
    assert!(ready(&t).unwrap().contains("커밋이 없어"));
    assert_eq!(git(&t.0, &["ls-tree", "-r", "--name-only", "main"]), "a.txt");
}

#[test]
fn a_folder_inside_another_repository() {
    let t = repo("main");
    t.write("part/b.txt", "1");
    t.write("new/c.txt", "1");
    git(&t.0, &["add", "part"]);
    git(&t.0, &["commit", "-q", "-m", "part"]);
    let refused = prepare_project(&t.path("part"), &run).unwrap_err();
    assert!(refused.contains("맨 위 폴더를 고르세요"), "{refused}");
    assert!(!Path::new(&t.path("part/.git")).exists());
    assert!(prepare_project(&t.path("new"), &run).unwrap().is_some(), "바깥 저장소가 모르는 폴더는 따로 만든다");
}

#[test]
fn failures_are_told_and_leave_nothing_behind() {
    assert!(prepare_project("C:/없는/폴더", &run).unwrap_err().contains("찾지 못했습니다"));
    let t = Temp::new("prepare");
    t.write("a.txt", "1");
    let no_commit = |c: Call| if c.args.iter().any(|a| a == "commit") { Out { status: Some(1), stderr: "disk full".into(), ..Default::default() } } else { run(c) };
    assert!(prepare_project(&t.0, &no_commit).unwrap_err().contains("disk full"));
    assert!(!Path::new(&t.path(".git")).exists(), "만들다 만 저장소를 남기지 않는다");
    // 소유자가 달라 git이 거절한 저장소를 새로 만들지 않는다
    let dubious = |_: Call| Out { status: Some(128), stderr: "fatal: detected dubious ownership in repository".into(), ..Default::default() };
    assert!(prepare_project(&t.0, &dubious).unwrap_err().contains("dubious ownership"));
}
