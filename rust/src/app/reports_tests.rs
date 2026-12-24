use super::*;
use crate::app::testing::Temp;

fn env() -> Env {
    [("USERPROFILE", r"C:\Users\mira"), ("USERNAME", "mira"), ("COMPUTERNAME", "MIRA-PC"), ("META_API_KEY", "plain-looking-value"), ("PATH", r"C:\Windows")]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
fn reports(dir: &Temp) -> Reports {
    Reports::new(&dir.path("reports"), "0.4.0-beta.1", "10.0.26300", &env())
}
const DIRTY: &str = r#"열지 못함: C:\Users\mira\work\a.txt, c:/users/MIRA/b, MIRA-PC, someone@example.com, https://github.com/owner/private-repo/issues/3, key=plain-looking-value"#;

#[test]
fn records_one_file_and_counts_repeats() {
    let t = Temp::new("reports-count");
    let r = reports(&t);
    assert!(r.list().is_empty(), "폴더가 없어도 빈 목록이다");
    r.record_at(Kind::Panic, "rust/shell/src/main.rs:10", "하나", 1_000);
    r.record_at(Kind::Panic, "rust/shell/src/main.rs:10", "둘", 2_000);
    r.record_at(Kind::Screen, "tower/app.js:5:7", "셋", 3_000);
    let all = r.list();
    assert_eq!(all.len(), 2);
    assert_eq!((all[0]["kind"].as_str(), all[0]["count"].as_u64()), (Some("screen"), Some(1)), "최근 것이 먼저다");
    assert_eq!((all[1]["count"].as_u64(), all[1]["first"].as_i64(), all[1]["last"].as_i64(), all[1]["message"].as_str()), (Some(2), Some(1_000), Some(2_000), Some("둘")));
    assert_eq!((all[1]["version"].as_str(), all[1]["os"].as_str()), (Some("0.4.0-beta.1"), Some("10.0.26300")));
    r.clear();
    assert!(r.list().is_empty());
}

#[test]
fn keeps_only_recent_twenty() {
    let t = Temp::new("reports-keep");
    let r = reports(&t);
    r.record_at(Kind::Screen, "old.js:1", "", 0);
    for i in 0..25i64 {
        r.record_at(Kind::Screen, &format!("a.js:{i}"), "", KEEP_MS + 1 + i);
    }
    let all = r.list();
    assert_eq!(all.len(), MAX_RECORDS);
    assert_eq!((all[0]["place"].as_str(), all[19]["place"].as_str()), (Some("a.js:24"), Some("a.js:5")));
    r.record_at(Kind::Screen, "new.js:1", "", KEEP_MS * 3);
    assert_eq!(r.list().len(), 1, "30일이 지난 것은 지운다");
}

#[test]
fn an_unwritable_folder_is_ignored() {
    let t = Temp::new("reports-blocked");
    t.write("reports", "폴더가 아니라 파일");
    let r = reports(&t);
    r.record(Kind::Panic, "a.rs:1", "x");
    r.skip_unsent();
    r.clear();
    assert!(r.list().is_empty());
    assert_eq!(t.read("reports"), "폴더가 아니라 파일");
}

#[test]
fn a_record_hides_personal_words() {
    let t = Temp::new("reports-scrub");
    let r = reports(&t);
    r.record(Kind::Panic, "a.rs:1", DIRTY);
    r.record(Kind::Panic, "b.rs:1", &format!("token ghp_{}", "a".repeat(36)));
    r.record(Kind::Panic, "c.rs:1", &"가".repeat(9_000));
    let text = Value::Array(r.list()).to_string().to_lowercase();
    for word in ["mira", "example.com", "private-repo", "plain-looking-value", "ghp_"] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    assert!(text.contains("열지 못함"), "나머지 글은 남는다");
    assert!(r.list().iter().all(|x| x["message"].as_str().unwrap().chars().count() <= MAX_MESSAGE));
}

#[test]
fn source_places_never_carry_the_build_folder() {
    for (file, want) in [
        (r"src\main.rs", "rust/shell/src/main.rs:7"),
        (r"C:\Users\mira\work\rust\src\app\flow.rs", "rust/src/app/flow.rs:7"),
        (r"C:\Users\mira\x\rust\shell\src\term.rs", "rust/shell/src/term.rs:7"),
        (r"C:\Users\mira\cargo\registry\src\index.crates.io-1949cf8c6b5b557f\ureq-2.12.1\src\agent.rs", "crate/ureq-2.12.1/src/agent.rs:7"),
        ("/rustc/0123456789abcdef/library/core/src/option.rs", "std/library/core/src/option.rs:7"),
        (r"D:\mira\build.rs", "other/build.rs:7"),
        (r"D:\한글 폴더\파 일.rs", "unknown"),
    ] {
        assert_eq!(source_place(file, 7), want, "{file}");
    }
}

#[test]
fn screen_places_name_only_our_files() {
    assert_eq!(screen_place("http://app.localhost/tower/app.js?x=C:/Users/mira", 3, 9), "tower/app.js:3:9");
    assert_eq!(screen_place("http://app.localhost/node_modules/@xterm/xterm/lib/xterm.js", 1, 2), "node_modules/@xterm/xterm/lib/xterm.js:1:2");
    for other in ["", "https://example.com/a.js", "http://app.localhost.example/a.js", "http://app.localhost/", "http://app.localhost/한글.js"] {
        assert_eq!(screen_place(other, 3, 9), "screen", "{other}");
    }
}

/// 보내는 칸이 늘면 실패한다. 늘리려면 ADR 0018과 docs/code-signing-policy*.md도 함께 고친다.
#[test]
fn an_event_has_exactly_the_allowed_fields() {
    let t = Temp::new("reports-event");
    let r = reports(&t);
    r.record_at(Kind::Screen, "tower/app.js:3:9", DIRTY, 1_500);
    let id = "0123456789abcdef0123456789abcdef";
    assert_eq!(
        event(&r.list()[0], id).unwrap(),
        json!({
            "event_id": id, "timestamp": 1.5, "platform": "other", "level": "error", "release": "terrarium@0.4.0-beta.1",
            "sdk": { "name": "terrarium", "version": "0.4.0-beta.1", "settings": { "infer_ip": "never" } },
            "contexts": { "os": { "name": "Windows", "version": "10.0.26300" } },
            "tags": { "kind": "screen" }, "extra": { "count": 1 }, "fingerprint": ["screen", "tower/app.js:3:9"],
            "exception": { "values": [{ "type": "screen", "value": "tower/app.js:3:9", "stacktrace": { "frames": [{ "filename": "tower/app.js", "in_app": true, "lineno": 3, "colno": 9 }] } }] },
        })
    );
}

#[test]
fn an_edited_record_cannot_smuggle_text() {
    let good = json!({ "kind": "panic", "place": "a.rs:1", "version": "0.4.0", "os": "10.0.1", "count": 2, "last": 1 });
    assert!(event(&good, "x").is_some());
    for (key, value) in [("kind", "C:/Users/mira"), ("place", r"C:\Users\mira\a.rs:1"), ("place", "글 메시지"), ("version", "mira pc"), ("version", "")] {
        let mut bad = good.clone();
        bad[key] = json!(value);
        assert!(event(&bad, "x").is_none(), "{key}={value}");
    }
    let mut os = good.clone();
    os["os"] = json!("MIRA-PC");
    os["message"] = json!("비밀");
    let sent = event(&os, "x").unwrap().to_string();
    assert!(!sent.contains("MIRA") && !sent.contains("비밀"), "{sent}");
}

#[test]
fn an_envelope_declares_its_length() {
    let e = json!({ "event_id": "ab", "x": "가\n나" });
    let text = envelope(&e, 0);
    let lines: Vec<&str> = text.split('\n').collect();
    assert_eq!(lines.len(), 4, "머리, 항목 머리, 내용, 끝 줄바꿈");
    assert_eq!(serde_json::from_str::<Value>(lines[0]).unwrap(), json!({ "event_id": "ab", "sent_at": "1970-01-01T00:00:00.000Z" }));
    assert_eq!(serde_json::from_str::<Value>(lines[1]).unwrap(), json!({ "type": "event", "length": lines[2].len() }));
    assert_eq!(serde_json::from_str::<Value>(lines[2]).unwrap(), e);
}

#[test]
fn sends_each_error_once_a_day_and_skips_old_ones() {
    let t = Temp::new("reports-due");
    let r = reports(&t);
    let day = RESEND_MS;
    r.record_at(Kind::Panic, "a.rs:1", "", day);
    r.skip_unsent();
    assert!(r.due(day * 2).is_empty(), "켜기 전의 기록은 보내지 않는다");
    r.record_at(Kind::Panic, "a.rs:1", "", day * 2);
    let due = r.due(day * 2);
    assert_eq!(due.len(), 1);
    r.record_at(Kind::Panic, "a.rs:1", "", day * 2 + 1);
    r.mark_sent(&due[0], day * 2 + 2);
    assert!(r.due(day * 2 + 3).is_empty(), "하루 안에는 다시 보내지 않는다");
    let again = r.due(day * 3 + 2);
    assert_eq!((again.len(), again[0]["count"].as_u64()), (1, Some(3)), "보내는 사이에 난 것은 다음에 보낸다");
    r.clear();
    r.mark_sent(&again[0], day * 4);
    assert!(r.list().is_empty(), "지운 기록을 되살리지 않는다");
}

#[test]
fn dsn_accepts_only_sentry_style_addresses() {
    let ok = |s: &str| Dsn::parse(s, false);
    assert_eq!(ok("https://abc123@o12.ingest.de.sentry.io/456 \n"), Some(Dsn { url: "https://o12.ingest.de.sentry.io/api/456/envelope/".into(), key: "abc123".into() }));
    assert_eq!(ok("https://abc@sentry.example.com:8443/sub/1").unwrap().url, "https://sentry.example.com:8443/sub/api/1/envelope/");
    for bad in ["", "abc", "http://abc@o1.ingest.sentry.io/1", "https://o1.ingest.sentry.io/1", "https://abc@o1.ingest.sentry.io/", "https://abc@o1.ingest.sentry.io/x", "https://abc@o1.ingest.sentry.io/1?a=1", "http://abc@127.0.0.1:9/1"] {
        assert_eq!(ok(bad), None, "{bad}");
    }
    assert!(Dsn::parse("http://abc@127.0.0.1:9/1", true).is_some());
    assert!(Dsn::parse("http://abc@127.0.0.1.example/1", true).is_none());
}

#[test]
fn a_held_lock_does_not_hang() {
    let t = Temp::new("reports-lock");
    let r = reports(&t);
    let _held = r.lock.lock().unwrap();
    r.record(Kind::Panic, "a.rs:1", "x"); // 잠근 채로 panic이 난 때와 같다
    assert!(r.read_all().is_empty());
}
