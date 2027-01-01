//! 오퍼레이터 세션과, 그 세션이 올린 워커의 질문에 답하는 어드바이저를 agy로 띄울 자리(ADR 0026).
//! 세션을 띄우고 기다리고 멈추는 것은 다른 모델과 같이 launch.rs가 한다.
use super::agy_closed::{ensure_closed, must_sign_in, Place, Role, FOLDER, HEADLESS, NOTE};
use super::setup::remove_tree;
use crate::port::exec::Env;
use crate::port::launch::{fwd, Session};
use crate::port::model_exec::launcher;

const OPERATOR_NOTE: &str = "너는 사용자 메시지의 규칙과 절차를 따르는 오퍼레이터 세션이다. Bash의 timeout은 없다: run_command는 오래 걸리면 스스로 뒤로 넘어가고, 끝나면 알림이 온다(9분까지 걸릴 수 있다). 알림이 올 때까지 기다리고 그동안 같은 명령을 다시 실행하지 않는다. 종료 코드 8은 실패가 아니다: 절차대로 그 줄의 wait-operator 명령을 실행한다. 아무도 대신 이어 주지 않으므로, 절차를 끝까지 마치기 전에는 차례를 끝내지 않는다.";
const ESCALATION_NOTE: &str = "이 세션에는 읽기와 찾기만 있다. 마지막 말에는 지침이 돌려주라고 한 한 줄만 쓴다.";

/// 지금 이 PC에서 agy로 띄울 수 있는가. 하달 번호를 쓰기 전에 본다.
pub fn ready(run: &str, harness: &str, id: &str, env: &Env, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    must_sign_in(env)?;
    ensure_closed(run, harness, &exe()?, id, env, say)
}
fn exe() -> Result<String, String> {
    std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).map_err(|e| e.to_string())
}

pub struct Seat {
    pub bin: String,
    pub args: Vec<String>,
    pub home: String,
    pub desk: String,
    base: String,
    log: String,
}
impl Seat {
    pub fn new(s: &Session, id: &str, env: &Env) -> Result<Seat, String> {
        let (run, harness, exe) = (fwd(s.run), fwd(s.harness_dir), exe()?);
        // 하달 도중에 다른 agy가 업데이트했을 수 있다
        ensure_closed(&run, &harness, &exe, id, env, &mut |_| {})?;
        let (role, name, note) = if s.mode == "advise" { (Role::Escalation, "advisor-escalation".to_string(), ESCALATION_NOTE) } else { (Role::Operator, format!("operator-{}", s.mode), OPERATOR_NOTE) };
        let mut guard = vec!["--role".to_string(), name, "--handoff".into(), s.handoff.into()];
        for (flag, value) in [("--issue", s.issue.map(|n| n.to_string())), ("--base-handoff", s.base_handoff.map(str::to_string))] {
            if let Some(v) = value {
                guard.extend([flag.to_string(), v]);
            }
        }
        let issue = s.issue.map(|n| format!("-{n}")).unwrap_or_default();
        let base = format!("{run}/{FOLDER}/{}-{}{issue}", s.mode, s.handoff);
        let _ = remove_tree(&base);
        let place = Place { run: &run, harness: &harness, exe: &exe, model: id, base: base.clone(), role, guard };
        let built = place.build(&format!("# 이 세션의 도구\n\n{NOTE} {note}"), None, None)?;
        let l = launcher("agy", env).ok_or("Antigravity CLI(agy)를 찾지 못했습니다.")?;
        let args = l.args.into_iter().chain(built).chain(HEADLESS.map(str::to_string)).collect();
        Ok(Seat { bin: l.bin, args, home: place.home(), desk: place.desk(), log: format!("{run}/handoffs/{}/agy-{}{issue}.log", s.handoff, s.mode), base })
    }
    /// 대화와 설정이 든 폴더를 지운다. agy의 기록만 하달 폴더에 남긴다.
    pub fn close(&self) {
        let _ = std::fs::copy(format!("{}/agy.log", self.base), &self.log);
        let _ = remove_tree(&self.base);
    }
}
