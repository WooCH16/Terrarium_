//! 계정 상태는 답을 정해 둔 실행기로, 로그인 스크립트는 진짜 cmd와 가짜 프로그램으로 본다.
use super::*;
use crate::app::testing::Temp;
use std::os::windows::process::CommandExt;
use std::process::Command;

fn out(status: i64, stdout: &str, stderr: &str) -> Out {
    Out { status: Some(status), stdout: stdout.into(), stderr: stderr.into(), ..Default::default() }
}
/// 프로그램이 모두 있는 환경. 실제로 부르지는 않는다.
fn env_with(t: &Temp, programs: &[&str]) -> Env {
    let mut env = Env::from([("PATH".to_string(), String::new()), ("TEMP".to_string(), t.0.clone())]);
    for p in ["claude", "gh", "agy", "pi"] {
        let file = t.path(&format!("{p}.exe"));
        if programs.contains(&p) {
            t.write(&format!("{p}.exe"), "");
        }
        env.insert(format!("HARNESS_{}_BIN", p.to_uppercase()), file);
    }
    env
}
fn read(t: &Temp, programs: &[&str], ids: &[&str], answer: impl Fn(&str, &[String]) -> Out + Sync) -> Value {
    let env = env_with(t, programs);
    let exec = |c: Call| answer(c.bin.rsplit('/').next().unwrap(), c.args);
    Ask { env: &env, keys: &[], exec: &exec }.state(ids)
}

