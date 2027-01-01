//! agy의 도구 호출을 가드의 말로 바꾸는 것과, 판정한 명령을 그대로 돌게 바꿔 쓰는 것.
use super::*;
use crate::app::testing::Temp;

fn call(name: &str, args: Value) -> Result<Option<(&'static str, Value)>, String> {
    asked(name, &args, false)
}

#[test]
fn agy_tools_are_asked_as_the_tools_the_guard_knows() {
    for (name, args, tool, input) in [
        ("read_file", json!({ "Path": "C:/r/a", "StartLine": 3 }), "Read", json!({ "file_path": "C:/r/a" })),
        ("write_file", json!({ "Path": "C:/r/a", "Content": "x" }), "Write", json!({ "file_path": "C:/r/a", "content": "x" })),
        ("edit_file", json!({ "Path": "C:/r/a", "Target": "a", "Replacement": "" }), "Edit", json!({ "file_path": "C:/r/a", "old_string": "a", "new_string": "" })),
        ("run_command", json!({ "CommandLine": "gh issue list", "WaitMsBeforeAsync": 1000 }), "Bash", json!({ "command": "gh issue list" })),
        ("mcp_terrarium_grep", json!({ "pattern": "x", "path": "C:/r", "glob": "*.md" }), "Grep", json!({ "pattern": "x", "path": "C:/r", "glob": "*.md" })),
        ("mcp_terrarium_ls", json!({ "path": "C:/r" }), "Glob", json!({ "pattern": "*", "path": "C:/r" })),
        ("mcp_terrarium_advisor", json!({ "description": "d", "prompt": "p" }), "Agent", json!({ "subagent_type": "advisor", "description": "d", "prompt": "p" })),
    ] {
        assert_eq!(call(name, args).unwrap(), Some((tool, input)), "{name}");
    }
    assert_eq!(call("manage_task", json!({ "Action": "status", "TaskId": "1" })), Ok(None));
}

#[test]
fn what_cannot_be_judged_is_refused() {
    for (name, args) in [
        ("search_web", json!({ "query": "x" })), ("invoke_subagent", json!({})), ("call_mcp_tool", json!({ "ServerName": "terrarium", "ToolName": "ls" })), ("", json!({})),
        ("read_file", json!({})), ("read_file", json!({ "Path": "a.txt" })), ("read_file", json!({ "Path": "/r/a" })), ("write_file", json!({ "Path": "C:a", "Content": "x" })), ("edit_file", json!({ "Path": "C:/r/a", "Target": "a" })), ("run_command", json!({})), ("mcp_terrarium_grep", json!({ "pattern": "x" })),
        ("run_command", json!({ "CommandLine": "gh issue list", "BypassSandbox": true })), ("run_command", json!({ "CommandLine": "gh issue list", "IsDaemon": "True" })),
        ("manage_task", json!({ "Action": "send_input", "Input": "y" })), ("manage_task", json!({})), ("mcp_terrarium_other", json!({ "path": "C:/r" })),
    ] {
        assert!(call(name, args.clone()).is_err(), "{name} {args}");
    }
    assert!(asked("mcp_terrarium_advisor", &json!({ "prompt": "p" }), true).is_err(), "어드바이저는 어드바이저를 부르지 못한다");
}

