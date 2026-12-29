//! app/test의 재검사·폴더 바꾸기·메뉴 단축키·에이전트 목록 시험(robust, agents)을 옮긴 것.
use super::*;

// ---- 업데이트 뒤 사전 점검 재검사(원본 lib/recheck.mjs) ----
#[test]
fn a_passing_recheck_is_recorded_and_says_nothing() {
    let r = json!({ "ok": true, "report": { "ok": true, "checks": [] } });
    assert_eq!(recheck_outcome(&r), (Some(true), None));
}

#[test]
fn a_recheck_runs_only_for_an_older_pass() {
    let state = |prefs: Value| ui::preflight_state(&prefs, "0.3.15");
    assert_eq!(state(json!({ "preflightOk": true })), "stale", "버전 없는 옛 통과 기록이면 다시 점검한다");
    for prefs in [svc::preflight_record(true, "0.3.15"), svc::preflight_record(false, "0.3.14"), json!({})] {
        assert_ne!(state(prefs.clone()), "stale", "{prefs}");
    }
}

#[test]
fn a_failing_recheck_names_only_required_items_and_records_failure() {
    let r = json!({ "ok": true, "report": { "ok": false, "checks": [
        { "label": "gh 로그인", "ok": false, "required": true, "fix": "gh auth login 을 실행하세요" },
        { "label": "git", "ok": true, "required": true },
        { "label": "대상 원격", "ok": false, "required": false },
    ] } });
    let (record, why) = recheck_outcome(&r);
    let why = why.unwrap();
    assert_eq!(record, Some(false));
    assert!(why.contains("gh 로그인 — gh auth login 을 실행하세요"), "{why}");
    assert!(!why.contains("대상 원격") && !why.contains("git —"), "{why}");
}

#[test]
fn a_recheck_that_could_not_run_records_nothing() {
    let (record, why) = recheck_outcome(&json!({ "ok": false, "error": "node를 실행하지 못했습니다" }));
    assert_eq!(record, None, "적지 않아 다음 시작에 다시 한다");
    assert!(why.unwrap().contains("node를 실행하지 못했습니다"));
}

#[test]
fn callers_during_a_recheck_wait_for_the_same_one() {
    let mut waiting: Option<Vec<u8>> = None;
    assert!(join_waiting(&mut waiting, 1), "첫 번째가 점검을 시작한다");
    assert!(!join_waiting(&mut waiting, 2), "점검은 한 번");
    assert_eq!(waiting, Some(vec![1, 2]), "부른 쪽 모두에게 알린다");
}

// ---- 실행 폴더 바꾸기(원본 lib/switch.mjs) ----
#[test]
fn switching_asks_only_when_sessions_are_running() {
    let asked = switch_question(true, 2, "폴더를 바꿉니다").unwrap();
    assert_eq!(asked["buttons"], json!(["확인", "돌아가기"]));
    assert_eq!((&asked["defaultId"], &asked["cancelId"]), (&json!(1), &json!(1)), "기본은 돌아가기");
    assert!(asked["detail"].as_str().unwrap().contains("돌고 있는 세션 2개"));
    assert!(switch_question(true, 0, "x").is_none());
    assert!(switch_question(false, 2, "x").is_none());
}

// ---- 메뉴 단축키(원본 lib/menu.mjs) ----
#[test]
fn reload_is_f5_and_ctrl_r_is_left_to_the_terminal() {
    let preload = include_str!("preload.js");
    assert!(preload.contains("if (e.key === 'F5') { e.preventDefault(); send('menu:reload'); }"));
    assert!(!preload.contains("'r'") && !preload.contains("'R'"), "Ctrl+R을 잡지 않는다");
    // 웹뷰의 기본 단축키(Ctrl+R 다시 읽기 포함)는 꺼 둔다
    assert!(include_str!("main.rs").contains(".with_browser_accelerator_keys(false)"));
}

