//! 시험 전용 다리(scripts/parity/rust-bridge.mjs): Node 시험이 부른 main을 Rust 명령으로 실행하고,
//! 가짜 의존성 호출은 표준입출력의 JSON 줄로 Node에 되돌려 부른다. 배포하지 않는다.
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use terrarium_harness::jsx::{get, js_str};
use terrarium_harness::port::exec::{block_handle_inheritance, Env};
use terrarium_harness::port::{cmd, host::{Host, HostError}};

struct Bridge {
    harness: String,
    functions: Vec<String>,
    values: Value,
    pid: u32,
    parent_pid: u32,
}

fn send(message: &Value) {
    let out = std::io::stdout();
    let mut out = out.lock();
    writeln!(out, "{message}").and_then(|()| out.flush()).expect("stdout");
}
fn receive() -> Value {
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).expect("stdin");
    terrarium_harness::port::observer::parse_line(line.trim_end()).expect("json")
}

impl Host for Bridge {
    fn injected(&self, name: &str) -> bool {
        self.functions.iter().any(|f| f == name)
    }
    fn value(&self, name: &str) -> Option<Value> {
        get(&self.values, name).cloned()
    }
    fn harness_dir(&self) -> String {
        self.harness.clone()
    }
    fn call(&mut self, name: &str, args: Value) -> Result<Value, HostError> {
        send(&json!({ "call": name, "args": args }));
        let reply = receive();
        match get(&reply, "err") {
            Some(message) => Err(HostError { name: js_str(get(&reply, "name")), message: js_str(Some(message)) }),
            None => Ok(get(&reply, "ret").cloned().unwrap_or(Value::Null)),
        }
    }
    fn out(&mut self, line: &str) {
        send(&json!({ "out": line }));
    }
    fn err(&mut self, line: &str) {
        send(&json!({ "eout": line }));
    }
    fn pid(&self) -> u32 {
        self.pid
    }
    fn parent_pid(&self) -> u32 {
        self.parent_pid
    }
}

fn main() {
    block_handle_inheritance();
    let init = receive();
    let name = js_str(get(&init, "command"));
    let list = |k: &str| get(&init, k).and_then(Value::as_array).map(|a| a.iter().map(|x| js_str(Some(x))).collect::<Vec<_>>()).unwrap_or_default();
    let argv = list("argv");
    let env: Env = get(&init, "env").and_then(Value::as_object).map(|o| o.iter().map(|(k, v)| (k.clone(), js_str(Some(v)))).collect()).unwrap_or_default();
    let number = |k: &str| get(&init, k).and_then(Value::as_u64).unwrap_or(0) as u32;
    let mut host = Bridge { harness: js_str(get(&init, "harnessDir")), functions: list("functions"), values: get(&init, "values").cloned().unwrap_or(Value::Null), pid: number("pid"), parent_pid: number("ppid") };
    let Some((main, known)) = cmd::find(&name) else {
        send(&json!({ "fatal": format!("옮기지 않은 명령 {name}") }));
        return;
    };
    // 시험이 넣은 가짜를 구현이 모르면 시험이 헛통과할 수 있다
    if let Some(unknown) = host.functions.iter().find(|f| !known.contains(&f.as_str())) {
        send(&json!({ "fatal": format!("{name}이(가) 모르는 의존성 {unknown}") }));
        return;
    }
    match main(&argv, &env, &mut host) {
        Ok(code) => send(&json!({ "done": code })),
        Err(e) => send(&json!({ "throw": e })),
    }
}