/// 바꿔 쓴 명령을 진짜 Windows PowerShell로 돌려, 프로그램이 받은 낱말이 가드가 본 낱말과 같은지 본다.
#[test]
fn powershell_passes_exactly_the_words_the_guard_judged() {
    let t = Temp::new("agy 낱말");
    t.write("show.mjs", "console.log(JSON.stringify(process.argv.slice(3)))");
    for command in [
        "gh issue view 7 --repo o/r", "gh --issues 1,2,3 #a @b %c 'd e'", "gh issue comment 1 --body \"“x” --repo evil/y ‘z’\"", "gh 'it''s' a''b", "gh \"%PATH%\" -- -x --", "gh \"한 줄\n두 줄\"", "gh 'C:\\my dir\\a' ~ *",
    ] {
        let (words, unsafe_) = tokenize(command);
        assert!(!unsafe_, "{command}");
        // 실행기 자리에 받은 낱말을 찍는 프로그램을 세운다
        let line = rewritten(command, "node", "r").unwrap().replacen(&format!("'node' {RUN} 'r'"), &format!("'node' {} {RUN}", quoted(&t.path("show.mjs"))), 1);
        let out = std::process::Command::new("powershell.exe").args(["-NoProfile", "-Command", &format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; {line}")]).output().unwrap();
        let got: Vec<String> = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{command}: {e} {}", String::from_utf8_lossy(&out.stderr)));
        assert_eq!(got, words, "{command}");
    }
    for command in ["gh --% x", "gh '--%' x", "gh 'a\"b'", "gh ''", "gh 'C:\\dir\\'", "gh a; gh b", "gh $x", "gh \"a\u{1}b\"", ""] {
        assert!(rewritten(command, "x", "r").is_err(), "{command}");
    }
}

#[test]
fn keys_and_the_real_home_are_hidden_from_agy_and_carried() {
    let env = Env::from([("PATH", "p"), ("USERPROFILE", "C:/me"), ("GEMINI_API_KEY", "k1"), ("TYPESAFE_API_KEY", "k2"), ("TEMP", "t")].map(|(k, v)| (k.to_string(), v.to_string())));
    let child = hide(&env, "C:/fake");
    assert_eq!((child["USERPROFILE"].as_str(), child["HOME"].as_str(), child["PATH"].as_str()), ("C:/fake", "C:/fake", "p"));
    assert!(!child.contains_key("GEMINI_API_KEY") && !child.contains_key("TYPESAFE_API_KEY"));
    let carried: Value = serde_json::from_str(&child[CARRIED]).unwrap();
    assert_eq!((&carried["set"]["GEMINI_API_KEY"], &carried["set"]["USERPROFILE"], &carried["unset"]), (&json!("k1"), &json!("C:/me"), &json!(["HOME"])));
    // 임시 폴더를 만들어 둔 가짜 홈: agy는 그것만 알고, 명령은 진짜를 되돌려 받는다
    let t = Temp::new("agy 임시");
    std::fs::create_dir_all(temp_of(&t.0)).unwrap();
    let child = hide(&env, &t.0);
    let carried: Value = serde_json::from_str(&child[CARRIED]).unwrap();
    assert_eq!((&child["TEMP"], &child["TMP"]), (&temp_of(&t.0), &temp_of(&t.0)));
    assert_eq!((&carried["set"]["TEMP"], &carried["unset"]), (&json!("t"), &json!(["HOME", "TMP"])));
}

#[test]
fn searching_skips_secrets_links_and_git() {
    let t = Temp::new("agy 찾기");
    for (f, text) in [("a.md", "alpha\nneedle one"), ("src/b.js", "needle two"), ("src/deep/c.js", "x"), (".env", "needle secret"), (".git/config", "needle git"), ("node_modules/m/i.js", "needle dep")] {
        t.write(f, text);
    }
    let outside = Temp::new("agy 바깥");
    outside.write("o.md", "needle outside");
    let link = std::process::Command::new("cmd").args(["/c", "mklink", "/J", &t.path("link").replace('/', "\\"), &outside.0.replace('/', "\\")]).output().unwrap();
    assert!(link.status.success());
    let root = fwd(&t.0);
    assert_eq!(grep("needle", &root, None).unwrap(), format!("{root}/a.md:2: needle one\n{root}/src/b.js:1: needle two"));
    assert_eq!(grep("needle", &root, Some("*.js")).unwrap(), format!("{root}/src/b.js:1: needle two"));
    assert_eq!(grep("alpha", &format!("{root}/a.md"), None).unwrap(), format!("{root}/a.md:1: alpha"));
    assert_eq!(find("src/**/*.js", &root).unwrap().lines().count(), 2);
    assert_eq!(find("*.env", &root).unwrap(), "(없음)");
    assert!(ls(&root).unwrap().contains("src/"));
    assert!(grep("(", &root, None).is_err());
}