// ---- 에이전트 목록(원본 lib/agents.mjs) ----
fn harness(name: &str, config: Option<&str>) -> String {
    let dir = std::env::temp_dir().join(format!("terrarium-agents-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("operator")).unwrap();
    if let Some(text) = config {
        std::fs::write(dir.join("operator/operator.config.json"), text).unwrap();
    }
    std::fs::write(dir.join("agent.exe"), "").unwrap();
    dir.to_string_lossy().replace('\\', "/")
}
/// claude·agy는 있는 파일을, pi는 없는 파일을 가리킨다.
fn env(dir: &str) -> Env {
    let mut env = Env::new();
    env.insert("HARNESS_CLAUDE_BIN".into(), format!("{dir}/agent.exe"));
    env.insert("HARNESS_AGY_BIN".into(), format!("{dir}/agent.exe"));
    env.insert("HARNESS_PI_BIN".into(), format!("{dir}/none.exe"));
    env
}
const CONFIG: &str = r#"{"runners":{"claude":{"cli":"claude","modelId":"claude-x"},"gemini":{"cli":"pi","modelId":"google/gemini-x"},"muse":{"cli":"pi","modelId":"meta/muse-x"}}}"#;

#[test]
fn only_found_agents_are_detected_and_models_come_from_the_harness() {
    let dir = harness("found", Some(CONFIG));
    let list = agent_list(&env(&dir), &dir);
    let seen: Vec<Value> = list["agents"].as_array().unwrap().iter().map(|a| json!([a["id"], a["found"], a["path"], a["models"]])).collect();
    let exe = format!("{dir}/agent.exe");
    assert_eq!(json!(seen), json!([["claude", true, exe, ["claude-x"]], ["agy", true, exe, []], ["pi", false, null, ["google/gemini-x", "meta/muse-x"]]]));
    assert_eq!(list["tools"], json!(term::TOOLS.split(' ').collect::<Vec<_>>()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_run_list_never_shows_an_unsaved_folder_as_saved() {
    let runs = ["C:/r/a".to_string(), "C:/r/b".to_string()];
    for folders in [false, true] {
        assert_eq!(run_list(&runs, Some("C:/r/b"), folders)["current"], "C:/r/b");
        for saved in [None, Some(""), Some("C:/r/gone")] {
            assert_eq!(run_list(&runs, saved, folders)["current"], Value::Null, "{saved:?}");
        }
    }
    assert_eq!(run_list(&runs, None, false)["runs"], json!(runs));
}

#[test]
fn an_unreadable_config_still_lists_agents_without_models() {
    let dir = harness("bare", None);
    let list = agent_list(&env(&dir), &dir);
    let agents = list["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 3);
    assert!(agents.iter().all(|a| a["models"] == json!([])));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_login_window_is_waited_for_and_tells_how_it_ended() {
    const NO_WINDOW: u32 = 0x0800_0000; // 시험에서는 창을 띄우지 않는다
    let dir = std::env::temp_dir().join(format!("terrarium 로그인 & 시험-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str, body: &str| {
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        path.to_string_lossy().replace('\\', "/")
    };
    let cmd = std::env::var("ComSpec").unwrap();
    let began = Instant::now();
    assert!(run_login(&cmd, &file("ok.cmd", "@ping -n 2 127.0.0.1 >nul\r\n@exit /b 0\r\n"), NO_WINDOW));
    assert!(began.elapsed() >= Duration::from_millis(700), "끝날 때까지 기다린다");
    assert!(!run_login(&cmd, &file("bad.cmd", "@exit /b 1\r\n"), NO_WINDOW));
    assert!(!run_login("C:/없음/cmd.exe", "x", NO_WINDOW));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_registered_path_is_readable() {
    let paths = win::registered_paths();
    assert!(paths.iter().any(|p| p.to_ascii_lowercase().contains("\\system32")), "이 컴퓨터의 PATH");
    assert!(paths.iter().all(|p| !p.contains('%') && !p.contains('\0')), "변수를 풀어 읽는다");
}

/// 변수를 푼 글이 원래 글보다 짧으면 Windows는 원래 길이를 알려 주고, 끝난 자리 뒤에 원래 글의 꼬리가 남는다(문제 110).
#[test]
fn a_registered_path_that_shrinks_when_expanded_has_no_leftovers() {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{RegDeleteTreeW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_EXPAND_SZ};
    let key = HSTRING::from(format!("Software\\TerrariumTest-{}", std::process::id()));
    let key = PCWSTR(key.as_ptr());
    let raw: Vec<u16> = "%SystemRoot%\\system32;%SystemRoot%;C:\\Tools\\tail\\\0".encode_utf16().collect();
    let root = std::env::var("SystemRoot").unwrap();
    assert!(root.len() < "%SystemRoot%".len(), "푼 글이 짧아지는 경우여야 한다");
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, windows::core::w!("Path"), REG_EXPAND_SZ.0, Some(raw.as_ptr().cast()), (raw.len() * 2) as u32) }.ok().unwrap();
    let read = win::registered_path(HKEY_CURRENT_USER, key);
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key) }.ok().unwrap();
    assert_eq!(read.unwrap().to_lowercase(), format!("{root}\\system32;{root};C:\\Tools\\tail\\").to_lowercase());
}
