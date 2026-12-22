//! 골든 재생: Node 판이 계산한 기대값을 얼려 둔 파일(rust/tests/golden)을 Node 없이 Rust 구현에 다시 넣어 같은지 본다.
//! 파일은 `node scripts/parity/freeze-golden.mjs`가 만든다(만들 때만 Node가 필요하다). manifest.json의 줄 수와 해시가 다르면 실패한다.
//! 함수 재생은 `policy-replay`·`fn-replay` 실행 파일의 "외부 구현의 약속"(표준입력 한 줄 → 표준출력 한 줄)을 쓴다.
//! 판정 코퍼스(1,759건)와 함수 코퍼스(1,181건)도 같은 방식으로 재생한다(scripts/parity/data).
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// 줄 끝은 LF로 맞춰 읽는다(윈도우에서 체크아웃하면 git이 CRLF로 바꿀 수 있고, manifest의 해시는 LF 기준이다).
fn read(path: PathBuf) -> String {
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())).replace("\r\n", "\n")
}

fn golden(name: &str) -> String {
    read(manifest_dir().join("tests").join("golden").join(name))
}

fn parity_data(name: &str) -> String {
    read(manifest_dir().join("..").join("scripts").join("parity").join("data").join(name))
}

/// 실행 파일에 입력 줄을 모두 넣고 출력 줄을 받는다(입력을 쓰는 동안 출력이 막히지 않게 스레드로 쓴다).
fn replay(bin: &str, input: &str) -> Vec<String> {
    // 골든 파일은 작업 폴더가 드라이브 루트(C:\)인 상태에서 만들었다. "/c" 같은 경로가 현재 드라이브를 따라 풀리므로 같은 곳에서 띄운다.
    let root = if cfg!(windows) { "C:\\" } else { "/" };
    let mut child = Command::new(bin).current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap_or_else(|e| panic!("{bin}: {e}"));
    let mut stdin = child.stdin.take().unwrap();
    let data = input.to_string();
    let writer = std::thread::spawn(move || {
        stdin.write_all(data.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(out.status.success(), "{bin} 종료 {:?}: {}", out.status.code(), String::from_utf8_lossy(&out.stderr).chars().take(400).collect::<String>());
    String::from_utf8(out.stdout).unwrap().lines().filter(|l| !l.is_empty()).map(str::to_string).collect()
}

fn rows(text: &str) -> Vec<&str> {
    text.lines().filter(|l| !l.is_empty()).collect()
}

/// JSON 글자열 안의 짝 없는 서로게이트 이스케이프(\ud800 같은 것)를 U+FFFD로 바꾼다. Rust 문자열은 그것을 담을 수 없고,
/// 구현의 출력은 이미 U+FFFD라서 기대값도 같게 맞춘다(replay-fn.mjs의 toWellFormed와 같다).
fn well_formed(line: &str) -> String {
    let b: Vec<char> = line.chars().collect();
    let hex = |i: usize| -> Option<u32> { (i + 6 <= b.len() && b[i] == '\\' && b[i + 1] == 'u').then(|| u32::from_str_radix(&b[i + 2..i + 6].iter().collect::<String>(), 16).ok()).flatten() };
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != '\\' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        match hex(i) {
            Some(h) if (0xD800..0xDC00).contains(&h) => {
                if hex(i + 6).is_some_and(|l| (0xDC00..0xE000).contains(&l)) {
                    out.extend(&b[i..i + 12]);
                    i += 12;
                } else {
                    out.push_str("\\ufffd");
                    i += 6;
                }
            }
            Some(h) if (0xDC00..0xE000).contains(&h) => {
                out.push_str("\\ufffd");
                i += 6;
            }
            Some(_) => {
                out.extend(&b[i..i + 6]);
                i += 6;
            }
            None => {
                // 다른 이스케이프(\\ \" \n …)는 두 글자를 그대로 둔다(\\ 뒤의 u를 이스케이프로 읽지 않게)
                out.push('\\');
                if i + 1 < b.len() {
                    out.push(b[i + 1]);
                }
                i += 2;
            }
        }
    }
    out
}

fn want(entry: &Value) -> Value {
    match entry.get("error") {
        Some(e) => serde_json::json!({ "error": e }),
        None => serde_json::json!({ "result": entry.get("result").cloned().unwrap_or(Value::Null) }),
    }
}

/// 소수부가 0인 수를 정수로 맞춘다.
fn js_numbers(v: Value) -> Value {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 9.0e15 => Value::from(f as i64),
            _ => Value::Number(n),
        },
        Value::Array(a) => Value::Array(a.into_iter().map(js_numbers).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, x)| (k, js_numbers(x))).collect()),
        other => other,
    }
}

