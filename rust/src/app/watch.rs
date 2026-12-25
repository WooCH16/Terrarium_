//! 오퍼레이터 서버를 언제 다시 볼지와 언제 알릴지(docs/plans/plan-operator-server.md "1시간마다 확인").
//! 시각은 벽시계(ms)다: 노트북이 잠든 시간도 센다. 연결은 부르는 쪽(셸)이 한다.
use crate::jsx::js_str;
use serde_json::{json, Value};

pub const HOUR: i64 = 60 * 60 * 1000;
pub const MINUTE: i64 = 60 * 1000;
/// 다시 띄우기가 이만큼 이어서 실패하면 그만둔다
const GIVE_UP: u32 = 3;

#[derive(Default)]
pub struct Watch {
    /// 다음에 볼 때. 없으면 보지 않는다(꺼짐, 또는 그만둠)
    next: Option<i64>,
    checking: bool,
    /// 답이 없어 1분 뒤 한 번 더 보는 중
    second: bool,
    /// 이번에도 답이 없으면 갈아 끼운다
    again: bool,
    fails: u32,
    /// 나쁘다고 이미 알렸다
    told: bool,
    seen: Value,
    at: Option<i64>,
}

impl Watch {
    /// 켰을 때, 앱을 켰을 때, [지금 확인]: 실패를 처음부터 다시 센다.
    pub fn start(&mut self, now: i64) {
        *self = Watch { next: Some(now), checking: self.checking, told: self.told, seen: std::mem::take(&mut self.seen), at: self.at, ..Default::default() };
    }
    pub fn stop(&mut self) {
        *self = Watch::default();
    }
    /// 볼 때가 됐으면 Some(멈춘 서버를 갈아 끼울까). 결과를 받을 때까지 다시 나오지 않는다.
    pub fn due(&mut self, now: i64) -> Option<bool> {
        if self.checking || self.next.is_none_or(|n| now < n) {
            return None;
        }
        self.checking = true;
        Some(self.again)
    }
    /// 본 결과(remote::server_look)를 받는다. 나빠진 순간이면 알릴 글을 돌려준다.
    pub fn saw(&mut self, seen: Value, now: i64) -> Option<String> {
        self.checking = false;
        // 보는 동안 껐다
        self.next?;
        let (state, replaced) = (js_str(seen.get("state")), std::mem::take(&mut self.again));
        let why = js_str(seen.get("why").filter(|w| !w.is_null()).or(Some(&json!(""))));
        self.seen = seen;
        self.at = Some(now);
        let second = std::mem::take(&mut self.second);
        let (wait, bad) = match state.as_str() {
            "ok" | "started" => {
                self.fails = 0;
                self.told = false;
                (Some(HOUR), None)
            }
            // 사람이 고쳐야 한다: 되풀이하지 않는다
            "refused" => (None, Some(why)),
            "unreachable" if second => (Some(HOUR), Some(why)),
            "unreachable" => {
                self.second = true;
                (Some(MINUTE), None)
            }
            "hung" if !replaced => {
                self.again = true;
                (Some(MINUTE), None)
            }
            _ => {
                self.fails += 1;
                self.again = state == "hung";
                if self.fails < GIVE_UP {
                    (Some(MINUTE), None)
                } else {
                    (None, Some(format!("{GIVE_UP}번 다시 띄웠지만 뜨지 않아 그만둡니다. {why}.")))
                }
            }
        };
        self.next = wait.map(|w| now + w);
        let bad = bad.filter(|_| !self.told)?;
        self.told = true;
        Some(bad)
    }
    /// 설정 화면에 보일 것. stopped면 [지금 확인]을 누를 때까지 다시 보지 않는다.
    pub fn view(&self) -> Value {
        json!({ "checking": self.checking, "at": self.at, "next": self.next, "stopped": self.at.is_some() && self.next.is_none(), "seen": self.seen })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(w: &mut Watch, now: i64, state: &str) -> (Option<String>, Option<i64>) {
        assert!(w.due(now).is_some(), "{state}");
        let told = w.saw(json!({ "state": state, "why": "까닭" }), now);
        (told, w.next.map(|n| n - now))
    }

    #[test]
    fn an_answering_server_is_looked_at_every_hour() {
        let mut w = Watch::default();
        assert_eq!(w.due(0), None, "켜기 전에는 보지 않는다");
        w.start(5);
        assert_eq!(w.due(5), Some(false));
        assert_eq!(w.due(6), None, "보는 중에 또 보지 않는다");
        assert_eq!(w.saw(json!({ "state": "started" }), 7), None);
        assert_eq!(w.due(7 + HOUR - 1), None);
        // 잠들었다 세 시간 뒤에 깨어나면 바로 본다
        assert_eq!(look(&mut w, 7 + 3 * HOUR, "ok"), (None, Some(HOUR)));
        w.stop();
        assert_eq!(w.due(99 * HOUR), None);
    }

    #[test]
    fn an_unreachable_computer_is_told_once_until_it_comes_back() {
        let mut w = Watch::default();
        w.start(0);
        assert_eq!(look(&mut w, 0, "unreachable"), (None, Some(MINUTE)));
        assert_eq!(look(&mut w, MINUTE, "unreachable"), (Some("까닭".into()), Some(HOUR)));
        let mut now = MINUTE + HOUR;
        for _ in 0..8 {
            assert_eq!(look(&mut w, now, "unreachable"), (None, Some(MINUTE)), "밤새 꺼져 있어도 다시 알리지 않는다");
            now += MINUTE;
            assert_eq!(look(&mut w, now, "unreachable"), (None, Some(HOUR)));
            now += HOUR;
        }
        look(&mut w, now, "ok");
        now += HOUR;
        look(&mut w, now, "unreachable");
        assert!(look(&mut w, now + MINUTE, "unreachable").0.is_some(), "돌아왔다가 다시 나빠지면 알린다");
    }

    #[test]
    fn a_hung_server_gets_a_second_chance_then_is_replaced() {
        let mut w = Watch::default();
        w.start(0);
        assert_eq!(look(&mut w, 0, "hung"), (None, Some(MINUTE)));
        assert_eq!(w.due(MINUTE), Some(true), "두 번째에는 갈아 끼운다");
        assert_eq!(w.saw(json!({ "state": "started" }), MINUTE), None);
        assert_eq!(w.due(MINUTE + HOUR), Some(false));
    }

    #[test]
    fn restarting_stops_after_three_failures_and_a_refusal_is_not_repeated() {
        let mut w = Watch::default();
        w.start(0);
        assert_eq!(look(&mut w, 0, "failed"), (None, Some(MINUTE)));
        assert_eq!(look(&mut w, MINUTE, "failed"), (None, Some(MINUTE)));
        let (told, next) = look(&mut w, 2 * MINUTE, "failed");
        assert!(told.unwrap().contains("3번") && next.is_none());
        assert_eq!((w.due(99 * HOUR), w.view()["stopped"].clone()), (None, json!(true)));
        // [지금 확인]은 처음부터 다시 센다. 이미 알린 것은 또 알리지 않는다
        w.start(100 * HOUR);
        for i in 0..3 {
            assert_eq!(look(&mut w, 100 * HOUR + i * MINUTE, "failed").0, None);
        }
        let mut w = Watch::default();
        w.start(0);
        assert_eq!(look(&mut w, 0, "refused"), (Some("까닭".into()), None));
    }

    #[test]
    fn a_result_that_arrives_after_turning_off_is_dropped() {
        let mut w = Watch::default();
        w.start(0);
        w.due(0);
        w.stop();
        assert_eq!(w.saw(json!({ "state": "refused" }), 1), None);
        assert_eq!((w.due(HOUR), w.view()["seen"].clone()), (None, Value::Null));
    }
}
