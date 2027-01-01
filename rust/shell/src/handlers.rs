//! 화면이 부르는 통로와 관제탑 흐름·미리보기·터미널.
use crate::report::{note, or_if_broken, Answer, BROKEN};
use crate::{fwd, term, win, App, Remembered, Term, UserEvent, View};
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowHandle, WindowsDisplayHandle};
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopWindowTarget;
use terrarium_harness::app::flow::FlowTracker;
use terrarium_harness::app::models as choice;
use terrarium_harness::app::reports::Kind;
use terrarium_harness::app::services as svc;
use terrarium_harness::app::{accounts, prepare, projects, status, ui};
#[cfg(feature = "testhooks")]
use terrarium_harness::jsx::get;
use terrarium_harness::jsx::{js_str, js_trim, truthy, utf16_prefix};
use terrarium_harness::port::exec::{node_bin, Env};
use terrarium_harness::port::model_exec::launcher;
use terrarium_harness::port::models::{self, Tool};
use terrarium_harness::port::remote;
use terrarium_harness::port::sys;

#[derive(Clone)]
pub struct TermSpec {
    pub run: String,
    pub bin: String,
    pub pre_args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub size: (u16, u16),
    pub settings_file: String,
    /// 이 실행 폴더에서 고른 코디네이터 모델
    pub model: Option<String>,
    /// 지난 대화를 잇지 않는다. agy의 대화 번호는 하네스가 기억하므로 그대로 넘긴다
    pub fresh: bool,
}

impl TermSpec {
    /// Claude가 아닌 모델이면 하네스의 명령이 그 도구를 띄운다(ADR 0024, 0025)
    fn tool(&self) -> Tool {
        models::coordinator_tool(self.model.as_deref())
    }
}
/// 이어 열 대화를 기억하는 이름. 도구가 다르면 대화 파일도 달라 따로 기억한다
fn session_key(run: &str, tool: Tool) -> String {
    match tool {
        Tool::Claude => run.to_string(),
        Tool::Pi => format!("{run}#pi"),
        Tool::Agy => format!("{run}#agy"),
    }
}

type Reply = Box<dyn FnOnce(&mut App, Value) + Send>;
const NO_RUN: &str = "실행 폴더를 고르세요.";

fn exec_call(bin: &str, args: &[&str], env: &[(String, String)], secs: u64) -> svc::Out {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    svc::run(svc::Call { bin, args: &args, base: None, env, cwd: None, timeout: Duration::from_secs(secs) })
}
fn gh(args: &[String]) -> Result<String, String> {
    let r = svc::run(svc::Call { bin: "gh", args, base: None, env: &[], cwd: None, timeout: Duration::from_secs(30) });
    if r.ok() {
        return Ok(r.stdout);
    }
    Err([Some(r.stderr), r.error].into_iter().flatten().find(|s| !s.is_empty()).unwrap_or_else(|| "gh 실패".into()))
}
fn read_json(file: &str) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}
fn basename(path: &str) -> String {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").to_string()
}

/// 로그인 스크립트를 새 콘솔 창에서 돌리고 창이 닫힐 때까지 기다린다. 끝까지 했으면 true.
pub(crate) fn run_login(comspec: &str, file: &str, flags: u32) -> bool {
    use std::os::windows::process::CommandExt;
    let line = format!("/d /s /c \"\"{}\"\"", file.replace('/', "\\"));
    std::process::Command::new(comspec).raw_arg(line).creation_flags(flags).status().is_ok_and(|s| s.success())
}

/// 설정 화면의 에이전트 목록. 감지는 하네스가 실행할 때 쓰는 launcher, 모델은 operator.config.json.
fn agent_list(env: &Env, harness: &str) -> Value {
    let config: Value = std::fs::read_to_string(format!("{harness}/operator/operator.config.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let agents: Vec<Value> = ["claude", "agy", "pi"]
        .iter()
        .map(|id| {
            let found = launcher(id, env);
            let models: Vec<Value> = config["runners"].as_object().map(|r| r.values().filter(|v| v["cli"] == *id).map(|v| v["modelId"].clone()).collect()).unwrap_or_default();
            let is_found = found.is_some();
            let file = found.map(|mut l| l.args.pop().unwrap_or(l.bin));
            json!({ "id": id, "found": is_found, "path": file, "models": models })
        })
        .collect();
    json!({ "agents": agents, "tools": term::TOOLS.split(' ').collect::<Vec<_>>() })
}

/// 설정과 관제탑의 실행 폴더 목록. current는 저장된 폴더이고, 없거나 사라졌으면 null이다.
fn run_list(runs: &[String], saved: Option<&str>, folders: bool) -> Value {
    let current = saved.filter(|c| runs.iter().any(|r| r == c)).map(str::to_string);
    if !folders {
        return json!({ "runs": runs, "current": current });
    }
    let folders: Vec<Value> = runs.iter().map(|p| json!({ "name": basename(p), "path": p })).collect();
    json!({ "folders": folders, "current": current })
}

/// 기다리는 줄에 더한다. 첫 번째면 true(점검을 시작할 차례). 같은 때에 여러 번 불러도 점검은 한 번이다.
fn join_waiting<T>(slot: &mut Option<Vec<T>>, then: T) -> bool {
    match slot {
        Some(waiting) => {
            waiting.push(then);
            false
        }
        None => {
            *slot = Some(vec![then]);
            true
        }
    }
}

/// 재검사 결과를 (적을 통과 여부, 터미널에 보일 이유)로 바꾼다. 점검을 돌리지 못했으면 적지 않아 다음 시작에 다시 한다.
fn recheck_outcome(r: &Value) -> (Option<bool>, Option<String>) {
    if !truthy(r.get("ok")) {
        return (None, Some(format!("업데이트 뒤 사전 점검을 하지 못했습니다: {}", js_str(r.get("error")))));
    }
    let ok = r.pointer("/report/ok") == Some(&Value::Bool(true));
    let failed = (!ok).then(|| {
        let mut lines = vec!["업데이트 뒤 사전 점검에 실패했습니다.".to_string()];
        for c in r.pointer("/report/checks").and_then(Value::as_array).into_iter().flatten() {
            if !truthy(c.get("ok")) && c.get("required") != Some(&Value::Bool(false)) {
                let fix = c.get("fix").filter(|f| truthy(Some(f))).map(|f| format!(" — {}", js_str(Some(f)))).unwrap_or_default();
                lines.push(format!("- {}{fix}", js_str(c.get("label"))));
            }
        }
        lines.push("오른쪽 위 톱니 → [설정 열기]의 계정 탭에서 [사전 점검]으로 확인하세요.".into());
        lines.join("\r\n")
    });
    (Some(ok), failed)
}

/// 도는 세션이 있는데 바꾸려 할 때 물을 창. 묻지 않아도 되면 None.
fn switch_question(changed: bool, busy: usize, what: &str) -> Option<Value> {
    (changed && busy > 0).then(|| {
        json!({ "type": "warning", "buttons": ["확인", "돌아가기"], "defaultId": 1, "cancelId": 1, "title": "Terrarium", "message": "진행중인 세션이 있습니다.",
            "detail": format!("돌고 있는 세션 {busy}개(코디네이터·어드바이저·오퍼레이터·워커).\n\n확인을 누르면 {what}. 코디네이터의 지금 차례(판정·반영·보고)는 끊깁니다. 이미 하달된 오퍼레이터·워커는 따로 돌며 끝까지 갑니다.") })
    })
}

struct Parent(isize);
impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = Win32WindowHandle::new(std::num::NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?);
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}
impl HasDisplayHandle for Parent {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Windows(WindowsDisplayHandle::new())) })
    }
}