#[test]
fn logged_in_accounts_show_their_names() {
    let t = Temp::new("accounts");
    let v = read(&t, &["claude", "gh", "pi"], &IDS, |bin, _| match bin {
        "claude.exe" => out(0, r#"{"loggedIn":true,"email":"me@example.com"}"#, ""),
        "gh.exe" => out(0, "octocat\n", ""),
        _ => out(0, "ready\n", ""),
    });
    assert_eq!(v["claude"], json!({ "installed": true, "ok": true, "name": "me@example.com", "why": null }));
    assert_eq!(v["gh"]["name"], "octocat");
    assert_eq!((&v["pi-meta"]["ok"], &v["pi"]["ok"]), (&json!(true), &json!(true)));
}

#[test]
fn signed_out_missing_and_unreadable_are_three_different_answers() {
    let t = Temp::new("accounts");
    let signed_out = read(&t, &["claude", "gh", "pi"], &IDS, |bin, _| match bin {
        "claude.exe" => out(1, r#"{"loggedIn":false}"#, ""),
        "gh.exe" => out(4, "", "To get started with GitHub CLI, please run:  gh auth login"),
        _ => out(1, "not_ready\n", ""),
    });
    for id in ["claude", "gh", "pi-meta"] {
        assert_eq!(signed_out[id], json!({ "installed": true, "ok": false, "name": null, "why": null }), "{id}");
    }
    let broken = read(&t, &["claude", "gh", "pi"], &IDS, |bin, _| match bin {
        "gh.exe" => out(1, "", "error connecting to api.github.com"),
        _ => out(2, "", "boom"),
    });
    for id in ["claude", "gh", "pi-meta"] {
        assert_eq!((&broken[id]["ok"], &broken[id]["why"]), (&json!(false), &json!(UNREAD)), "{id}");
    }
    let gone = read(&Temp::new("accounts"), &[], &IDS, |_, _| panic!("없는 프로그램은 부르지 않는다"));
    assert!(IDS.iter().all(|id| gone[id]["installed"] == false));
}

#[test]
fn only_the_asked_rows_are_read() {
    let t = Temp::new("accounts");
    let v = read(&t, &["claude", "gh", "pi"], &["gh"], |bin, _| { assert_eq!(bin, "gh.exe"); out(0, "octocat", "") });
    assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["gh"]);
}

// ---- 로그인 스크립트: 진짜 cmd ----
/// 부른 명령줄을 적는 가짜 프로그램. npm은 Pi도 만든다.
fn bench(programs: &[&str], failing: &str) -> Temp {
    let t = Temp::new("login 창 시험");
    for p in programs {
        let code = if *p == failing { 1 } else { 0 };
        let make = if *p == "npm" && code == 0 { "copy \"%~dp0pi.tpl\" \"%~dp0pi.cmd\" >nul\r\n" } else { "" };
        t.write(&format!("bin/{p}.cmd"), format!("@echo off\r\necho {p} %*>>\"%~dp0calls.txt\"\r\n{make}exit /b {code}\r\n"));
    }
    t.write("bin/pi.tpl", "@echo off\r\necho pi %*>>\"%~dp0calls.txt\"\r\nexit /b 0\r\n");
    t.write("bin/calls.txt", "");
    t
}
fn run_script(t: &Temp, id: &str) -> (i32, String, Vec<String>) {
    t.write("login.cmd", login_script(id).unwrap());
    let system = std::env::var("SystemRoot").unwrap() + "\\System32";
    let r = Command::new(format!("{system}\\cmd.exe"))
        .raw_arg(format!("/d /s /c \"\"{}\"\"", t.path("login.cmd").replace('/', "\\")))
        .env("PATH", format!("{};{system}", t.path("bin").replace('/', "\\")))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let calls = t.read("bin/calls.txt").lines().map(|l| l.trim().to_string()).collect();
    (r.status.code().unwrap(), String::from_utf8_lossy(&r.stdout).into_owned() + &String::from_utf8_lossy(&r.stderr), calls)
}

#[test]
fn claude_opens_its_login_and_not_a_session() {
    let (code, said, calls) = run_script(&bench(&["claude"], ""), "claude");
    assert_eq!((code, calls), (0, vec!["claude auth login".to_string()]), "{said}");
    assert!(said.contains("끝났습니다"), "{said}");
}

#[test]
fn meta_installs_pi_first_only_when_it_is_missing() {
    let install = format!("npm install -g --ignore-scripts {PI_PACKAGE}");
    let (code, said, calls) = run_script(&bench(&["npm"], ""), "pi-meta");
    assert_eq!((code, calls), (0, vec![install.clone(), "pi auth login meta".into()]), "{said}");
    assert!(said.contains("Pi를 설치합니다"), "{said}");
    let (code, said, calls) = run_script(&bench(&["npm", "pi"], ""), "pi-meta");
    assert_eq!((code, calls), (0, vec!["pi auth login meta".to_string()]), "{said}");
    assert!(!said.contains("설치합니다"), "{said}");
    let (code, _, calls) = run_script(&bench(&["npm"], ""), "pi");
    assert_eq!((code, calls), (0, vec![install]), "설치만 한다");
}

#[test]
fn a_failure_stops_there_and_says_why() {
    let (code, said, calls) = run_script(&bench(&["npm"], "npm"), "pi-meta");
    assert_eq!((code, calls.len()), (1, 1), "설치하지 못했으면 로그인하지 않는다: {said}");
    assert!(said.contains("Pi를 설치하지 못했습니다") && !said.contains("끝났습니다"), "{said}");
    let (code, said, calls) = run_script(&bench(&[], ""), "pi-meta");
    assert!(code == 1 && calls.is_empty() && said.contains("nodejs.org"), "{said}");
    let (code, said, _) = run_script(&bench(&["claude"], "claude"), "claude");
    assert!(code == 1 && said.contains("로그인을 끝내지 못했습니다"), "{said}");
    let (code, said, _) = run_script(&bench(&[], ""), "gh");
    assert!(code == 1 && said.contains("cli.github.com"), "{said}");
    assert_eq!(login_script("other"), None);
}

#[test]
fn the_pi_version_is_the_one_ci_tests() {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../.github/ci-tools/package.json")).unwrap()).unwrap();
    let (name, version) = PI_PACKAGE.rsplit_once('@').unwrap();
    assert_eq!(v["dependencies"][name], version);
}

#[test]
fn programs_installed_later_are_found_without_reordering() {
    let more = ["c:\\windows\\;C:\\Node".to_string(), "C:\\Users\\a\\npm".into(), String::new()];
    assert_eq!(wider_path("C:\\Windows;C:\\git", &more), "C:\\Windows;C:\\git;C:\\Node;C:\\Users\\a\\npm");
    assert_eq!(wider_path("", &["C:\\a".into()]), "C:\\a");
}

#[test]
fn antigravity_says_signed_in_signed_out_or_unread() {
    let t = Temp::new("accounts");
    t.write("agy.exe", "");
    let env = Env::from([("PATH".to_string(), String::new()), ("TEMP".to_string(), t.0.clone()), ("HARNESS_AGY_BIN".to_string(), t.path("agy.exe"))]);
    let ask = |o: Out| {
        let exec = move |c: Call| { assert_eq!(c.args, ["login", "--status"]); o.clone() };
        Ask { env: &env, keys: &[], exec: &exec }.state(&["agy"])["agy"].clone()
    };
    assert_eq!(ask(out(0, "Signed in as me@example.com (Google OAuth).\n", "")), yes(Some("me@example.com".into())));
    assert_eq!(ask(out(0, "Signed in.\n", "")), yes(None));
    assert_eq!(ask(out(1, "", "Error: not signed in; run 'agy.exe login' to sign in")), no(None));
    assert_eq!(ask(out(2, "", "flag provided but not defined: -status")), no(Some(UNREAD)));
    assert_eq!(read(&Temp::new("accounts"), &[], &["agy"], |_, _| panic!("없는 프로그램은 부르지 않는다"))["agy"]["installed"], false);
}

#[test]
fn antigravity_is_read_without_the_keys_kept_in_the_app() {
    let run = Temp::new("accounts-secrets");
    let env = crate::app::testing::env_with_secrets(&run);
    let keys = [("META_API_KEY".to_string(), "secret".to_string())];
    let v = Ask { env: &env, keys: &keys, exec: &crate::app::services::run }.state(&["agy"]);
    assert_eq!(v["agy"], yes(Some("me@example.com".into())));
    assert_eq!(crate::app::testing::agy_calls_without_secrets(&run), ["login"]);
}

#[test]
fn antigravity_opens_its_login() {
    let (code, said, calls) = run_script(&bench(&["agy"], ""), "agy");
    assert_eq!((code, calls), (0, vec!["agy login".to_string()]), "{said}");
    let (code, said, _) = run_script(&bench(&[], ""), "agy");
    assert!(code == 1 && said.contains("antigravity.google"), "{said}");
}

/// 진짜 npm으로 임시 폴더에 깐다(네트워크를 쓴다). 이 컴퓨터의 Pi는 건드리지 않는다.
///   cargo test --lib real_pi -- --ignored --nocapture
#[test]
#[ignore]
fn a_real_pi_is_installed_when_there_is_none() {
    let t = Temp::new("pi 설치");
    let own = t.path("npm").replace('/', "\\");
    std::fs::create_dir_all(&own).unwrap();
    t.write("login.cmd", login_script("pi").unwrap());
    let others: Vec<String> = std::env::var("PATH").unwrap().split(';').filter(|d| !std::path::Path::new(d).join("pi.cmd").exists()).map(str::to_string).collect();
    let cmd = |line: String| Command::new(std::env::var("ComSpec").unwrap()).raw_arg(line).env("PATH", format!("{};{own}", others.join(";"))).env("npm_config_prefix", &own).stdin(std::process::Stdio::null()).output().unwrap();
    assert!(!cmd("/d /c where pi".into()).status.success(), "처음에는 없다");
    let r = cmd(format!("/d /s /c \"\"{}\"\"", t.path("login.cmd").replace('/', "\\")));
    println!("{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    assert!(r.status.success());
    let version = cmd("/d /c pi --version".into());
    let said = String::from_utf8_lossy(&version.stdout).trim().to_string() + String::from_utf8_lossy(&version.stderr).trim();
    assert!(said.contains(PI_PACKAGE.rsplit_once('@').unwrap().1), "{said}");
}
