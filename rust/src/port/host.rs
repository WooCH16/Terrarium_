//! 명령의 바깥 세계. 실제 실행에서는 아무것도 주입되지 않고 출력만 맡는다.
//! 시험 다리(src/bin/cmd_replay.rs)는 Node 시험이 넣은 가짜 의존성을 이름으로 부른다.
use serde_json::{json, Value};

pub trait Host {
    /// 시험이 그 이름의 가짜 함수를 넣었는가
    fn injected(&self, _name: &str) -> bool {
        false
    }
    /// 시험이 넣은 값(함수가 아닌 것)
    fn value(&self, _name: &str) -> Option<Value> {
        None
    }
    fn call(&mut self, name: &str, _args: Value) -> Result<Value, String> {
        Err(format!("주입되지 않은 의존성 {name}"))
    }
    fn out(&mut self, line: &str);
    fn err(&mut self, line: &str);
    /// 이 명령을 실행한 프로세스(Node의 process.pid·ppid에 해당)
    fn pid(&self) -> u32 {
        std::process::id()
    }
    fn parent_pid(&self) -> u32 {
        super::sys::parent_pid()
    }

    /// 보고 줄(원본의 deps.write)
    fn write(&mut self, line: &str) {
        if self.injected("write") {
            let _ = self.call("write", json!([line]));
        } else {
            self.out(line);
        }
    }
}

/// 실제 실행: 분리 실행의 손자면 모아서, 아니면 화면에.
pub struct RealHost<'a>(pub &'a mut super::background::Io);
impl Host for RealHost<'_> {
    fn out(&mut self, line: &str) {
        self.0.write(line);
    }
    fn err(&mut self, line: &str) {
        self.0.write_err(line);
    }
}
