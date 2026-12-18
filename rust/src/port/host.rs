//! 명령의 바깥 세계. 실제 실행에서는 아무것도 주입되지 않고 출력과 위치만 맡는다.
//! 시험 다리(src/bin/cmd_replay.rs)는 Node 시험이 넣은 가짜 의존성을 이름으로 부른다.
use serde_json::{json, Value};

/// 가짜 의존성이 던진 오류. name은 Node의 오류 클래스 이름.
#[derive(Debug, Default)]
pub struct HostError {
    pub name: String,
    pub message: String,
}
impl From<HostError> for String {
    fn from(e: HostError) -> String {
        e.message
    }
}

pub trait Host {
    /// 시험이 그 이름의 가짜 함수를 넣었는가
    fn injected(&self, _name: &str) -> bool {
        false
    }
    /// 시험이 넣은 값(함수가 아닌 것)
    fn value(&self, _name: &str) -> Option<Value> {
        None
    }
    fn call(&mut self, name: &str, _args: Value) -> Result<Value, HostError> {
        Err(HostError { name: "Error".into(), message: format!("주입되지 않은 의존성 {name}") })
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
    /// 하네스 폴더(원본에서 모듈 파일의 위치로 알던 곳): 실행 파일이 <harness>/bin/ 에 있다.
    fn harness_dir(&self) -> String {
        std::env::current_exe().ok().and_then(|p| p.parent()?.parent().map(|d| super::launch::fwd(&d.to_string_lossy()))).unwrap_or_default()
    }

    /// 워커가 물었다(원본의 deps.onAsk)
    fn on_ask(&mut self, info: Value) {
        if self.injected("onAsk") {
            let _ = self.call("onAsk", json!([info]));
        }
    }
    /// 물음이 끝났다(원본의 deps.onAnswered)
    fn on_answered(&mut self) {
        if self.injected("onAnswered") {
            let _ = self.call("onAnswered", json!([]));
        }
    }

    /// 보고 줄(원본의 deps.write)
    fn write(&mut self, line: &str) {
        if self.injected("write") {
            let _ = self.call("write", json!([line]));
        } else {
            self.out(line);
        }
    }
    /// 오류 줄(원본의 deps.writeErr)
    fn write_err(&mut self, line: &str) {
        if self.injected("writeErr") {
            let _ = self.call("writeErr", json!([line]));
        } else {
            self.err(line);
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
    fn on_ask(&mut self, info: Value) {
        self.0.on_ask(info);
    }
    fn on_answered(&mut self) {
        self.0.on_answered();
    }
}