/// 판정 코퍼스: 기록한 판정과 글자까지 같은지(JSON.stringify 비교와 같다: 키 순서 포함)
fn assert_policy(name: &str, text: &str) {
    let lines = rows(text);
    let got = replay(env!("CARGO_BIN_EXE_policy-replay"), text);
    assert_eq!(got.len(), lines.len(), "{name}: 응답 수");
    let mut bad = Vec::new();
    for (i, (line, got)) in lines.iter().zip(&got).enumerate() {
        let entry: Value = serde_json::from_str(&well_formed(line)).unwrap_or_else(|e| panic!("{name} {}번째 줄을 읽을 수 없다: {e}", i + 1));
        let got: Value = serde_json::from_str(got).unwrap();
        if want(&entry).to_string() != got.to_string() {
            bad.push(format!("{}번째: 기대 {} / 구현 {}", i + 1, want(&entry), got));
        }
    }
    assert!(bad.is_empty(), "{name}: {}건 다름\n{}", bad.len(), bad.iter().take(5).cloned().collect::<Vec<_>>().join("\n"));
}

/// 함수 코퍼스: 기록한 결과(또는 오류 문장)와 같은지
fn assert_fn(name: &str, text: &str) {
    let lines = rows(text);
    let got = replay(env!("CARGO_BIN_EXE_fn-replay"), text);
    assert_eq!(got.len(), lines.len(), "{name}: 응답 수");
    let mut bad = Vec::new();
    for (i, (line, got)) in lines.iter().zip(&got).enumerate() {
        let entry: Value = serde_json::from_str(&well_formed(line)).unwrap_or_else(|e| panic!("{name} {}번째 줄을 읽을 수 없다: {e}", i + 1));
        let got: Value = serde_json::from_str(got).unwrap();
        // 앱 로직의 결과는 화면(JS)이 읽는다. JS에는 800과 800.0이 같은 값이고 Node 대조(replay-fn.mjs)도 그렇게 본다.
        let app = entry["module"] == "app";
        let same = if app { js_numbers(want(&entry)) == js_numbers(got.clone()) } else { want(&entry) == got };
        if !same {
            let tag = format!("{}:{}", entry["module"].as_str().unwrap_or("?"), entry["fn"].as_str().unwrap_or("?"));
            bad.push(format!("{}번째 {tag}: 기대 {} / 구현 {}", i + 1, want(&entry), got));
        }
    }
    assert!(bad.is_empty(), "{name}: {}건 다름\n{}", bad.len(), bad.iter().take(5).map(|s| s.chars().take(400).collect::<String>()).collect::<Vec<_>>().join("\n"));
}

#[test]
fn golden_manifest_matches_files() {
    let manifest: Value = serde_json::from_str(&golden("manifest.json")).unwrap();
    let map = manifest.as_object().unwrap();
    assert!(!map.is_empty());
    for (name, meta) in map {
        let text = golden(name);
        assert_eq!(rows(&text).len() as u64, meta["rows"].as_u64().unwrap(), "{name}: 줄 수가 manifest와 다르다");
        assert_eq!(format!("{:x}", Sha256::digest(text.as_bytes())), meta["sha256"].as_str().unwrap(), "{name}: 해시가 manifest와 다르다(파일이 바뀌었다면 freeze-golden.mjs로 다시 만든다)");
    }
}

#[test]
fn replay_recorded_policy_corpus() {
    assert_policy("policy-corpus.jsonl", &parity_data("policy-corpus.jsonl"));
}

#[test]
fn replay_policy_variants() {
    assert_policy("policy-variants.jsonl", &golden("policy-variants.jsonl"));
}

#[test]
fn replay_recorded_function_corpus() {
    assert_fn("fn-corpus.jsonl", &parity_data("fn-corpus.jsonl"));
}

#[test]
fn replay_function_samples() {
    for name in ["fn-leaf.jsonl", "fn-ask.jsonl", "fn-merge.jsonl", "fn-run.jsonl", "fn-app.jsonl"] {
        assert_fn(name, &golden(name));
    }
}