impl App {
    // ---- 공통 ----
    /// 작업 스레드에서 work를 돌리고 결과를 주 스레드에서 받는다.
    pub(crate) fn background<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&mut App, &EventLoopWindowTarget<UserEvent>, T) + Send + 'static) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = work();
            let _ = proxy.send_event(UserEvent::Do(Box::new(move |app, target| done(app, target, result))));
        });
    }
    pub(crate) fn prefs_file(&self) -> String {
        format!("{}/prefs.json", self.paths.data)
    }
    pub fn prefs(&self) -> Value {
        svc::read_prefs(&self.prefs_file())
    }
    fn write_prefs(&self, patch: Value) {
        if let Err(e) = svc::write_prefs(&self.prefs_file(), &patch) {
            note(Kind::Settings, &format!("설정을 적지 못함: {e}"));
        }
    }
    fn known_runs(&self) -> Vec<String> {
        let dir = format!("{}/runs", self.paths.data);
        let mut names: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort_by_key(|n| n.to_uppercase());
        let mut runs: Vec<String> = names.into_iter().map(|n| format!("{dir}/{n}")).filter(|r| Path::new(&format!("{r}/harness.json")).exists()).collect();
        // 터미널로 만든 실행 폴더도 열 수 있다
        for extra in self.prefs().get("extraRuns").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if Path::new(&format!("{extra}/harness.json")).exists() && !runs.iter().any(|r| r == extra) {
                runs.push(extra.to_string());
            }
        }
        runs
    }
    fn allowed_run(&self, run: Option<&Value>) -> Option<String> {
        let run = run?.as_str()?;
        self.known_runs().iter().any(|r| r == run).then(|| run.to_string())
    }
    pub fn current_run(&self) -> Option<String> {
        let prefs = self.prefs();
        self.allowed_run(prefs.get("currentRun"))
    }
    fn status_file(&self) -> String {
        format!("{}/coordinator-status.json", self.paths.data)
    }
    fn status_line(&self) -> Value {
        read_json(&self.status_file()).unwrap_or(Value::Null)
    }
    /// 앱을 켠 뒤 깐 프로그램도 찾게 PATH를 넓힌다. npm으로 깐 것의 폴더는 등록돼 있지 않을 때도 있어 함께 본다.
    fn widen_path(&mut self) {
        if self.testing.on {
            return;
        }
        let mut more = win::registered_paths();
        more.extend(self.env.iter().find(|(k, _)| k.eq_ignore_ascii_case("APPDATA")).map(|(_, v)| format!("{v}\\npm")));
        let name = self.env.keys().find(|k| k.eq_ignore_ascii_case("PATH")).cloned().unwrap_or_else(|| "PATH".into());
        let now = self.env.get(&name).cloned().unwrap_or_default();
        let wide = accounts::wider_path(&now, &more);
        if wide != now {
            std::env::set_var(&name, &wide); // 앱의 환경을 물려받는 프로그램(사전 점검, gh)도 찾게
            self.env.insert(name, wide);
        }
    }
    fn keys_env(&self) -> Vec<(String, String)> {
        let file = format!("{}/keys.json", self.paths.data);
        svc::KeyStore { file: &file, safe: &win::SafeStorage { data_dir: self.paths.data.clone() } }.env()
    }
    // ---- 원격 오퍼레이터: 설정 파일은 하달마다 하네스가 읽는다(HARNESS_OPERATOR_REMOTE) ----
    fn remote_file(&self) -> String {
        format!("{}/operator-remote.json", self.paths.data)
    }
    fn remote_token_file(&self) -> String {
        format!("{}/operator-remote-token.bin", self.paths.data)
    }
    /// 켜져 있으면 그 컴퓨터의 이름
    fn remote_name(&self) -> String {
        let v = svc::read_prefs(&self.remote_file());
        if v["on"] == true { v.pointer("/computer/name").map(|n| js_str(Some(n))).unwrap_or_default() } else { String::new() }
    }
    fn computer(&self, name: &str) -> Option<Value> {
        self.prefs().get("computers").and_then(Value::as_array).and_then(|l| l.iter().find(|c| c["name"] == name).cloned())
    }
    fn write_remote(&self, name: &str) -> Result<(), String> {
        let computer = self.computer(name);
        if !name.is_empty() && computer.is_none() {
            return Err("먼저 컴퓨터를 저장하세요.".into());
        }
        let v = json!({ "on": computer.is_some(), "computer": computer, "tokenFile": self.remote_token_file() });
        svc::write_prefs(&self.remote_file(), &v)
    }
    fn remote_target(&self, name: &str) -> Result<remote::link::Target, String> {
        remote::link::Target::from_value(&self.computer(name).ok_or("먼저 컴퓨터를 저장하세요.")?, self.remote_token_file())
    }
    fn harness_exe(&self) -> String {
        format!("{}/bin/terrarium-harness.exe", self.paths.harness)
    }
    fn keys_status(&self) -> Value {
        let file = format!("{}/keys.json", self.paths.data);
        svc::KeyStore { file: &file, safe: &win::SafeStorage { data_dir: self.paths.data.clone() } }.status()
    }
    fn open_url(&mut self, url: &str) {
        if self.testing.on {
            self.testing.opened.push(url.to_string());
        } else {
            win::open_external(url);
        }
    }
    /// 오프라인 시험: 바깥 명령(gh, agy)을 부르지 않는다.
    fn offline(&self) -> bool {
        self.testing.on
    }
    fn test_env(&self, name: &str) -> Option<String> {
        self.env.get(name).filter(|v| !self.paths.packaged && !v.is_empty()).cloned()
    }

    /// 값 하나를 ttl 동안 기억한다.
    fn remember(&mut self, key: &'static str, ttl: Duration, work: impl FnOnce() -> Value + Send + 'static, then: Reply) {
        let entry = self.remembered.entry(key).or_insert_with(Remembered::default);
        if entry.at.is_some_and(|at| at.elapsed() < ttl) {
            match entry.value.clone() {
                Some(v) => then(self, v),
                None => entry.waiting.push(then),
            }
            return;
        }
        entry.at = Some(Instant::now());
        entry.value = None;
        entry.waiting.push(then);
        self.background(move || or_if_broken(work, Value::Null), move |app, _, value| {
            let entry = app.remembered.entry(key).or_insert_with(Remembered::default);
            entry.value = Some(value.clone());
            for waiting in std::mem::take(&mut entry.waiting) {
                waiting(app, value.clone());
            }
        });
    }

    // ---- 관제탑 흐름 ----
    pub fn flush_flow(&mut self) {
        for ev in self.flow.take() {
            if let Some(log) = &mut self.flow_log {
                log.push(ev.clone());
            }
            if self.testgo.is_none() {
                self.to_tower("orchestrator:event", &ev);
            }
        }
    }
    fn with_flow<T>(&mut self, f: impl FnOnce(&mut FlowTracker) -> T) -> T {
        self.flow.set_now(sys::now_ms() as f64);
        let result = f(&mut self.flow);
        self.flush_flow();
        result
    }
    fn blank(&mut self) -> String {
        self.blank_seq += 1;
        format!("blank-{}", self.blank_seq)
    }
    fn reset_flow(&mut self) {
        self.stop_testgo(false);
        self.flow_run = self.current_run();
        let millis = |name: &str| self.test_env(name).and_then(|v| v.parse::<f64>().ok());
        self.flow = FlowTracker::new(millis("TERRARIUM_FLOW_QUIET_MS"), millis("TERRARIUM_FLOW_LINGER_MS"));
        // 화면을 비운다(앞 실행 폴더의 세션이 남지 않게)
        let id = self.blank();
        self.to_tower("orchestrator:event", &json!({ "type": "run.started", "runId": id, "text": "" }));
        if let Some(run) = self.flow_run.clone() {
            let snapshot = self.cache.snapshot(&run, &status::pid_alive, None);
            self.with_flow(|f| f.reset(snapshot));
        }
    }
    pub fn start_flow(&mut self) {
        if !self.flow_started {
            self.flow_started = true;
            self.reset_flow();
        }
    }
    pub fn poll_flow(&mut self) {
        let run = self.current_run();
        if run != self.flow_run {
            return self.reset_flow();
        }
        let Some(run) = run else { return };
        // 이미 끝나 화면이 보지 않는 하달은 다시 읽지 않는다
        let snapshot = self.cache.snapshot(&run, &status::pid_alive, self.flow.done_handoffs());
        self.with_flow(|f| f.update(snapshot));
    }

    // ---- /testgo ----
    fn start_testgo(&mut self) {
        self.stop_testgo(false);
        let d = self.test_env("TERRARIUM_TESTGO_MS").and_then(|v| v.parse::<f64>().ok()).unwrap_or(60000.0);
        self.blank_seq += 1;
        let timeline = ui::preview_timeline(&format!("testgo-{}", self.blank_seq), d);
        let now = Instant::now();
        self.testgo = Some(timeline.into_iter().map(|x| (now + Duration::from_millis(x["at"].as_f64().unwrap_or(0.0).max(0.0) as u64), x["ev"].clone())).collect());
    }
    fn stop_testgo(&mut self, restore: bool) {
        if self.testgo.take().is_none() || !restore {
            return;
        }
        if let Some(log) = &mut self.flow_log {
            log.push(json!({ "type": "test.end" }));
        }
        let id = self.blank();
        self.to_tower("orchestrator:event", &json!({ "type": "run.started", "runId": id, "text": "" }));
        self.to_tower("orchestrator:event", &json!({ "type": "coordinator.status", "runId": id, "status": self.flow.status() }));
        self.with_flow(|f| f.replay());
    }
    pub fn play_testgo(&mut self, now: Instant) {
        while self.testgo.as_ref().and_then(|t| t.first()).is_some_and(|t| t.0 <= now) {
            let Some(ev) = self.testgo.as_mut().map(|t| t.remove(0).1) else { return };
            if ev["type"] == "test.end" {
                return self.stop_testgo(true);
            }
            if let Some(log) = &mut self.flow_log {
                log.push(ev.clone());
            }
            self.to_tower("orchestrator:event", &ev);
        }
    }

    // ---- 코디네이터 터미널 ----
    pub fn stop_term(&mut self) {
        if let Some(t) = self.term.take() {
            t.pty.stop();
        }
    }
    fn claude_bin(&self) -> Option<(String, Vec<String>)> {
        // 시험용(설치본에서는 무시): 진짜 claude 대신 가짜 코디네이터
        if let Some(fake) = self.test_env("TERRARIUM_FAKE_CLAUDE") {
            return Some((node_bin(), vec![fake]));
        }
        launcher("claude", &self.env).map(|l| (l.bin, l.args))
    }
    fn start_term(&mut self, spec: TermSpec, resume: Option<String>) -> Result<Value, String> {
        self.term_generation += 1;
        let generation = self.term_generation;
        let session = resume.clone().unwrap_or_else(win::uuid);
        let mut args = spec.pre_args.clone();
        match spec.tool() {
            // 있으면 이어 열고 없으면 만든다
            Tool::Pi => args.extend(["pi-coordinator", "--status", &self.status_file(), "--session-id", &session].map(str::to_string)),
            Tool::Agy => {
                args.extend(["agy-coordinator", "--status", &self.status_file()].map(str::to_string));
                args.extend(spec.fresh.then(|| "--fresh".to_string()));
            }
            Tool::Claude => args.extend(term::coordinator_args(resume.as_deref(), &session, &spec.settings_file, spec.model.as_deref())),
        }
        let data = self.proxy.clone();
        let exit = self.proxy.clone();
        let pty = term::spawn(
            &spec.bin,
            &args,
            &spec.run,
            &spec.env,
            spec.size,
            move |chunk| {
                let _ = data.send_event(UserEvent::Do(Box::new(move |app, _| app.term_data(generation, chunk))));
            },
            move |code| {
                let _ = exit.send_event(UserEvent::Do(Box::new(move |app, _| app.term_exit(generation, code))));
            },
        )?;
        let (run, key) = (spec.run.clone(), session_key(&spec.run, spec.tool()));
        self.term = Some(Term { pty, generation, head: String::new(), resuming: resume.is_some(), spec });
        let mut sessions = self.prefs().get("sessions").and_then(Value::as_object).cloned().unwrap_or_default();
        sessions.insert(key, json!(session));
        self.write_prefs(json!({ "sessions": sessions }));
        Ok(json!({ "ok": true, "run": run, "resumed": resume.is_some() }))
    }
    fn term_data(&mut self, generation: u64, chunk: String) {
        let Some(t) = self.term.as_mut().filter(|t| t.generation == generation) else { return };
        if t.head.len() < 4000 {
            t.head.push_str(&chunk);
        }
        self.to_tower("term:data", &json!(chunk));
    }
    fn term_exit(&mut self, generation: u64, code: u32) {
        if self.term.as_ref().is_none_or(|t| t.generation != generation) {
            return;
        }
        let Some(t) = self.term.take() else { return };
        // 이어 열 대화가 없으면 새 대화로 바로 다시 띄운다
        if term::retry_fresh(t.resuming, &t.head) {
            self.to_tower("term:data", &json!("\r\n[이어 열 대화가 없어 새 대화로 시작합니다]\r\n"));
            if let Err(e) = self.start_term(t.spec, None) {
                self.to_tower("term:data", &json!(format!("\r\n코디네이터를 띄우지 못했습니다: {e}\r\n")));
                self.to_tower("term:exit", &json!({ "code": 1 }));
            }
            return;
        }
        self.to_tower("term:exit", &json!({ "code": code }));
    }
    fn term_start(&mut self, arg: Value, reply: Reply) {
        if self.term.is_some() {
            return reply(self, json!({ "ok": true, "running": true }));
        }
        let no_run = || json!({ "ok": false, "error": "실행 폴더가 없습니다. 오른쪽 위 톱니 → [설정 열기]의 실행 폴더 설치에서 설치하거나 기존 폴더를 고른 뒤 [저장]하세요." });
        if self.current_run().is_none() {
            return reply(self, no_run());
        }
        self.recheck(Box::new(move |app, failed| {
            if let Some(error) = failed {
                return reply(app, json!({ "ok": false, "error": error }));
            }
            // 재검사를 기다리는 동안 실행 폴더가 바뀌었을 수 있다
            let prefs = app.prefs();
            let Some(run) = app.allowed_run(prefs.get("currentRun")) else { return reply(app, no_run()) };
            if ui::preflight_state(&prefs, &app.version) != "passed" {
                return reply(app, json!({ "ok": false, "error": "사전 점검을 먼저 통과하세요. 오른쪽 위 톱니 → [설정 열기]의 계정 탭에서 합니다(워커 모델 계정 1곳 이상과 Jev 키가 필요합니다)." }));
            }
            let model = match models::role_model(&run, "coordinator") {
                Ok(m) => m,
                Err(e) => return reply(app, json!({ "ok": false, "error": e })),
            };
            let tool = models::coordinator_tool(model.as_deref());
            let found = if tool == Tool::Claude { app.claude_bin() } else { Some((app.harness_exe(), Vec::new())) };
            let Some((bin, pre_args)) = found else { return reply(app, json!({ "ok": false, "error": "Claude Code(claude)를 찾지 못했습니다. 설치하고 로그인하세요." })) };
            if app.term.is_some() {
                return reply(app, json!({ "ok": true, "running": true }));
            }
            let mut env = term::coordinator_env(app.env.clone().into_iter());
            let mut extra = app.keys_env();
            extra.push((remote::SETTINGS_VAR.into(), app.remote_file()));
            if pre_args.is_empty() && tool == Tool::Claude {
                extra.push(("HARNESS_CLAUDE_BIN".into(), bin.clone()));
            }
            for (k, v) in extra {
                env.retain(|(name, _)| !name.eq_ignore_ascii_case(&k));
                env.push((k, v));
            }
            let fresh = truthy(arg.get("fresh"));
            let resume = if fresh || tool == Tool::Agy { None } else { prefs.get("sessions").and_then(|s| s.get(session_key(&run, tool))).and_then(Value::as_str).filter(|id| term::is_uuid(id)).map(str::to_string) };
            // 앱이 더하는 설정: statusline 명령 하나. 실행 폴더의 훅·권한 설정은 그대로다
            let settings_file = format!("{}/coordinator-settings.json", app.paths.data);
            let exe = std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).unwrap_or_default();
            let command = format!("\"{exe}\" --statusline \"{}\"", app.status_file());
            let written = std::fs::create_dir_all(&app.paths.data).and_then(|()| std::fs::write(&settings_file, serde_json::to_string_pretty(&json!({ "statusLine": { "type": "command", "command": command } })).unwrap_or_default()));
            if let Err(e) = written {
                return reply(app, json!({ "ok": false, "error": format!("코디네이터를 띄우지 못했습니다: {e}") }));
            }
            let number = |k: &str, d: u16| arg.get(k).and_then(Value::as_u64).filter(|n| *n > 0 && *n <= 500).map_or(d, |n| n as u16);
            let spec = TermSpec { run, bin, pre_args, env, size: (number("cols", 90), number("rows", 20)), settings_file, model, fresh };
            let result = app.start_term(spec, resume).unwrap_or_else(|e| json!({ "ok": false, "error": format!("코디네이터를 띄우지 못했습니다: {e}") }));
            reply(app, result);
        }));
    }

    // ---- 사전 점검 ----
    /// repo: 입력란에 적은 지정 저장소. project: 설치 화면에서 골랐지만 아직 설치하지 않은 폴더
    fn preflight_job(&self, run: Option<String>, project: Option<String>, repo: Option<String>) -> impl FnOnce() -> Value + Send + 'static {
        let script = format!("{}/preflight.mjs", self.paths.harness);
        let env = self.keys_env();
        move || {
            let mut args = vec![script.as_str(), "--json"];
            let seen = svc::seen_repos(run.as_deref(), project.as_deref(), repo.as_deref(), &svc::run);
            let found = svc::seen_args(&seen);
            args.extend(found.iter().map(String::as_str));
            if let Some(r) = &run {
                args.extend(["--run", r]);
            }
            let r = exec_call("node", &args, &env, 180);
            if r.timed_out {
                return json!({ "ok": false, "error": format!("사전 점검이 끝나지 않았습니다({}). 네트워크와 CLI 로그인 창을 확인한 뒤 다시 누르세요.", r.error.unwrap_or_default()) });
            }
            if r.error.is_some() && r.status.is_none() {
                return json!({ "ok": false, "error": format!("node를 실행하지 못했습니다({}). Node 22 이상을 설치하세요.", r.error.unwrap_or_default()) });
            }
            let Ok(mut report) = serde_json::from_str::<Value>(&r.stdout) else {
                let text = if r.stderr.is_empty() { &r.stdout } else { &r.stderr };
                return json!({ "ok": false, "error": utf16_prefix(js_trim(text), 500) });
            };
            if let Some(models) = report.get_mut("models").and_then(Value::as_array_mut) {
                for m in models {
                    if m["cli"] == "agy" {
                        m["detail"] = json!(ui::app_detail(m.get("detail")));
                    }
                }
            }
            svc::explain_target(&mut report, &seen);
            report["recognized"] = seen;
            json!({ "ok": true, "report": report })
        }
    }
    /// 업데이트 뒤 첫 코디네이터 시작: 지난 버전의 통과 기록이면 사전 점검을 스스로 다시 돌린다.
    fn recheck(&mut self, then: Box<dyn FnOnce(&mut App, Option<String>) + Send>) {
        if self.rechecking.is_none() && ui::preflight_state(&self.prefs(), &self.version) != "stale" {
            return then(self, None);
        }
        self.to_tower("term:data", &json!("\r\n앱이 업데이트되어 사전 점검을 다시 합니다. 1분쯤 걸릴 수 있습니다…\r\n"));
        if !join_waiting(&mut self.rechecking, then) {
            return;
        }
        let saved = self.prefs().get("designatedRepo").and_then(Value::as_str).filter(|r| svc::is_repo_name(r)).map(str::to_string);
        let job = self.preflight_job(self.current_run(), None, saved);
        self.background(move || or_if_broken(job, json!({ "ok": false, "error": BROKEN })), |app, _, r| {
            let (passed, failed) = recheck_outcome(&r);
            if let Some(ok) = passed {
                app.write_prefs(svc::preflight_record(ok, &app.version));
            }
            for waiting in app.rechecking.take().unwrap_or_default() {
                waiting(app, failed.clone());
            }
        });
    }

    // ---- 실행 폴더 ----
    fn pick_folder(&mut self, title: &'static str, then: Box<dyn FnOnce(&mut App, Option<String>) + Send>) {
        if self.testing.on {
            return then(self, None);
        }
        let parent = self.hwnd();
        self.background(
            move || rfd::FileDialog::new().set_title(title).set_parent(&Parent(parent)).pick_folder().map(|p| fwd(&p.to_string_lossy())),
            move |app, _, picked| then(app, picked),
        );
    }
    /// 도는 세션이 있으면 먼저 묻는다. 거절하면 false.
    fn may_switch(&mut self, changed: bool, busy: usize, what: &str, then: Box<dyn FnOnce(&mut App, bool) + Send>) {
        let Some(options) = switch_question(changed, busy, what) else { return then(self, true) };
        self.ask(options, move |app, _, answer| then(app, answer == 0));
    }
    fn select_run(&mut self, run: String, then: Box<dyn FnOnce(&mut App, bool) + Send>) {
        let changed = self.prefs().get("currentRun").and_then(Value::as_str) != Some(run.as_str());
        let busy = if self.term.is_some() { self.flow.busy_count() } else { 0 };
        self.may_switch(
            changed,
            busy,
            "지금 실행 폴더의 코디네이터 터미널을 닫고 폴더를 바꿉니다",
            Box::new(move |app, yes| {
                if !yes {
                    return then(app, false);
                }
                app.write_prefs(json!({ "currentRun": run }));
                if changed {
                    app.stop_term();
                    app.to_tower("term:retry", &json!({ "stopped": true }));
                    app.reset_flow();
                    app.to_tower("rules:changed", &json!({}));
                }
                then(app, true);
            }),
        );
    }
    fn switched(&mut self, run: String, reply: Reply) {
        self.select_run(run, Box::new(move |app, ok| reply(app, if ok { json!({ "ok": true }) } else { json!({ "ok": false, "cancelled": true }) })));
    }
    fn pick_run_folder(&mut self, reply: Reply) {
        self.pick_folder(
            "실행 폴더 열기(일반 프로젝트를 고르면 설치할지 묻습니다)",
            Box::new(move |app, picked| {
                let Some(run) = picked else { return reply(app, json!({ "ok": false })) };
                if !Path::new(&format!("{run}/harness.json")).exists() {
                    let options = json!({ "type": "question", "buttons": ["설치하러 가기", "취소"], "defaultId": 0, "cancelId": 1, "message": "이 프로젝트를 대상 프로젝트로 설치할까요?",
                        "detail": format!("{run}\n\n실행 폴더가 아닙니다(harness.json 없음). 설치하면 새 실행 폴더를 만들고 이 프로젝트를 그 안에 복제해 일합니다. 원본 폴더는 건드리지 않습니다.") });
                    return app.ask(options, move |app, _, answer| {
                        if answer == 0 {
                            app.open_settings("install", Some(&run));
                            reply(app, json!({ "ok": false, "install": run }));
                        } else {
                            reply(app, json!({ "ok": false }));
                        }
                    });
                }
                let add = move |app: &mut App, run: String, reply: Reply| {
                    let mut extra: Vec<Value> = app.prefs().get("extraRuns").and_then(Value::as_array).cloned().unwrap_or_default();
                    if !extra.iter().any(|r| r.as_str() == Some(&run)) {
                        extra.push(json!(run));
                    }
                    app.write_prefs(json!({ "extraRuns": extra }));
                    let chosen = run.clone();
                    app.select_run(run, Box::new(move |app, ok| reply(app, if ok { json!({ "ok": true, "run": chosen }) } else { json!({ "ok": false, "cancelled": true }) })));
                };
                let theirs = read_json(&format!("{run}/harness.json")).and_then(|c| c.get("harnessDir").map(|d| fwd(&js_str(Some(d)))));
                if theirs.as_deref() == Some(app.paths.harness.as_str()) {
                    return add(app, run, reply);
                }
                let options = json!({ "type": "warning", "buttons": ["그래도 열기", "취소"], "defaultId": 1, "cancelId": 1, "message": "이 실행 폴더는 다른 하네스 폴더를 씁니다.",
                    "detail": format!("실행 폴더의 하네스: {}\n이 앱의 하네스: {}\n\n같은 버전으로 맞추려면 setup.mjs --refresh를 실행하세요.", theirs.as_deref().unwrap_or("읽지 못함"), app.paths.harness) });
                app.ask(options, move |app, _, answer| if answer == 0 { add(app, run, reply) } else { reply(app, json!({ "ok": false })) });
            }),
        );
    }

    // ---- 설치 ----
    fn install(&mut self, input: Value, reply: Reply) {
        let harness = self.paths.harness.clone();
        let runs = format!("{}/runs", self.paths.data);
        let check = json!({ "repo": input.get("repo"), "runName": input.get("runName"), "project": input.get("project") });
        let project = input.get("project").and_then(Value::as_str).map(str::to_string);
        let valid = svc::check_install_input(&check).is_none();
        self.background(
            move || if valid { svc::origin_repo(project.as_deref(), &svc::run) } else { None },
            move |app, _, target| {
                let attempt = move |app: &mut App, target: Option<String>, add: bool, create: bool, then: Box<dyn FnOnce(&mut App, Value, Option<String>, bool, Value) + Send>| {
                    let (harness, runs, input) = (harness.clone(), runs.clone(), input.clone());
                    let (t, i) = (target.clone(), input.clone());
                    app.background(
                        move || svc::install_with(&svc::Install { harness_dir: &harness, runs_dir: &runs, input: &i, create_repo: create, target_repo: t.as_deref(), add_workflows: add }, &svc::run, &|p| prepare::prepare_project(p, &svc::run)),
                        move |app, _, result| then(app, result, target, add, input),
                    );
                };
                let attempt = std::sync::Arc::new(attempt);
                let start = move |app: &mut App, target: Option<String>, add: bool| {
                    let again = attempt.clone();
                    attempt(app, target, add, false, Box::new(move |app, first, target, add, input| {
                        if !truthy(first.get("missing")) {
                            return reply(app, first);
                        }
                        let repo = js_str(input.get("repo"));
                        let options = json!({ "type": "question", "buttons": ["비공개로 만들기", "취소"], "defaultId": 1, "cancelId": 1, "message": format!("지정 저장소 {repo}가 없습니다. 만들까요?"),
                            "detail": format!("gh repo create {repo} --private 로 이 GitHub 계정에 비공개 저장소를 만든 뒤 설치를 이어 갑니다. 이슈, 제안문, 판정, 보고서, 기록 문서가 여기에 쌓입니다.") });
                        app.ask(options, move |app, _, answer| {
                            if answer != 0 {
                                return reply(app, json!({ "ok": false, "error": format!("{} 만들지 않았습니다. 저장소를 직접 만들거나 이름을 고친 뒤 다시 설치하세요.", js_str(first.get("error"))) }));
                            }
                            again(app, target, add, true, Box::new(move |app, result, _, _, _| reply(app, result)));
                        });
                    }));
                };
                match target {
                    Some(t) => {
                        let options = json!({ "type": "question", "buttons": ["워크플로 PR 만들기", "넣지 않기"], "defaultId": 1, "cancelId": 1, "message": format!("대상 저장소 {t}에 하네스 워크플로를 넣을까요?"),
                            "detail": "이슈 PR, 하달 PR, 머지 트레인, 기본 CI 워크플로를 브랜치 하나와 PR 하나로 올립니다. main에는 쓰지 않고, 머지는 직접 합니다. 넣지 않으면 하네스는 로컬 흐름으로 돌고 끝 보고에 \"CI 없음\"을 적습니다." });
                        app.ask(options, move |app, _, answer| start(app, Some(t), answer == 0));
                    }
                    None => start(app, None, false),
                }
            },
        );
    }

    // ---- 통로 ----
    pub fn ipc(&mut self, view: View, body: &str, target: &EventLoopWindowTarget<UserEvent>) {
        if body.len() > 2_000_000 {
            return;
        }
        let Ok(message) = serde_json::from_str::<Value>(body) else { return };
        let Some(channel) = message.get("channel").and_then(Value::as_str).map(str::to_string) else { return };
        let arg = message.get("arg").cloned().unwrap_or(Value::Null);
        // 창 단추 화면은 창 단추만 누를 수 있다
        if channel.starts_with("window:") || view == View::Buttons {
            if view == View::Buttons {
                self.window_action(&channel, target);
            }
            return;
        }
        match message.get("id").and_then(Value::as_u64) {
            Some(id) => {
                let answer = Answer::new(self, view, id);
                self.invoke(&channel, arg, Box::new(move |app, value| answer.give(app, value)));
            }
            None => self.send(&channel, arg),
        }
    }

    fn send(&mut self, channel: &str, arg: Value) {
        match channel {
            "reports:error" => self.screen_error(&arg),
            "term:input" => {
                let Some(data) = arg.as_str().filter(|d| d.encode_utf16().count() <= 100_000) else { return };
                let (line, forward, fire) = ui::scan_testgo(&self.test_line, data);
                self.test_line = line;
                if !forward.is_empty() {
                    if let Some(t) = &mut self.term {
                        t.pty.write(&forward);
                        let (typed, lines) = ui::typed_lines(&self.typed, &forward);
                        self.typed = typed;
                        for l in lines {
                            self.with_flow(|f| f.user_line(&l));
                        }
                    }
                }
                if fire {
                    self.start_testgo();
                }
            }
            "term:resize" => {
                let n = |k: &str| arg.get(k).and_then(Value::as_u64);
                let (Some(cols), Some(rows)) = (n("cols"), n("rows")) else { return };
                if !term::valid_size(cols, rows) {
                    return;
                }
                if let Some(t) = &mut self.term {
                    t.spec.size = (cols as u16, rows as u16);
                    t.pty.resize(cols as u16, rows as u16);
                }
            }
            "testgo:start" => self.start_testgo(),
            "menu:reload" => self.reload(),
            "menu:devtools" => self.devtools(),
            _ => {}
        }
    }

    fn invoke(&mut self, channel: &str, arg: Value, reply: Reply) {
        let field = |k: &str| arg.get(k).cloned();
        if matches!(channel, "preflight" | "accounts:status" | "login:open" | "models:get" | "agents:list" | "term:start") {
            self.widen_path();
        }
        match channel {
            "update:status" => {
                let status = self.update_status();
                reply(self, status);
            }
            "update:install" => self.update_install(reply),
            "preflight" => {
                let repo = field("repo");
                if repo.as_ref().is_some_and(|r| !r.as_str().is_some_and(svc::is_repo_name)) {
                    return reply(self, json!({ "ok": false, "error": "지정 저장소는 <소유자>/<이름> 모양이어야 합니다." }));
                }
                let run = self.allowed_run(arg.get("run")).or_else(|| self.current_run());
                let job = self.preflight_job(run, field("project").and_then(|p| p.as_str().map(str::to_string)), repo.and_then(|r| r.as_str().map(str::to_string)));
                self.background(job, |app, _, r| {
                    if truthy(r.get("ok")) {
                        let ok = r.pointer("/report/ok") == Some(&Value::Bool(true));
                        app.write_prefs(svc::preflight_record(ok, &app.version));
                        if ok {
                            app.to_tower("term:retry", &json!({}));
                        }
                    }
                    reply(app, r);
                });
            }
            "keys:status" => {
                let available = svc::Safe::available(&win::SafeStorage { data_dir: self.paths.data.clone() });
                let has = self.keys_status();
                reply(self, json!({ "names": svc::KEY_NAMES, "labels": svc::key_labels(), "has": has, "encryption": available }));
            }
            "keys:set" => {
                let file = format!("{}/keys.json", self.paths.data);
                let safe = win::SafeStorage { data_dir: self.paths.data.clone() };
                let name = field("name").map(|n| js_str(Some(&n))).unwrap_or_default();
                let result = svc::KeyStore { file: &file, safe: &safe }.set(&name, arg.get("value"));
                reply(self, match result {
                    Ok(()) => json!({ "ok": true }),
                    Err(e) => json!({ "ok": false, "error": e }),
                });
            }
            "login:open" => {
                let which = field("which").and_then(|w| w.as_str().map(str::to_string)).unwrap_or_default();
                let Some(script) = accounts::login_script(&which) else { return reply(self, json!({ "ok": false, "error": "알 수 없는 로그인입니다." })) };
                if self.testing.on {
                    self.testing.opened.push(format!("login:{which}"));
                    return reply(self, json!({ "ok": true }));
                }
                let comspec = self.env.iter().find(|(k, _)| k.eq_ignore_ascii_case("ComSpec")).map(|x| x.1.clone()).unwrap_or_else(|| "C:/Windows/System32/cmd.exe".into());
                let file = format!("{}/login-{which}.cmd", self.paths.data);
                if let Err(e) = std::fs::create_dir_all(&self.paths.data).and_then(|_| std::fs::write(&file, script)) {
                    return reply(self, json!({ "ok": false, "error": format!("로그인 창을 준비하지 못했습니다: {e}") }));
                }
                const NEW_CONSOLE: u32 = 0x0000_0010;
                self.background(move || run_login(&comspec, &file, NEW_CONSOLE), |app, _, done| {
                    // 관제탑의 GitHub 계정 이름도 다음에 새로 읽는다
                    if let Some(name) = app.remembered.get_mut("gh-login").filter(|r| r.waiting.is_empty()) {
                        name.at = None;
                    }
                    reply(app, json!({ "ok": done }));
                });
            }
            "accounts:status" => {
                let ids: Vec<String> = match field("ids").as_ref().and_then(Value::as_array) {
                    Some(l) => l.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
                    None => accounts::IDS.map(String::from).into(),
                };
                let (env, keys, offline) = (self.env.clone(), self.keys_env(), self.offline());
                self.background(
                    move || {
                        let ids: Vec<&str> = ids.iter().map(String::as_str).filter(|id| !(offline && *id == "gh")).collect();
                        accounts::Ask { env: &env, keys: &keys, exec: &svc::run }.state(&ids)
                    },
                    |app, _, v| reply(app, v),
                );
            }
            "gemini:get" => {
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "error": NO_RUN })) };
                let env: Env = self.env.clone();
                self.background(move || svc::gemini_state(&run, &env, &status::pid_alive, &svc::run), |app, _, v| reply(app, v));
            }
            "gemini:set" => {
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "ok": false, "error": NO_RUN })) };
                let cli = field("cli").and_then(|c| c.as_str().map(str::to_string)).unwrap_or_default();
                reply(self, match svc::write_gemini_cli(&run, &cli) {
                    Ok(()) => json!({ "ok": true }),
                    Err(e) => json!({ "ok": false, "error": e }),
                });
            }
            "gemini:verify" => {
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "ok": false, "output": NO_RUN })) };
                if self.verifying {
                    return reply(self, json!({ "ok": false, "output": "이미 확인하는 중입니다." }));
                }
                self.verifying = true;
                let harness = self.paths.harness.clone();
                self.background(move || or_if_broken(|| svc::verify_agy(&run, &harness, &status::pid_alive, &svc::run), json!({ "ok": false, "output": BROKEN })), |app, _, v| {
                    app.verifying = false;
                    reply(app, v);
                });
            }
            "models:get" => {
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "supported": true, "error": NO_RUN })) };
                let (harness, env, keys) = (self.paths.harness.clone(), self.env.clone(), self.keys_env());
                self.background(move || choice::state(&choice::Ask { run: &run, harness: &harness, env: &env, keys: &keys, exec: &svc::run }, &status::pid_alive), |app, _, v| reply(app, v));
            }
            "models:set" => {
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "ok": false, "error": NO_RUN })) };
                let (harness, env, keys) = (self.paths.harness.clone(), self.env.clone(), self.keys_env());
                let pick = field("pick").unwrap_or(Value::Null);
                let folder = run.clone();
                self.background(move || choice::save(&choice::Ask { run: &run, harness: &harness, env: &env, keys: &keys, exec: &svc::run }, &status::pid_alive, &pick), move |app, _, r| {
                    if let Err(e) = r {
                        return reply(app, json!({ "ok": false, "error": e }));
                    }
                    // 코디네이터의 모델이 바뀌었으면 터미널을 다시 띄운다. 대화는 이어 연다
                    let now = models::role_model(&folder, "coordinator").unwrap_or_default();
                    if app.term.as_ref().is_some_and(|t| t.spec.run == folder && t.spec.model != now) {
                        // 도구가 바뀌면 앞 도구가 남긴 모델과 한도를 보이지 않는다
                        if app.term.as_ref().is_some_and(|t| t.spec.tool() != models::coordinator_tool(now.as_deref())) {
                            let _ = std::fs::remove_file(app.status_file());
                        }
                        app.stop_term();
                        app.to_tower("term:retry", &json!({ "stopped": true }));
                    }
                    reply(app, json!({ "ok": true }));
                });
            }
            "workers:limit" => {
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "error": NO_RUN })) };
                let (total_mem, free_mem) = win::memory();
                let machine = svc::Machine { cores: std::thread::available_parallelism().map_or(1, usize::from), total_mem, free_mem };
                let mut st = svc::worker_limit_state(&run, &machine);
                st["text"] = json!(svc::worker_limit_text(&st));
                reply(self, st);
            }
            "workers:limit:set" => {
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "ok": false, "error": NO_RUN })) };
                reply(self, match svc::set_worker_limit(&run, arg.get("value").unwrap_or(&Value::Null)) {
                    Ok(()) => json!({ "ok": true }),
                    Err(e) => json!({ "ok": false, "error": e }),
                });
            }
            "project:pick" => self.pick_folder("대상 프로젝트 폴더 고르기", Box::new(move |app, p| reply(app, json!(p)))),
            "install" => self.install(if arg.is_object() { arg.clone() } else { json!({}) }, reply),
            "runs:list" | "folders:list" => {
                let runs = self.known_runs();
                reply(self, run_list(&runs, self.prefs().get("currentRun").and_then(Value::as_str), channel == "folders:list"));
            }
            // 모든 프로젝트 화면: 아는 실행 폴더마다의 상태. 기록 파일만 읽는다
            "projects:list" => {
                let (runs, current, live) = (self.known_runs(), self.current_run(), self.term.is_some());
                let work = move || {
                    let one = |run: &String| {
                        let mut p = projects::read_project(run, &status::pid_alive, sys::now_ms());
                        p["name"] = json!(basename(run));
                        p["current"] = json!(current.as_ref() == Some(run));
                        p
                    };
                    json!({ "projects": runs.iter().map(one).collect::<Vec<_>>(), "live": live })
                };
                self.background(work, |app, _, v| reply(app, v));
            }
            "projects:titles" => {
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "ok": false, "error": NO_RUN })) };
                let numbers = arg.get("numbers").and_then(Value::as_array).cloned().unwrap_or_default();
                self.background(move || projects::read_titles(&run, &numbers, &gh), |app, _, r| {
                    reply(app, match r {
                        Ok(titles) => json!({ "ok": true, "titles": titles }),
                        Err(e) => json!({ "ok": false, "error": e }),
                    })
                });
            }
            "runs:add" => self.pick_run_folder(reply),
            "folders:pick" => self.pick_run_folder(Box::new(move |app, r| {
                let out = if truthy(r.get("ok")) {
                    let run = js_str(r.get("run"));
                    json!({ "ok": true, "folder": { "name": basename(&run), "path": run } })
                } else {
                    r
                };
                reply(app, out);
            })),
            "runs:select" => {
                let run = field("run");
                if run.as_ref().and_then(Value::as_str) == Some("") {
                    return self.switched(String::new(), reply);
                }
                match self.allowed_run(run.as_ref()) {
                    Some(run) => self.switched(run, reply),
                    None => reply(self, json!({ "ok": false })),
                }
            }
            "folders:select" => match self.allowed_run(arg.get("path")) {
                Some(run) => self.switched(run, reply),
                None => reply(self, json!({ "ok": false })),
            },
            "app:info" => {
                let run = self.current_run();
                // Claude가 아닌 모델을 고른 폴더는 Pi나 agy로 돈다(ADR 0024, 0025)
                let other = run.as_deref().and_then(|r| models::role_model(r, "coordinator").ok().flatten()).filter(|m| !models::is_claude_id(m));
                if let (Some(run), Some(model)) = (&run, other) {
                    let name = model.split('/').next_back().unwrap_or_default();
                    let product = if models::coordinator_tool(Some(&model)) == Tool::Agy { "Antigravity CLI" } else { "Pi" };
                    return reply(self, json!({ "user": basename(run), "sub": format!("{product} · {name}"), "product": product, "version": "", "model": model, "claude": false }));
                }
                let line = self.status_line();
                let finish = move |app: &mut App, version: String| {
                    let v = if version.is_empty() { "모름".to_string() } else { format!("v{version}") };
                    let model = line.get("model").filter(|m| !m.is_null()).cloned().unwrap_or_else(|| json!("모름(코디네이터가 한 번 답하면 보입니다)"));
                    let sub = if version.is_empty() { "Claude Code".to_string() } else { format!("Claude Code v{version}") };
                    reply(app, json!({ "user": run.as_deref().map(basename).unwrap_or_else(|| "실행 폴더 없음".into()), "sub": sub, "product": "Claude Code", "version": v, "model": model, "claude": true }));
                };
                if let Some(version) = self.status_line().get("version").filter(|v| !v.is_null()).map(|v| js_str(Some(v))) {
                    return finish(self, version);
                }
                let bin = if self.test_env("TERRARIUM_FAKE_CLAUDE").is_some() { None } else { self.claude_bin() };
                self.remember(
                    "claude-version",
                    Duration::from_secs(365 * 24 * 3600),
                    move || {
                        let Some((bin, mut args)) = bin else { return json!("") };
                        args.push("--version".into());
                        let r = svc::run(svc::Call { bin: &bin, args: &args, base: None, env: &[], cwd: None, timeout: Duration::from_secs(20) });
                        let found = r.stdout.split(|c: char| !(c.is_ascii_digit() || c == '.')).find(|p| p.split('.').filter(|x| !x.is_empty()).count() >= 3).unwrap_or("");
                        json!(found.trim_matches('.').split('.').take(3).collect::<Vec<_>>().join("."))
                    },
                    Box::new(move |app, v| finish(app, v.as_str().unwrap_or("").to_string())),
                );
            }
            "usage:get" => {
                let s = self.status_line();
                let at = |sec: f64| win::local_time(sec);
                let mut meters = Vec::new();
                for (key, label, color, weekly) in [("fiveHour", "5시간 한도", "#f07a73", false), ("sevenDay", "주간 한도", "#f4d58d", true)] {
                    let Some(w) = s.get(key).filter(|w| truthy(Some(w))) else { continue };
                    let reset = w.get("resetsAt").and_then(Value::as_f64).filter(|r| *r != 0.0).map(|r| {
                        let (month, day, h, m) = at(r);
                        if weekly { format!("resets {month}/{day} {h:02}:{m:02}") } else { format!("resets {h:02}:{m:02}") }
                    });
                    meters.push(json!({ "label": label, "pct": w.get("pct"), "resetText": reset.unwrap_or_default(), "color": color }));
                }
                if let Some(context) = s.get("context").filter(|c| !c.is_null()) {
                    meters.push(json!({ "label": "코디네이터 컨텍스트", "pct": context, "resetText": "/compact로 줄임", "color": "#6cb6ff" }));
                }
                let note = if meters.is_empty() {
                    "아직 없음: 코디네이터가 한 번 답한 뒤에 보입니다(한도 막대는 Claude Pro·Max 구독에서만 옵니다).".to_string()
                } else {
                    let read = terrarium_harness::port::gh_deps::date_parse(s.get("at")).map(|ms| {
                        let (_, _, h, m) = at(ms as f64 / 1000.0);
                        format!("{h:02}:{m:02}")
                    });
                    format!("코디네이터 statusline에서 읽음 · {}", read.unwrap_or_default())
                };
                reply(self, json!({ "available": !meters.is_empty(), "meters": meters, "note": note }));
            }
            "limits:get" => {
                let uses_agy = self.current_run().is_some_and(|r| svc::read_gemini_cli(&r).is_ok_and(|c| c == "agy"));
                let offline = self.offline();
                let env = self.env.clone();
                let agy_offline = offline && !env.contains_key("HARNESS_AGY_BIN");
                let finish = move |app: &mut App, gh_rate: Value, rows: Option<Value>| {
                    let agy = match rows {
                        Some(rows) => json!({ "rows": rows }),
                        None => Value::Null,
                    };
                    let status = app.status_line();
                    let keys = app.keys_status();
                    let input = ui::Limits { status: &status, gh: &gh_rate, keys: &keys, agy: &agy, now: sys::now_ms() as f64 };
                    reply(app, Value::Array(ui::build_limits(&input, &|sec| win::local_time(sec))));
                };
                self.remember(
                    "gh-rate",
                    Duration::from_secs(60),
                    move || {
                        if offline {
                            return Value::Null;
                        }
                        let args: Vec<String> = ["api", "rate_limit"].iter().map(|a| a.to_string()).collect();
                        let core = gh(&args).ok().and_then(|out| serde_json::from_str::<Value>(&out).ok()).and_then(|j| j.pointer("/resources/core").cloned());
                        core.map(|c| json!({ "limit": c.get("limit"), "remaining": c.get("remaining"), "reset": c.get("reset") })).unwrap_or(Value::Null)
                    },
                    Box::new(move |app, gh_rate| {
                        if !uses_agy {
                            return finish(app, gh_rate, None);
                        }
                        app.remember(
                            "agy-rows",
                            Duration::from_secs(60),
                            move || if agy_offline { Value::Null } else { svc::agy_quota(&env, &svc::run) },
                            Box::new(move |app, rows| finish(app, gh_rate, Some(rows))),
                        );
                    }),
                );
            }
            "app:version" => {
                let v = json!(self.version);
                reply(self, v);
            }
            "account:get" => {
                let run = self.current_run();
                let repo = run.as_ref().and_then(|r| read_json(&format!("{r}/harness.json"))).and_then(|c| c.get("designatedRepo").filter(|v| !v.is_null()).map(|v| js_str(Some(v)))).unwrap_or_default();
                let offline = self.offline();
                self.remember(
                    "gh-login",
                    Duration::from_secs(300),
                    move || {
                        if offline {
                            return Value::Null;
                        }
                        let args: Vec<String> = ["api", "user", "--jq", ".login"].iter().map(|a| a.to_string()).collect();
                        gh(&args).ok().map(|s| js_trim(&s).to_string()).filter(|s| !s.is_empty()).map_or(Value::Null, Value::String)
                    },
                    Box::new(move |app, login| {
                        let state = match ui::preflight_state(&app.prefs(), &app.version) {
                            "passed" => "통과",
                            "stale" => "업데이트됨(자동으로 다시 점검)",
                            _ => "필요(설정 → 계정)",
                        };
                        let name = login.as_str().map(str::to_string);
                        reply(app, json!({
                            "name": name.clone().unwrap_or_else(|| "GitHub 로그인 안 됨".into()),
                            "email": if name.is_some() { "GitHub 계정(gh)" } else { "설정 → 계정에서 gh 로그인" },
                            "repo": if repo.is_empty() { "없음".to_string() } else { repo },
                            "run": run.as_deref().map(basename).unwrap_or_else(|| "없음".into()),
                            "preflight": state,
                            "note": "",
                        }));
                    }),
                );
            }
            "rules:status" => match self.current_run() {
                Some(run) => {
                    let harness = self.paths.harness.clone();
                    self.background(move || svc::check_rules(&run, &harness, &svc::run), |app, _, v| reply(app, v));
                }
                None => reply(self, json!({ "state": "unknown", "run": null, "files": [] })),
            },
            "rules:apply" => {
                let Some(run) = self.current_run() else { return reply(self, json!({ "ok": false, "error": "실행 폴더가 없습니다." })) };
                let was_running = self.term.is_some();
                let busy = if was_running { self.flow.busy_count() } else { 0 };
                self.may_switch(
                    true,
                    busy,
                    "코디네이터를 닫고 규칙을 갱신한 뒤 다시 띄웁니다",
                    Box::new(move |app, yes| {
                        if !yes {
                            return reply(app, json!({ "ok": false, "cancelled": true }));
                        }
                        app.stop_term();
                        let harness = app.paths.harness.clone();
                        app.background(move || svc::apply_rules(&run, &harness, &svc::run), move |app, _, result| {
                            if was_running {
                                app.to_tower("term:retry", &json!({ "stopped": true })); // 갱신이 실패해도 다시 띄운다
                            }
                            reply(app, result);
                        });
                    }),
                );
            }
            "term:start" => self.term_start(arg.clone(), reply),
            "agents:list" => reply(self, agent_list(&self.env, &self.paths.harness)),
            "settings:open" => {
                let tab = field("tab").and_then(|t| t.as_str().map(str::to_string)).filter(|t| ["coordinator", "operator", "worker", "agents", "accounts", "computers", "install", "progress", "errors"].contains(&t.as_str())).unwrap_or_else(|| "accounts".into());
                self.open_settings(&tab, None);
                reply(self, json!({ "ok": true }));
            }
            "settings:close" => {
                self.close_settings();
                reply(self, json!({ "ok": true }));
            }
            "reports:get" => {
                let state = self.reports_state();
                reply(self, state);
            }
            "reports:set" => {
                let result = self.reports_set(field("on") == Some(Value::Bool(true)));
                reply(self, result);
            }
            "reports:clear" => {
                self.reports_clear();
                reply(self, json!({ "ok": true }));
            }
            "reports:open" => {
                if let Some(dir) = self.reports_dir() {
                    self.open_url(&dir);
                }
                reply(self, json!({ "ok": true }));
            }
            "computers:get" => {
                let computers = self.prefs().get("computers").cloned().unwrap_or_else(|| json!([]));
                reply(self, json!({ "computers": computers }));
            }
            "computers:set" => match svc::check_computers(arg.get("computers")) {
                Ok(computers) => {
                    self.write_prefs(json!({ "computers": computers }));
                    // 고른 컴퓨터의 주소가 바뀌었으면 따라가고, 목록에서 빠졌으면 이 PC로 돌린다
                    let name = self.remote_name();
                    let kept = if self.computer(&name).is_some() { name.as_str() } else { "" };
                    let result = if name.is_empty() { Ok(()) } else { self.write_remote(kept) };
                    reply(self, match result {
                        Ok(()) => json!({ "ok": true }),
                        Err(e) => json!({ "ok": false, "error": e }),
                    });
                }
                Err(e) => reply(self, json!({ "ok": false, "error": e })),
            },
            "remote:get" => {
                let has_token = std::path::Path::new(&self.remote_token_file()).exists();
                reply(self, json!({ "supported": true, "name": self.remote_name(), "hasToken": has_token }));
            }
            "remote:token" => {
                let value = field("value").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                reply(self, match remote::secrets::save_token(&self.remote_token_file(), &value) {
                    Ok(()) => json!({ "ok": true }),
                    Err(e) => json!({ "ok": false, "error": e }),
                });
            }
            "remote:set" => {
                let name = field("name").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                let ready = name.is_empty() || std::path::Path::new(&self.remote_token_file()).exists();
                let result = if ready { self.write_remote(&name) } else { Err("다른 컴퓨터에서 돌리려면 Claude 토큰을 먼저 넣으세요.".into()) };
                reply(self, match result {
                    Ok(()) => json!({ "ok": true }),
                    Err(e) => json!({ "ok": false, "error": e }),
                });
            }
            // 떠 있는지만 본다. 띄우는 것은 하달이고, 다 끝나면 서버가 스스로 내려간다(ADR 0022)
            "server:check" => {
                let Ok(Some(target)) = remote::read_target(&self.remote_file()) else { return reply(self, Value::Null) };
                let (exe, env) = (self.harness_exe(), self.env.clone());
                let look = move || remote::server_look(&target, &exe, &env, false);
                self.background(move || or_if_broken(look, json!({ "state": "failed", "why": BROKEN })), |app, _, v| reply(app, v));
            }
            "remote:check" => {
                let name = field("name").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                let target = match self.remote_target(&name) {
                    Ok(t) => t,
                    Err(e) => return reply(self, json!({ "ok": false, "error": e })),
                };
                let (exe, env) = (self.harness_exe(), self.env.clone());
                self.background(move || remote::check(&target, &exe, &env), |app, _, v| reply(app, v));
            }
            "remote:clean" => {
                let name = field("name").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                let target = match self.remote_target(&name) {
                    Ok(t) => t,
                    Err(e) => return reply(self, json!({ "ok": false, "error": e })),
                };
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "ok": false, "error": NO_RUN })) };
                let (exe, env) = (self.harness_exe(), self.env.clone());
                self.background(move || remote::clean(&target, &exe, &run, &env), |app, _, r| {
                    reply(app, match r {
                        Ok(()) => json!({ "ok": true }),
                        Err(e) => json!({ "ok": false, "error": e }),
                    });
                });
            }
            "settings:get" => {
                let repo = self.prefs().get("designatedRepo").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| json!(""));
                reply(self, json!({ "designatedRepo": repo }));
            }
            "settings:save" => {
                let text = field("designatedRepo").filter(|v| !v.is_null()).map(|v| js_str(Some(&v))).unwrap_or_default();
                let v = js_trim(&text).to_string();
                if !v.is_empty() && !svc::is_repo_name(&v) {
                    return reply(self, json!({ "ok": false, "error": "지정 저장소는 <소유자>/<이름> 모양이어야 합니다." }));
                }
                self.write_prefs(json!({ "designatedRepo": v }));
                reply(self, json!({ "ok": true }));
            }
            "status" => {
                let Some(run) = self.allowed_run(arg.get("run")) else { return reply(self, json!({ "ok": false, "error": NO_RUN })) };
                self.background(move || status::read_status(&run, &gh, &status::pid_alive), |app, _, r| {
                    reply(app, match r {
                        Ok(s) => json!({ "ok": true, "status": s }),
                        Err(e) => json!({ "ok": false, "error": e }),
                    })
                });
            }
            "open:url" => {
                if let Some(url) = field("url").and_then(|u| u.as_str().map(str::to_string)).filter(|u| u.starts_with("https://github.com/")) {
                    self.open_url(&url);
                }
                reply(self, Value::Null);
            }
            "term:open-link" => match ui::safe_link(arg.get("url").and_then(Value::as_str)) {
                Some(url) => {
                    self.open_url(&url);
                    reply(self, json!({ "ok": true }));
                }
                None => reply(self, json!({ "ok": false })),
            },
            #[cfg(feature = "testhooks")]
            _ if channel.starts_with("test:") && self.testing.on => self.test_channel(channel, &arg, reply),
            _ => reply(self, Value::Null),
        }
    }

    /// 스모크 시험이 앱 안을 들여다보는 통로(설치본에는 없다).
    #[cfg(feature = "testhooks")]
    fn test_channel(&mut self, channel: &str, arg: &Value, reply: Reply) {
        match channel {
            "test:flowLog" => {
                let log = json!(self.flow_log);
                reply(self, log);
            }
            "test:answers" => {
                self.testing.answers = arg.as_array().into_iter().flatten().filter_map(Value::as_u64).map(|n| n as usize).collect();
                reply(self, Value::Null);
            }
            "test:state" => {
                let state = json!({ "asked": self.testing.asked, "opened": self.testing.opened, "term": self.term.is_some(), "busy": self.flow.busy_count(), "settingsShown": self.settings_shown, "closing": self.closing, "prefs": self.prefs() });
                reply(self, state);
            }
            "test:close" => {
                // 답은 창을 닫기 전에 보낸다
                reply(self, Value::Null);
                let proxy = self.proxy.clone();
                let _ = proxy.send_event(UserEvent::Do(Box::new(|app, target| app.request_close(target))));
            }
            "test:selectRun" => {
                let run = arg.as_str().unwrap_or("").to_string();
                self.select_run(run, Box::new(move |app, ok| reply(app, json!(ok))));
            }
            "test:emit" => {
                let channel = arg.get("channel").and_then(Value::as_str).unwrap_or("").to_string();
                self.to_tower(&channel, arg.get("payload").unwrap_or(&Value::Null));
                reply(self, Value::Null);
            }
            // 임시 앱 데이터 폴더의 가짜 키만 다룬다(keys-compat.mjs)
            "test:keys" => {
                let keys: serde_json::Map<String, Value> = self.keys_env().into_iter().map(|(k, v)| (k, json!(v))).collect();
                reply(self, Value::Object(keys));
            }
            // 진짜 대화상자(window.mjs가 찍고 닫는다)
            "test:dialog" => {
                let (parent, options) = (self.hwnd(), arg.clone());
                self.background(move || win::message_box(parent, &options), |app, _, answer| reply(app, json!(answer)));
            }
            "test:size" => {
                let (w, h) = self.content_size();
                reply(self, json!([w, h]));
            }
            "test:resize" => {
                let n = |i: usize| arg.get(i).and_then(Value::as_f64).filter(|v| (100.0..=8000.0).contains(v));
                if let (Some(w), Some(h)) = (n(0), n(1)) {
                    self.set_content_size(w, h);
                }
                reply(self, Value::Null);
            }
            // 뒤에서 도는 일이 죽는 것을 흉내 낸다
            "test:panic" => self.background(|| panic!("시험용 panic"), |app, _, ()| reply(app, Value::Null)),
            "test:openSettings" => {
                self.open_settings(arg.as_str().unwrap_or("accounts"), None);
                reply(self, Value::Null);
            }
            _ => reply(self, get(arg, "x").cloned().unwrap_or(Value::Null)),
        }
    }
}

#[cfg(test)]
#[path = "handlers_tests.rs"]
mod app_tests;
