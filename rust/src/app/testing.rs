//! 앱 로직 시험이 함께 쓰는 것: 지워지는 임시 폴더.
use crate::port::exec::Env;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Temp(pub String);

impl Temp {
    pub fn new(name: &str) -> Temp {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("terrarium-app-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("임시 폴더");
        Temp(dir.to_string_lossy().replace('\\', "/"))
    }
    pub fn path(&self, rest: &str) -> String {
        format!("{}/{rest}", self.0)
    }
    /// 부모 폴더를 만들고 쓴다.
    pub fn write(&self, rest: &str, text: impl AsRef<[u8]>) {
        let file = self.path(rest);
        std::fs::create_dir_all(std::path::Path::new(&file).parent().expect("부모")).expect("폴더");
        std::fs::write(file, text).expect("쓰기");
    }
    pub fn read(&self, rest: &str) -> String {
        std::fs::read_to_string(self.path(rest)).expect("읽기")
    }
    pub fn json(&self, rest: &str) -> Value {
        serde_json::from_str(&self.read(rest)).expect("JSON")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 받은 인자와 환경 변수 이름을 적는 가짜 agy. 진짜 프로세스로 띄워, 앱의 환경에 있는 키가 보이는지 본다.
const FAKE_AGY: &str = r#"
import { appendFileSync } from 'node:fs';
const args = process.argv.slice(2);
appendFileSync(new URL('seen.jsonl', import.meta.url), JSON.stringify({ args, names: Object.keys(process.env) }) + '\n');
if (args[0] === '--version') console.log('1.6.3');
if (args[0] === 'login') console.log('Signed in as me@example.com (Google OAuth).');
if (args[0] === 'usage') console.log('Gemini Models\tWeekly Limit Remaining\t94%');
if (args[0] === 'models') console.log('gemini-4-neon-high\tGemini Neon (High)');
"#;
/// 키와 토큰이 든 환경. agy만 가짜로 있고 다른 프로그램은 없다. agy를 확인한 기록도 둔다.
pub fn env_with_secrets(run: &Temp) -> Env {
    run.write("fake/agy.mjs", FAKE_AGY);
    run.write(crate::port::agy::VERIFIED_FILE, json!({ "version": "1.6.3", "check": crate::port::agy::CHECK }).to_string());
    let mut env = crate::port::cmd::process_env();
    for name in ["CLAUDE", "PI", "GH", "GIT"] {
        env.insert(format!("HARNESS_{name}_BIN"), run.path("none.exe"));
    }
    env.insert("HARNESS_AGY_BIN".into(), run.path("fake/agy.mjs"));
    for name in ["TYPESAFE_API_KEY", "GEMINI_API_KEY", "GITHUB_TOKEN"] {
        env.insert(name.into(), "secret".into());
    }
    env
}
/// 가짜 agy가 불린 순서대로 첫 인자. 허용 목록 밖의 변수를 받았으면 실패한다.
pub fn agy_calls_without_secrets(run: &Temp) -> Vec<String> {
    // cargo가 시험 프로세스에 넣는 변수: 실행기가 앱의 환경을 다시 더하면 이것이 보인다
    let outside = ["TYPESAFE_API_KEY", "GEMINI_API_KEY", "GITHUB_TOKEN", "CARGO_MANIFEST_DIR"];
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some(), "cargo test로 돌려야 한다");
    let seen = run.read("fake/seen.jsonl");
    seen.lines()
        .map(|l| {
            let call: Value = serde_json::from_str(l).expect("JSON");
            let names: Vec<String> = call["names"].as_array().expect("이름").iter().map(|n| n.as_str().unwrap_or("").to_uppercase()).collect();
            let leaked: Vec<&&str> = outside.iter().filter(|o| names.iter().any(|n| n == *o)).collect();
            assert!(leaked.is_empty(), "agy {}가 받은 것: {leaked:?}", call["args"]);
            assert!(names.iter().any(|n| n == "PATH"), "실행에 필요한 PATH는 넘긴다");
            call["args"][0].as_str().unwrap_or("").to_string()
        })
        .collect()
}

/// 저장소 루트
pub fn repo() -> String {
    format!("{}/..", env!("CARGO_MANIFEST_DIR").replace('\\', "/"))
}
