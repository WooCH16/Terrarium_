//! app/test의 설치·규칙·Gemini·동시 워커 수·설정·키 시험(lib, robust, gemini, workerlimit)을 옮긴 것.
//! 바깥 명령(gh, git, node, agy)은 답을 정해 둔 실행기로 바꿔 끼운다.
use super::*;
use crate::app::testing::{repo, Temp};
use std::cell::RefCell;

fn out(status: i64, stdout: &str) -> Out {
    Out { status: Some(status), stdout: stdout.into(), ..Default::default() }
}
/// 부른 명령줄을 모으는 실행기
fn recording<'a>(calls: &'a RefCell<Vec<Vec<String>>>, answer: impl Fn(&str, &[String]) -> Out + 'a) -> impl Fn(Call) -> Out + 'a {
    move |c: Call| {
        calls.borrow_mut().push(std::iter::once(c.bin.to_string()).chain(c.args.iter().cloned()).collect());
        answer(c.bin, c.args)
    }
}
fn input(repo: &str, run: &str, project: Option<&str>) -> Value {
    json!({ "repo": repo, "runName": run, "project": project })
}
fn setup<'a>(input: &'a Value, create: bool, target: Option<&'a str>, workflows: bool) -> Install<'a> {
    Install { harness_dir: "C:/h", runs_dir: "C:/d/runs", input, create_repo: create, target_repo: target, add_workflows: workflows }
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

#[test]
fn a_repository_that_is_not_private_is_refused_before_setup() {
    let calls = RefCell::new(Vec::new());
    let exec = |vis: &'static str| recording(&calls, move |bin, _| if bin == "gh" { out(0, &format!("{vis}\n")) } else { out(0, "실행 폴더를 만들었습니다") });
    let plain = input("o/r", "p1", None);
    let public = install(&setup(&plain, false, None, false), &exec("PUBLIC"));
    assert_eq!(public["ok"], false);
    assert!(text(&public["error"]).contains("비공개가 아닙니다"));
    assert!(!calls.borrow().iter().any(|c| c[0] == "node"));
    let with_project = input("o/r", "p1", Some("C:/src/app"));
    let ok = install(&setup(&with_project, false, None, false), &exec("PRIVATE"));
    assert_eq!(ok["ok"], true);
    assert_eq!(ok["run"], "C:/d/runs/p1");
    assert_eq!(calls.borrow().last().unwrap()[..], ["node", "C:/h/setup.mjs", "--run", "C:/d/runs/p1", "--repo", "o/r", "--project", "C:/src/app"]);
    assert!(check_install_input(&json!({ "repo": "o/r", "runName": "../x" })).unwrap().contains("실행 폴더 이름"));
    assert!(check_install_input(&json!({ "repo": "nope", "runName": "a" })).unwrap().contains("소유자"));
}

/// 사전 점검이 저장소를 스스로 찾는다: 실행 폴더에 적힌 것이 먼저, 아직 설치하지 않은 폴더는 그 폴더의 origin
#[test]
fn preflight_finds_the_repositories_by_itself() {
    let calls = RefCell::new(Vec::new());
    let exec = recording(&calls, |_, args| if args[1] == "C:/src/app" { out(0, "git@github.com:me/app.git\n") } else { out(2, "") });
    let run = Temp::new("seen-run");
    let config = |v: Value| run.write("harness.json", v.to_string());
    config(json!({ "designatedRepo": "me/issues", "targetRepo": "me/shop", "targetRemote": "https://github.com/me/shop.git" }));
    let seen = seen_repos(Some(&run.0), None, Some("old/issues"), &exec);
    assert_eq!((&seen["from"], &seen["repo"], &seen["target"], &seen["ignored"]), (&json!("run"), &json!("me/issues"), &json!("me/shop"), &json!("old/issues")), "저장해 둔 다른 프로젝트의 이름이 이기지 않는다");
    assert_eq!(seen_args(&seen), ["--repo", "me/issues", "--target-repo", "me/shop"]);
    assert_eq!(seen_repos(Some(&run.0), None, Some("me/issues"), &exec)["ignored"], Value::Null);
    assert!(calls.borrow().is_empty(), "실행 폴더는 파일만 읽는다");

    config(json!({ "designatedRepo": "me/issues" }));
    assert_eq!(seen_args(&seen_repos(Some(&run.0), None, None, &exec)), ["--repo", "me/issues"], "GitHub에 없는 프로젝트");
    config(json!({ "designatedRepo": null, "targetRepo": "--bad" }));
    assert_eq!(seen_args(&seen_repos(Some(&run.0), None, Some("me/typed"), &exec)), ["--repo", "me/typed"], "적힌 것이 없거나 모양이 틀리면 입력란의 것");

    config(json!({ "designatedRepo": "me/issues" }));
    let picked = seen_repos(Some(&run.0), Some("C:/src/app"), Some("me/typed"), &exec);
    assert_eq!((&picked["from"], &picked["name"], &picked["repo"]), (&json!("project"), &json!("C:/src/app"), &Value::Null), "방금 고른 폴더가 먼저다. 이슈 저장소는 설치할 때 정한다");
    assert_eq!(seen_args(&picked), ["--target-repo", "me/app"]);
    assert_eq!(seen_args(&seen_repos(None, Some("C:/src/none"), None, &exec)), Vec::<String>::new());
    let none = seen_repos(None, None, Some("me/typed"), &exec);
    assert_eq!((&none["from"], seen_args(&none)), (&json!("none"), vec!["--repo".to_string(), "me/typed".into()]));
}

#[test]
fn a_project_without_github_is_explained_without_a_command() {
    let report = || json!({ "ok": true, "checks": [{ "id": "git", "ok": true, "detail": "2.45" }, { "id": "target-remote", "required": false, "ok": false, "detail": "지정하지 않음", "fix": "setup.mjs --target-repo" }] });
    let told = |from: &str, target: Value| { let mut r = report(); explain_target(&mut r, &json!({ "from": from, "target": target })); r["checks"][1].clone() };
    for (from, why) in [("run", "이 실행 폴더에 연결된 GitHub 저장소가 없음"), ("project", "이 폴더에 GitHub 원격(origin)이 없음"), ("none", "실행 폴더를 고르면 자동으로 찾습니다")] {
        let c = told(from, Value::Null);
        assert_eq!(text(&c["detail"]), why);
        assert!(text(&c["fix"]).contains("그대로 써도 됩니다") && !text(&c["fix"]).contains("setup.mjs"), "{c}");
    }
    assert_eq!(told("run", json!("me/app")), report()["checks"][1], "저장소를 찾았으면 점검이 낸 말 그대로");
}

#[test]
fn the_project_is_prepared_after_the_repository_is_checked_and_before_setup() {
    let calls = RefCell::new(Vec::new());
    let exec = |vis: &'static str| recording(&calls, move |bin, _| if bin == "gh" { out(0, vis) } else { out(0, "ok") });
    let i = input("o/r", "p1", Some("C:/src/app"));
    let done = |said: Result<Option<String>, String>| { let calls = &calls; move |p: &str| { calls.borrow_mut().push(vec!["prepare".into(), p.into()]); said.clone() } };
    let order = || calls.borrow_mut().drain(..).map(|c| c[0].clone()).collect::<Vec<_>>();
    let ok = install_with(&setup(&i, false, None, false), &exec("PRIVATE"), &done(Ok(Some("만들었습니다".into()))));
    assert_eq!((&ok["ok"], &ok["prepared"], order()), (&json!(true), &json!("만들었습니다"), vec!["gh".to_string(), "prepare".into(), "node".into()]));
    let refused = install_with(&setup(&i, false, None, false), &exec("PRIVATE"), &done(Err("못 만듦".into())));
    assert_eq!((&refused["error"], order()), (&json!("못 만듦"), vec!["gh".to_string(), "prepare".into()]), "준비하지 못하면 실행 폴더를 만들지 않는다");
    install_with(&setup(&i, false, None, false), &exec("PUBLIC"), &done(Ok(None)));
    assert_eq!(order(), ["gh"], "멈출 설치라면 프로젝트 폴더를 건드리지 않는다");
    let none = input("o/r", "p1", None);
    assert_eq!(install_with(&setup(&none, false, None, false), &exec("PRIVATE"), &done(Ok(None))).get("prepared"), None);
    assert_eq!(order(), ["gh", "node"], "고른 폴더가 없으면 준비할 것도 없다");
}

#[test]
fn an_empty_repository_is_left_to_setup_which_makes_a_private_one() {
    let calls = RefCell::new(Vec::new());
    let exec = recording(&calls, |_, _| out(0, "지정 저장소를 비공개로 만들었다: me/harness-issues-app"));
    for empty in [json!({ "repo": "", "runName": "p1", "project": "C:/src/app" }), json!({ "repo": null, "runName": "p1", "project": "C:/src/app" }), json!({ "runName": "p1", "project": "C:/src/app" })] {
        calls.borrow_mut().clear();
        assert_eq!(check_install_input(&empty), None);
        assert_eq!(install(&setup(&empty, false, None, false), &exec)["ok"], true);
        assert_eq!(*calls.borrow(), [["node", "C:/h/setup.mjs", "--run", "C:/d/runs/p1", "--project", "C:/src/app"]], "이름과 공개 여부는 setup이 정하고 확인한다");
    }
    let target = json!({ "repo": "", "runName": "p1", "project": "C:/src/app" });
    install(&setup(&target, true, Some("me/app"), false), &exec);
    assert!(!calls.borrow().last().unwrap().iter().any(|a| a == "--create-repo" || a == "--repo"), "--create-repo는 이름을 준 때만 쓴다");
}

#[test]
fn a_missing_repository_is_created_only_with_consent() {
    let calls = RefCell::new(Vec::new());
    let exec = |view: Out| recording(&calls, move |bin, _| if bin == "gh" { view.clone() } else { out(0, "실행 폴더 준비 완료") });
    let missing = Out { status: Some(1), stderr: "GraphQL: Could not resolve to a Repository with the name 'o/r'. (repository)\n".into(), ..Default::default() };
    let base = input("o/r", "p1", None);
    let ask = install(&setup(&base, false, None, false), &exec(missing.clone()));
    assert_eq!((&ask["ok"], &ask["missing"]), (&json!(false), &json!(true)));
    assert!(text(&ask["error"]).contains("없습니다"));
    assert!(!calls.borrow().iter().any(|c| c[0] == "node"), "동의 전에는 setup을 부르지 않는다");
    assert_eq!(install(&setup(&base, true, None, false), &exec(missing))["ok"], true);
    assert_eq!(calls.borrow().last().unwrap()[..], ["node", "C:/h/setup.mjs", "--run", "C:/d/runs/p1", "--repo", "o/r", "--create-repo"]);
    calls.borrow_mut().clear();
    let auth = Out { status: Some(1), stderr: "gh auth login 필요\n".into(), ..Default::default() };
    let refused = install(&setup(&base, true, None, false), &exec(auth));
    assert_eq!(refused["ok"], false);
    assert!(refused.get("missing").is_none());
    assert!(!calls.borrow().iter().any(|c| c[0] == "node"), "찾을 수 없다는 답이 아니면 만들지 않는다");
    assert_eq!(install(&setup(&base, true, None, false), &exec(out(0, "PRIVATE\n")))["ok"], true);
    assert!(!calls.borrow().last().unwrap().iter().any(|a| a == "--create-repo"));
}

#[test]
fn a_github_origin_becomes_the_target_and_workflows_need_consent() {
    for url in ["https://github.com/owner/app.git\n", "git@github.com:owner/app.git", "https://github.com/owner/app"] {
        assert_eq!(github_repo_from_url(url).as_deref(), Some("owner/app"), "{url}");
    }
    assert_eq!(github_repo_from_url("https://gitlab.com/owner/app.git"), None);
    assert_eq!(github_repo_from_url("C:/src/app"), None);
    assert_eq!(origin_repo(Some("C:/src/app"), &|_| out(0, "https://github.com/owner/app.git\n")).as_deref(), Some("owner/app"));
    assert_eq!(origin_repo(Some("C:/src/app"), &|_| out(2, "")), None);
    assert_eq!(origin_repo(None, &|_| panic!("부르지 않는다")), None);
    let calls = RefCell::new(Vec::new());
    let exec = recording(&calls, |bin, _| if bin == "gh" { out(0, "PRIVATE\n") } else { out(0, "ok") });
    let base = input("o/r", "p1", Some("C:/src/app"));
    let tail = |calls: &RefCell<Vec<Vec<String>>>| calls.borrow().last().map(|c| c[c.len() - 3..].to_vec()).unwrap();
    assert_eq!(install(&setup(&base, false, Some("owner/app"), false), &exec)["ok"], true);
    assert_eq!(tail(&calls), ["--target-repo", "owner/app", "--no-workflows"], "기본은 넣지 않음");
    assert_eq!(install(&setup(&base, false, Some("owner/app"), true), &exec)["ok"], true);
    assert_eq!(tail(&calls), ["--target-repo", "owner/app", "--add-workflows"]);
    assert_eq!(install(&setup(&base, false, Some("bad name"), false), &exec)["ok"], false);
    install(&setup(&base, false, None, false), &exec);
    assert!(!calls.borrow().last().unwrap().iter().any(|a| a == "--target-repo"), "대상 저장소가 없으면 로컬 흐름");
}

// ---- 규칙 갱신: setup.mjs --refresh의 답을 정해 둔다 ----
const HARNESS: &str = "C:/h";
fn rules_run(harness_dir: &str) -> Temp {
    let run = Temp::new("rules");
    run.write("harness.json", json!({ "harnessDir": harness_dir }).to_string());
    run
}

#[test]
fn outdated_rules_are_reported_and_applied_with_a_backup() {
    let run = rules_run(HARNESS);
    let calls = RefCell::new(Vec::new());
    let exec = recording(&calls, |_, args| if args.iter().any(|a| a == "--check") { out(0, "읽음\n{\"changed\":[\"CLAUDE.md\"]}\n") } else { out(0, "갱신\n백업: X/.harness-backup/1\n") });
    assert_eq!(check_rules(&run.0, HARNESS, &exec), json!({ "state": "outdated", "run": run.0, "files": ["CLAUDE.md"] }));
    assert_eq!(calls.borrow()[0][..], ["node", "C:/h/setup.mjs", "--run", run.0.as_str(), "--refresh", "--check"]);
    let r = apply_rules(&run.0, HARNESS, &exec);
    assert_eq!(r, json!({ "ok": true, "files": ["CLAUDE.md"], "backup": "X/.harness-backup/1" }));
    assert_eq!(calls.borrow().last().unwrap()[..], ["node", "C:/h/setup.mjs", "--run", run.0.as_str(), "--refresh", "--backup", "--no-workflows"]);
    assert_eq!(check_rules(&run.0, HARNESS, &|_| out(0, "{\"changed\":[]}"))["state"], "current");
}

#[test]
fn a_run_folder_of_another_harness_is_left_alone() {
    let run = rules_run("C:/elsewhere/harness");
    let exec = |_: Call| -> Out { panic!("부르지 않는다") };
    assert_eq!(check_rules(&run.0, HARNESS, &exec)["state"], "other");
    assert_eq!(apply_rules(&run.0, HARNESS, &exec)["ok"], false);
}

// ---- 바깥 명령 ----
#[cfg(windows)]
#[test]
fn a_command_that_takes_too_long_says_so() {
    let cmd = |args: &[&str], ms: u64| {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        run(Call { bin: "cmd", args: &args, base: None, env: &[], cwd: None, timeout: Duration::from_millis(ms) })
    };
    let slow = cmd(&["/c", "ping", "-n", "6", "127.0.0.1"], 200);
    assert_eq!((slow.status, slow.timed_out), (None, true));
    assert!(slow.error.unwrap().contains("시간 초과"));
    let ok = cmd(&["/c", "echo", "hi"], 20_000);
    assert_eq!((ok.status, ok.stdout.trim(), ok.timed_out), (Some(0), "hi", false));
}

// ---- 설정(prefs.json) ----
#[test]
fn prefs_are_merged_and_survive_a_failed_write() {
    let dir = Temp::new("prefs");
    let file = dir.path("sub/prefs.json");
    write_prefs(&file, &json!({ "a": 1 })).unwrap();
    write_prefs(&file, &json!({ "b": 2 })).unwrap();
    assert_eq!(read_prefs(&file), json!({ "a": 1, "b": 2 }));
    assert!(!std::path::Path::new(&format!("{file}.tmp")).exists());
    std::fs::create_dir(format!("{file}.tmp")).unwrap(); // 임시 파일을 못 쓰게 한다
    assert!(write_prefs(&file, &json!({ "a": 9 })).is_err());
    assert_eq!(read_prefs(&file), json!({ "a": 1, "b": 2 }));
}

#[test]
fn a_preflight_pass_holds_only_for_the_version_that_passed() {
    use crate::app::ui::preflight_state;
    let dir = Temp::new("preflight");
    let file = dir.path("prefs.json");
    let state = |version: &str| preflight_state(&read_prefs(&file), version);
    assert_eq!(state("0.3.15"), "needed", "한 번도 안 함");
    write_prefs(&file, &preflight_record(true, "0.3.14")).unwrap();
    assert_eq!(state("0.3.14"), "passed");
    assert_eq!(state("0.3.15"), "stale");
    // 버전을 적지 않던 앱(0.3.14 이하)이 남긴 통과 기록
    assert_eq!(preflight_state(&json!({ "preflightOk": true, "preflightAt": "2026-11-01T00:00:00Z" }), "0.3.15"), "stale");
    write_prefs(&file, &preflight_record(false, "0.3.15")).unwrap();
    assert_eq!(state("0.3.15"), "needed", "이번 버전에서 실패");
}

// ---- 키 보관 ----
struct FakeSafe(bool);
impl Safe for FakeSafe {
    fn available(&self) -> bool {
        self.0
    }
    fn encrypt(&self, text: &str) -> Result<Vec<u8>, String> {
        Ok(format!("enc:{text}").into_bytes())
    }
    fn decrypt(&self, bytes: &[u8]) -> Result<String, String> {
        Ok(String::from_utf8_lossy(bytes).trim_start_matches("enc:").to_string())
    }
}

#[test]
fn keys_keep_only_the_two_names_encrypted_and_show_only_presence() {
    let dir = Temp::new("keys");
    let file = dir.path("keys.json");
    let k = KeyStore { file: &file, safe: &FakeSafe(true) };
    assert_eq!(k.status(), json!({ "TYPESAFE_API_KEY": false, "GEMINI_API_KEY": false, "OPENCODE_API_KEY": false }));
    k.set("TYPESAFE_API_KEY", Some(&json!(" secret-1 "))).unwrap();
    assert!(!dir.read("keys.json").contains("secret-1"), "파일에 평문이 없다");
    assert_eq!(k.status(), json!({ "TYPESAFE_API_KEY": true, "GEMINI_API_KEY": false, "OPENCODE_API_KEY": false }));
    assert_eq!(k.env(), [("TYPESAFE_API_KEY".to_string(), "secret-1".to_string())]);
    assert!(k.set("PATH", Some(&json!("x"))).unwrap_err().contains("보관할 수 없는"));
    assert!(k.set("GEMINI_API_KEY", Some(&json!("a\nb"))).unwrap_err().contains("모양"));
    k.set("TYPESAFE_API_KEY", Some(&json!(""))).unwrap();
    assert!(k.env().is_empty());
    let other = dir.path("k2.json");
    let locked = KeyStore { file: &other, safe: &FakeSafe(false) };
    assert!(locked.set("GEMINI_API_KEY", Some(&json!("x"))).unwrap_err().contains("암호화"));
}

#[test]
fn a_broken_key_file_reads_as_empty_and_is_kept_aside_on_save() {
    let dir = Temp::new("broken");
    dir.write("keys.json", "{\"x\":");
    let file = dir.path("keys.json");
    let store = KeyStore { file: &file, safe: &FakeSafe(true) };
    assert!(store.env().is_empty());
    store.set("GEMINI_API_KEY", Some(&json!("fake-value"))).unwrap();
    assert_eq!(store.env(), [("GEMINI_API_KEY".to_string(), "fake-value".to_string())]);
    assert_eq!(dir.read("keys.json.broken"), "{\"x\":", "깨진 파일은 남겨 둔다");
}

// ---- Gemini 워커 ----
/// HARNESS_AGY_BIN이 가리키는 파일만 있으면 되고, 답은 실행기가 정한다.
fn agy_env(dir: &Temp, exists: bool) -> Env {
    dir.write("agy.exe", "");
    let mut env = Env::new();
    env.insert("HARNESS_AGY_BIN".into(), dir.path(if exists { "agy.exe" } else { "none.exe" }));
    env.insert("TEMP".into(), dir.0.clone());
    env.insert("TMP".into(), dir.0.clone());
    env
}
fn agy(version: &'static str) -> impl Fn(Call) -> Out {
    move |c: Call| {
        if c.args.iter().any(|a| a == "--version") {
            out(0, &format!("{version}\n"))
        } else if c.args.iter().any(|a| a == "usage") {
            out(0, "Gemini Models\tWeekly Limit Remaining\t94%\t2026-12-08T13:19:19Z\nGemini Models\tFive Hour Limit Remaining\t100%\t2026-12-05T10:01:35Z\nClaude and GPT models\tWeekly Limit Remaining\t100%\t1970-01-01T00:00:00Z\n")
        } else {
            out(1, "")
        }
    }
}
fn dispatch_session(run: &Temp, pid: i64, ended: Option<&str>) {
    let mut session = json!({ "mode": "work", "issues": [1], "pids": [pid] });
    if let Some(at) = ended {
        session["endedAt"] = json!(at);
    }
    run.write("handoffs/h1/session.json", session.to_string());
}
fn seven(p: &Value) -> bool {
    p.as_i64() == Some(7)
}

#[test]
fn choosing_agy_merges_one_value_and_the_harness_reads_it() {
    let run = Temp::new("gm-write");
    assert_eq!(read_gemini_cli(&run.0).unwrap(), "pi");
    run.write("operator.local.json", r#"{"runners":{"muse":{"publicOnly":false},"gemini":{"publicOnly":true}}}"#);
    write_gemini_cli(&run.0, "agy").unwrap();
    assert_eq!(run.json("operator.local.json"), json!({ "runners": { "muse": { "publicOnly": false }, "gemini": { "publicOnly": true, "cli": "agy" } } }));
    assert_eq!(read_gemini_cli(&run.0).unwrap(), "agy");
    let harness = format!("{}/harness/operator/operator.config.json", repo());
    let cli = || match crate::port::config::load_operator_config(&harness, Some(&run.0)) {
        Ok(config) => config["runners"]["gemini"]["cli"].clone(),
        Err(_) => panic!("하네스가 설정을 읽지 못한다"),
    };
    assert_eq!(cli(), "agy");
    write_gemini_cli(&run.0, "pi").unwrap();
    assert_eq!(read_gemini_cli(&run.0).unwrap(), "pi");
    assert_eq!(cli(), "pi");
    assert!(write_gemini_cli(&run.0, "claude").unwrap_err().contains("agy 또는 pi"));
}

#[test]
fn a_broken_local_config_is_not_overwritten() {
    let run = Temp::new("gm-broken");
    run.write("operator.local.json", "{ broken");
    assert!(write_gemini_cli(&run.0, "agy").unwrap_err().contains("operator.local.json"));
    assert_eq!(run.read("operator.local.json"), "{ broken");
    let s = gemini_state(&run.0, &agy_env(&run, true), &seven, &agy("1.5.24"));
    assert!(text(&s["error"]).contains("operator.local.json"));
}

#[test]
fn gemini_state_goes_off_unverified_verified_changed_and_not_installed() {
    let run = Temp::new("gm-state");
    let env = agy_env(&run, true);
    let state = |version: &'static str| gemini_state(&run.0, &env, &seven, &agy(version));
    assert_eq!(state("1.5.24"), json!({ "cli": "pi", "installed": true, "version": "1.5.24", "verified": null, "state": "off", "busy": false }));
    write_gemini_cli(&run.0, "agy").unwrap();
    assert_eq!(state("1.5.24")["state"], "unverified");
    run.write(crate::port::agy::VERIFIED_FILE, json!({ "version": "1.5.24", "check": crate::port::agy::CHECK, "at": "2026-12-07T00:00:00Z" }).to_string());
    assert_eq!(state("1.5.24")["state"], "verified");
    assert_eq!(state("1.6.0")["state"], "changed");
    let gone = gemini_state(&run.0, &agy_env(&run, false), &seven, &agy("1.5.24"));
    assert_eq!((&gone["installed"], &gone["cli"]), (&json!(false), &json!("agy")));
}

#[test]
fn a_running_handoff_makes_it_busy() {
    let run = Temp::new("gm-busy");
    let env = agy_env(&run, true);
    let busy = || gemini_state(&run.0, &env, &seven, &agy("1.5.24"))["busy"] == true;
    dispatch_session(&run, 7, None);
    assert!(busy());
    dispatch_session(&run, 8, None);
    assert!(!busy());
    dispatch_session(&run, 7, Some("2026-12-05T00:00:00Z"));
    assert!(!busy());
}

#[test]
fn verify_runs_agy_verify_and_not_during_a_handoff() {
    let run = Temp::new("gm-verify");
    let calls = RefCell::new(Vec::new());
    let exec = recording(&calls, |_, _| out(1, "실패: agy를 쓰지 않습니다.\n- 이유"));
    assert_eq!(verify_agy(&run.0, HARNESS, &seven, &exec), json!({ "ok": false, "output": "실패: agy를 쓰지 않습니다.\n- 이유" }));
    assert_eq!(calls.borrow()[..], [vec!["node".to_string(), "C:/h/agy-verify.mjs".into(), "--run".into(), run.0.clone()]]);
    dispatch_session(&run, 7, None);
    assert!(text(&verify_agy(&run.0, HARNESS, &seven, &exec)["output"]).contains("하달"));
    assert_eq!(calls.borrow().len(), 1);
}

#[test]
fn quota_reads_only_the_gemini_rows_or_nothing() {
    let dir = Temp::new("gm-quota");
    assert_eq!(
        agy_quota(&agy_env(&dir, true), &agy("1.5.24")),
        json!([{ "window": "Weekly", "remaining": 94, "resetsAt": "2026-12-08T13:19:19Z" }, { "window": "Five Hour", "remaining": 100, "resetsAt": "2026-12-05T10:01:35Z" }])
    );
    assert_eq!(agy_quota(&agy_env(&dir, false), &agy("1.5.24")), Value::Null);
}

#[test]
fn agy_does_not_see_the_keys_in_the_apps_environment() {
    let run = Temp::new("gm-secrets");
    let env = crate::app::testing::env_with_secrets(&run);
    assert_eq!(gemini_state(&run.0, &env, &seven, &super::run)["version"], "1.6.3");
    assert_eq!(agy_quota(&env, &super::run)[0]["remaining"], 94);
    assert_eq!(crate::app::testing::agy_calls_without_secrets(&run), ["--version", "usage"]);
}

#[test]
fn preflight_wording_points_at_the_button_not_the_command() {
    use crate::app::ui::app_detail;
    use crate::port::agy::agy_refusal;
    let run = Temp::new("gm-words");
    let shown = |reason: Option<String>| app_detail(Some(&json!(reason.expect("거절 이유"))));
    let none = shown(agy_refusal(&run.0, &|| Some("1.5.24".into())));
    run.write(crate::port::agy::VERIFIED_FILE, json!({ "version": "0.0.1", "check": crate::port::agy::CHECK }).to_string());
    let changed = shown(agy_refusal(&run.0, &|| Some("1.5.24".into())));
    for text in [none, changed] {
        assert!(text.contains("[agy 확인하기]"), "{text}");
        assert!(!text.contains("agy-verify.mjs"), "{text}");
    }
    assert_eq!(app_detail(Some(&json!("1.5.24, 확인한 버전"))), "1.5.24, 확인한 버전");
}

// ---- 동시 워커 수 ----
const GB: f64 = 1_073_741_824.0;
fn roomy() -> Machine {
    Machine { cores: 16, total_mem: 64.0 * GB, free_mem: 48.0 * GB }
}

#[test]
fn worker_limit_starts_automatic_and_cautious() {
    let run = Temp::new("wl");
    let st = worker_limit_state(&run.0, &roomy());
    assert_eq!(st["setting"], "auto");
    assert_eq!(st["auto"], 2, "컴퓨터가 넉넉해도 표본이 모이기 전에는 2");
    assert_eq!(st["effective"], 2);
    assert_eq!(st["learned"]["count"], 0);
    assert!(worker_limit_text(&st).starts_with("자동: 지금은 2개까지. 아직 학습 중(0/5회)"));
}

#[test]
fn a_chosen_worker_limit_applies_and_can_go_back_to_automatic() {
    let run = Temp::new("wl-set");
    set_worker_limit(&run.0, &json!("4")).unwrap();
    let st = worker_limit_state(&run.0, &roomy());
    assert_eq!((&st["setting"], &st["effective"]), (&json!(4), &json!(4)));
    assert!(worker_limit_text(&st).starts_with("직접 정함: 4개. (자동이었다면 2개."));
    assert_eq!(run.json("worker-limit.json")["maxWorkers"], 4);
    set_worker_limit(&run.0, &json!("auto")).unwrap();
    assert_eq!(worker_limit_state(&run.0, &roomy())["setting"], "auto");
    for bad in ["9", "abc"] {
        assert!(set_worker_limit(&run.0, &json!(bad)).unwrap_err().contains("자동 또는 1~6"), "{bad}");
    }
}

#[test]
fn learned_samples_move_the_automatic_limit() {
    let run = Temp::new("wl-learn");
    let sample = json!({ "at": "2026-12-06T00:00:00Z", "memBytes": 0.5 * GB, "cpuPct": 8, "n": 1 });
    run.write("worker-resources.json", json!({ "version": 1, "samples": vec![sample; 5] }).to_string());
    let st = worker_limit_state(&run.0, &roomy());
    assert_eq!(st["learned"]["count"], 5);
    assert_eq!(st["auto"], 6, "워커 1개가 가벼우면 최대(6)까지");
    assert!(worker_limit_text(&st).contains("워커 1개당 약 0.5GB·CPU 8%로 학습(5회)"), "{}", worker_limit_text(&st));
}

// ---- 오퍼레이터 컴퓨터 목록(app/test/computers.test.mjs) ----
fn pc(over: Value) -> Value {
    let mut base = json!({ "name": "작업실 PC", "host": "192.168.0.10", "user": "", "port": "" });
    for (k, v) in over.as_object().cloned().unwrap_or_default() {
        base[k] = v;
    }
    base
}
fn checked(list: Value) -> Result<Vec<Value>, String> {
    check_computers(Some(&list))
}

#[test]
fn a_computer_needs_a_name_and_an_address_and_is_trimmed() {
    assert_eq!(
        checked(json!([pc(json!({ "name": "  작업실 PC ", "host": " build.local ", "user": " dev ", "port": "2222" })), pc(json!({ "name": "b", "host": "fe80::1" }))])).unwrap(),
        [json!({ "name": "작업실 PC", "host": "build.local", "user": "dev", "port": 2222 }), json!({ "name": "b", "host": "fe80::1", "user": "", "port": null })]
    );
    assert!(checked(json!([])).unwrap().is_empty());
    assert_eq!(checked(json!([pc(json!({ "user": "DOMAIN\\dev", "port": 22 }))])).unwrap()[0]["port"], 22);
}

#[test]
fn addresses_and_users_that_look_like_options_or_hold_spaces_are_refused() {
    let long = "x".repeat(254);
    for host in ["", "-oProxyCommand=x", "a b", "a;b", "a\nb", "host/path", "user@host", "$(x)", long.as_str()] {
        assert!(checked(json!([pc(json!({ "host": host }))])).is_err(), "{host:?}");
    }
    let long_user = "x".repeat(65);
    for user in ["-l", "a b", "a;b", long_user.as_str()] {
        assert!(checked(json!([pc(json!({ "user": user }))])).is_err(), "{user:?}");
    }
}

#[test]
fn names_are_unique_ports_are_in_range_and_the_list_is_bounded() {
    let error = |list: Value| checked(list).unwrap_err();
    let long = "x".repeat(41);
    for name in ["", "   ", long.as_str(), "a\tb"] {
        assert!(error(json!([pc(json!({ "name": name }))])).contains("이름"), "{name:?}");
    }
    assert!(error(json!([pc(json!({ "name": "A" })), pc(json!({ "name": "a" }))])).contains("같은 이름"));
    for port in [json!(0), json!(65536), json!("1.5"), json!("abc"), json!(-1)] {
        assert!(error(json!([pc(json!({ "port": port }))])).contains("포트"), "{port}");
    }
    let many = |n: usize| Value::Array((0..n).map(|i| pc(json!({ "name": format!("c{i}") }))).collect());
    assert!(checked(many(32)).is_ok());
    assert!(error(many(33)).contains("32대"));
    for bad in [json!(null), json!("x"), json!({}), json!([null]), json!([5])] {
        assert!(checked(bad.clone()).is_err(), "{bad}");
    }
}
