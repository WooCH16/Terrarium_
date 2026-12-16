//! 판정 코퍼스 재생기. scripts/parity/replay-policy.mjs의 "외부 구현의 약속"을 따른다.
//! 표준입력으로 코퍼스 한 줄(JSON)씩 받아 한 줄씩 `{"result":{"allow":..,"reason":".."}}` 또는 `{"error":"메시지"}`를 낸다.
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use terrarium_harness::policy::{decide, Deps};

struct Replay<'a> {
    log: &'a Value,
}

impl Replay<'_> {
    fn model(&self) -> bool {
        self.log.get("model").and_then(|v| v.as_bool()).unwrap_or(false)
    }
    fn present(&self, name: &str) -> bool {
        self.model() || self.log.get("present").and_then(|p| p.get(name)).and_then(|v| v.as_bool()).unwrap_or(false)
    }
    /// 차이 시험의 모형(scripts/parity/replay-policy.mjs의 modelDeps와 같다).
    fn model_call(&self, name: &str, arg: &Value) -> Result<Option<Value>, String> {
        let s = terrarium_harness::jsx::js_str(Some(arg));
        match name {
            "visibility" => Ok(Some(Value::String(if s.contains("pub") { "PUBLIC" } else { "PRIVATE" }.to_string()))),
            "readFile" => {
                if s.contains("boom") {
                    Err(format!("ENOENT: {s}"))
                } else if s.contains("leak") {
                    Ok(Some(Value::String(format!("x ghp_{}", "a".repeat(36)))))
                } else {
                    Ok(Some(Value::String(format!("body {s}"))))
                }
            }
            _ => {
                static LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new("(?i-u:link)").unwrap());
                Ok(Some(Value::String(LINK.replace_all(&s, "real").to_string())))
            }
        }
    }
    fn call(&self, name: &str, arg: &Value) -> Result<Option<Value>, String> {
        if self.model() {
            return self.model_call(name, arg);
        }
        let want = Value::Array(vec![arg.clone()]);
        let hit = self.log.get(name).and_then(|l| l.as_array()).and_then(|l| l.iter().find(|c| c.get("a") == Some(&want)));
        match hit {
            None => Err(format!("기록에 없는 {name} 호출: {}", serde_json::to_string(&want).unwrap_or_default())),
            Some(c) => {
                if let Some(e) = c.get("e").and_then(|e| e.as_str()) {
                    Err(e.to_string())
                } else {
                    Ok(c.get("r").cloned())
                }
            }
        }
    }
}

impl Deps for Replay<'_> {
    fn has_visibility(&self) -> bool {
        self.present("visibility")
    }
    fn has_read_file(&self) -> bool {
        self.present("readFile")
    }
    fn has_realpath(&self) -> bool {
        self.present("realpath")
    }
    fn visibility(&self, repo: &Value) -> Result<Option<Value>, String> {
        self.call("visibility", repo)
    }
    fn read_file(&self, path: &Value) -> Result<Option<Value>, String> {
        self.call("readFile", path)
    }
    fn realpath(&self, path: &Value) -> Result<Option<Value>, String> {
        self.call("realpath", path)
    }
}

fn main() {
    // 부르는 쪽의 출력 핸들이 자식을 거쳐 분리 실행에 넘어가지 않게 한다
    terrarium_harness::port::exec::block_handle_inheritance();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let entry: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(out, "{}", json!({ "error": format!("코퍼스 줄을 읽을 수 없다: {e}") }));
                continue;
            }
        };
        let null = Value::Null;
        let deps_log = entry.get("deps").unwrap_or(&null);
        let deps = Replay { log: deps_log };
        let input = entry.get("input").unwrap_or(&null);
        let config = entry.get("config").unwrap_or(&null);
        let resp = match decide(input, config, &deps) {
            Ok(d) => json!({ "result": { "allow": d.allow, "reason": d.reason } }),
            Err(e) => json!({ "error": e }),
        };
        let _ = writeln!(out, "{resp}");
    }
}
