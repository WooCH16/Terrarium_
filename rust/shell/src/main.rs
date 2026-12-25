//! Terrarium 데스크톱 앱의 Rust 껍데기(app/main.js).
//! 화면(app/tower, app/renderer)은 한 줄도 바꾸지 않고 그대로 읽어 WebView2에 띄운다. 화면은 window.terrarium만 쓴다(preload.js).
//! 화면이 보내는 값은 믿지 않고 여기서 다시 검사한다.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod handlers;
mod report;
mod term;
mod update;
mod win;

use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Component, Path};
use std::time::{Duration, Instant};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use terrarium_harness::app::flow::{FlowTracker, LineCache};
use terrarium_harness::app::reports::Kind;
use terrarium_harness::app::services as svc;
use terrarium_harness::app::watch::Watch;
use terrarium_harness::port::exec::Env;
use wry::http::Response;
use wry::{PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

pub const TITLE_H: f64 = 32.0;
const BUTTONS_W: f64 = 138.0;
const ORIGIN: &str = "http://app.localhost";
/// 앱이 내준 페이지인가. 끝의 /까지 본다(http://app.localhost.example 같은 남의 주소를 거른다).
fn ours(url: &str) -> bool {
    url.starts_with("http://app.localhost/") || url.starts_with("app://localhost/")
}
const POLL: Duration = Duration::from_millis(1000);

/// 주 스레드에서 돌릴 일(작업 스레드의 결과, 화면이 보낸 요청)
pub enum UserEvent {
    Do(Box<dyn FnOnce(&mut App, &EventLoopWindowTarget<UserEvent>) + Send>),
    Ipc { view: View, body: String },
}
pub type Proxy = EventLoopProxy<UserEvent>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Tower,
    Settings,
    Buttons,
}

/// 앱의 자리
pub struct Paths {
    /// app/ (tower, renderer, node_modules)
    pub app: String,
    pub harness: String,
    /// 앱 데이터 폴더(Electron의 userData와 같은 곳)
    pub data: String,
    pub packaged: bool,
}

pub struct Term {
    pub pty: term::Spawned,
    pub generation: u64,
    pub head: String,
    pub resuming: bool,
    pub spec: handlers::TermSpec,
}

/// 만료가 있는 값 하나. 읽는 중에 또 물으면 같은 결과를 기다린다.
#[derive(Default)]
pub struct Remembered {
    pub at: Option<Instant>,
    pub value: Option<Value>,
    pub waiting: Vec<Box<dyn FnOnce(&mut App, Value) + Send>>,
}

/// 시험(스모크)에서 바꿔 끼우는 것
#[derive(Default)]
pub struct Testing {
    pub on: bool,
    /// 대화상자 답(앞에서부터). 비어 있으면 취소 단추.
    pub answers: Vec<usize>,
    pub asked: Vec<Value>,
    pub opened: Vec<String>,
}

pub struct App {
    pub paths: Paths,
    pub version: String,
    pub env: Env,
    pub proxy: Proxy,
    window: Window,
    context: WebContext,
    tower: Option<WebView>,
    buttons: Option<WebView>,
    settings: Option<WebView>,
    pub settings_shown: bool,
    pub flow: FlowTracker,
    pub flow_run: Option<String>,
    pub flow_started: bool,
    pub cache: LineCache,
    pub blank_seq: u64,
    /// 남은 미리보기 이벤트(시각, 이벤트). None이면 미리보기 중이 아니다.
    pub testgo: Option<Vec<(Instant, Value)>>,
    pub test_line: String,
    pub typed: String,
    pub term: Option<Term>,
    pub term_generation: u64,
    pub remembered: HashMap<&'static str, Remembered>,
    pub rechecking: Option<Vec<Box<dyn FnOnce(&mut App, Option<String>) + Send>>>,
    pub verifying: bool,
    pub testing: Testing,
    pub flow_log: Option<Vec<Value>>,
    pub closing: bool,
    updates: Option<update::Updates>,
    reporter: report::Sender,
    /// 오퍼레이터 서버를 1시간마다 확인하는 차례
    pub watch: Watch,
}

pub fn fwd(p: &str) -> String {
    p.replace('\\', "/")
}

fn mime(p: &str) -> &'static str {
    match p.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        _ => "application/octet-stream",
    }
}
/// 화면이 읽을 수 있는 곳만 낸다.
fn served(path: &str) -> bool {
    const ALLOWED: [&str; 6] = ["tower/", "renderer/", "node_modules/react/", "node_modules/react-dom/", "node_modules/@fontsource/", "node_modules/@xterm/"];
    Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) && !path.contains(['\\', ':']) && ALLOWED.iter().any(|a| path.starts_with(a))
}

const BUTTONS_PAGE: &str = include_str!("buttons.html");
const PRELOAD: &str = include_str!("preload.js");

impl App {
    fn webview(&mut self, view: View, url: &str, bounds: Rect) -> wry::Result<WebView> {
        let root = self.paths.app.clone();
        let proxy = self.proxy.clone();
        let load = self.proxy.clone();
        let base = serde_json::to_string(&format!("{ORIGIN}/node_modules/@xterm")).unwrap_or_default();
        let script = PRELOAD.replace("__XTERM_BASE__", &base);
        let mut args = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --enable-features=RemoveRedirectionBitmap".to_string();
        // 시험에서만: 스모크와 업데이트 연습이 개발자 도구 규약(CDP)으로 화면을 움직인다. 배포 빌드에는 컴파일되지 않는다.
        if let Some(port) = self.env.get("TERRARIUM_CDP_PORT").filter(|p| cfg!(feature = "testhooks") && p.chars().all(|c| c.is_ascii_digit())) {
            args.push_str(&format!(" --remote-debugging-port={port} --disable-backgrounding-occluded-windows --disable-background-timer-throttling"));
        }
        let window = &self.window;
        let mut builder = WebViewBuilder::with_web_context(&mut self.context)
            .with_bounds(bounds)
            .with_background_color((14, 13, 11, 255))
            .with_custom_protocol("app".into(), move |_id, request| {
                let path = request.uri().path().trim_start_matches('/').to_string();
                // Electron(file://)에는 없는 요청이라 빈 답을 준다
                if path == "favicon.ico" {
                    return Response::builder().status(204).body(Cow::Owned(Vec::new())).unwrap_or_default();
                }
                let body = if path == "__shell/buttons.html" {
                    Some(BUTTONS_PAGE.as_bytes().to_vec())
                } else if served(&path) {
                    std::fs::read(format!("{root}/{path}")).ok()
                } else {
                    None
                };
                match body {
                    Some(body) => Response::builder().header("Content-Type", mime(&path)).body(Cow::Owned(body)).unwrap_or_default(),
                    None => Response::builder().status(404).body(Cow::Owned(Vec::new())).unwrap_or_default(),
                }
            })
            .with_ipc_handler(move |request| {
                // 앱의 화면에서 온 것만 받는다
                if ours(&request.uri().to_string()) {
                    let _ = proxy.send_event(UserEvent::Ipc { view, body: request.into_body() });
                }
            })
            // 화면 안에서 다른 페이지로 가지 않는다. 새 창의 https 링크는 기본 브라우저로 연다.
            .with_navigation_handler(|url| ours(&url))
            .with_new_window_req_handler(move |url| {
                if url.starts_with("https://") {
                    win::open_external(&url);
                }
                false
            })
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(false)
            .with_additional_browser_args(args)
            .with_devtools(true)
            .with_url(url);
        if view != View::Buttons {
            builder = builder.with_initialization_script(&script);
        }
        if view == View::Tower {
            builder = builder.with_on_page_load_handler(move |event, _| {
                if matches!(event, PageLoadEvent::Finished) {
                    // 화면을 (다시) 읽으면 지금 실행의 세션을 다시 보낸다
                    let _ = load.send_event(UserEvent::Do(Box::new(|app, _| {
                        app.flow.replay();
                        app.flush_flow();
                    })));
                }
            });
        }
        builder.build_as_child(window)
    }

    fn view(&self, view: View) -> Option<&WebView> {
        match view {
            View::Tower => self.tower.as_ref(),
            View::Settings => self.settings.as_ref(),
            View::Buttons => self.buttons.as_ref(),
        }
    }
    fn script(&self, view: View, js: &str) {
        if let Some(v) = self.view(view) {
            let _ = v.evaluate_script(js);
        }
    }
    /// 관제탑에 알린다.
    pub fn to_tower(&self, channel: &str, payload: &Value) {
        self.emit(View::Tower, channel, payload);
    }
    pub fn emit(&self, view: View, channel: &str, payload: &Value) {
        self.script(view, &format!("window.__terrariumBridge&&window.__terrariumBridge.emit({},{})", Value::from(channel), payload));
    }
    pub fn reply(&self, view: View, id: u64, result: Result<Value, String>) {
        let (ok, value) = match result {
            Ok(v) => (true, v),
            Err(e) => (false, Value::String(e)),
        };
        self.script(view, &format!("window.__terrariumBridge&&window.__terrariumBridge.reply({id},{ok},{value})"));
    }

    fn logical_size(&self) -> (f64, f64) {
        let s = self.window.inner_size().to_logical::<f64>(self.window.scale_factor());
        (s.width, s.height)
    }
    fn bounds(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { position: LogicalPosition::new(x, y).into(), size: LogicalSize::new(w, h).into() }
    }
    pub fn fit(&self) {
        let (w, h) = self.logical_size();
        if let Some(v) = &self.tower {
            let _ = v.set_bounds(Self::bounds(0.0, 0.0, w, h));
        }
        if let Some(v) = &self.settings {
            let _ = v.set_bounds(Self::bounds(0.0, TITLE_H, w, (h - TITLE_H).max(0.0)));
        }
        if let Some(v) = &self.buttons {
            let _ = v.set_bounds(Self::bounds((w - BUTTONS_W).max(0.0), 0.0, BUTTONS_W, TITLE_H));
        }
        self.script(View::Buttons, &format!("window.setMaximized&&window.setMaximized({})", self.window.is_maximized()));
    }

    /// 설정 화면: 본창 안에 겹쳐 띄운다. 뒤의 관제탑·코디네이터 터미널은 그대로 산다.
    pub fn open_settings(&mut self, tab: &str, project: Option<&str>) {
        let (w, h) = self.logical_size();
        if self.settings.is_none() {
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            query.append_pair("tab", tab);
            if let Some(p) = project {
                query.append_pair("project", p);
            }
            let url = format!("app://localhost/renderer/index.html?{}", query.finish());
            match self.webview(View::Settings, &url, Self::bounds(0.0, TITLE_H, w, (h - TITLE_H).max(0.0))) {
                Ok(v) => self.settings = Some(v),
                Err(e) => return report::note(Kind::Window, &format!("설정 화면을 띄우지 못함: {e}")),
            }
            // 창 단추가 설정 화면 위에 남도록 다시 올린다(32px 위라 겹치지 않는다)
        } else {
            // 다시 열 때마다 저장하지 않은 입력을 버리고 지금 값을 다시 읽는다
            let payload = match project {
                Some(p) => json!({ "tab": tab, "project": p }),
                None => json!(tab),
            };
            self.emit(View::Settings, "settings:tab", &payload);
        }
        if let Some(v) = &self.settings {
            let _ = v.set_visible(true);
            let _ = v.focus();
        }
        self.settings_shown = true;
        self.fit();
    }
    pub fn close_settings(&mut self) {
        if let Some(v) = &self.settings {
            let _ = v.set_visible(false);
        }
        self.settings_shown = false;
        if let Some(v) = &self.tower {
            let _ = v.focus();
        }
    }
    pub fn reload(&self) {
        let view = if self.settings_shown { View::Settings } else { View::Tower };
        self.script(view, "location.reload()");
    }
    pub fn devtools(&self) {
        if let Some(v) = self.view(if self.settings_shown { View::Settings } else { View::Tower }) {
            v.open_devtools();
        }
    }
    /// 시험용: 창 안쪽 크기를 읽고 바꾼다.
    pub fn content_size(&self) -> (f64, f64) {
        self.logical_size()
    }
    pub fn set_content_size(&mut self, width: f64, height: f64) {
        let scale = self.window.scale_factor();
        win::set_client_size(self.window.hwnd(), (width * scale).round() as i32, (height * scale).round() as i32);
        self.fit();
    }
    pub fn hwnd(&self) -> isize {
        self.window.hwnd()
    }
    pub fn window_action(&mut self, action: &str, target: &EventLoopWindowTarget<UserEvent>) {
        match action {
            "window:min" => self.window.set_minimized(true),
            "window:max" => {
                self.window.set_maximized(!self.window.is_maximized());
                self.fit();
            }
            "window:close" => self.request_close(target),
            _ => {}
        }
    }

    /// 대화상자. 화면이 멈추지 않게 따로 띄우고 결과를 주 스레드로 돌려준다.
    pub fn ask(&mut self, options: Value, then: impl FnOnce(&mut App, &EventLoopWindowTarget<UserEvent>, usize) + Send + 'static) {
        let proxy = self.proxy.clone();
        if self.testing.on {
            let cancel = options.get("cancelId").and_then(Value::as_u64).unwrap_or(0) as usize;
            let answer = if self.testing.answers.is_empty() { cancel } else { self.testing.answers.remove(0) };
            self.testing.asked.push(options);
            let _ = proxy.send_event(UserEvent::Do(Box::new(move |app, target| then(app, target, answer))));
            return;
        }
        let parent = self.hwnd();
        std::thread::spawn(move || {
            let answer = win::message_box(parent, &options);
            let _ = proxy.send_event(UserEvent::Do(Box::new(move |app, target| then(app, target, answer))));
        });
    }

    /// 창을 닫을 때 진행 중인 세션이 있으면 묻는다.
    pub fn request_close(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        let _ = target;
        if self.closing {
            return;
        }
        let n = self.flow.busy_count();
        if n == 0 {
            self.closing = true;
            return;
        }
        let options = json!({ "type": "warning", "buttons": ["확인", "돌아가기"], "defaultId": 1, "cancelId": 1, "title": "Terrarium", "message": "진행중인 세션이 있습니다.",
            "detail": format!("돌고 있는 세션 {n}개(코디네이터·어드바이저·오퍼레이터·워커).\n\n확인을 누르면 앱과 코디네이터 터미널이 닫힙니다. 코디네이터의 지금 차례(판정·반영·보고)는 끊깁니다. 이미 하달된 오퍼레이터·워커는 따로 돌며 끝까지 갑니다.") });
        self.ask(options, |app, _, answer| {
            if answer == 0 {
                app.closing = true;
            }
        });
    }
}

/// 설치본은 실행 파일 옆의 resources/, 개발 중에는 저장소의 app/과 harness/.
/// packaged가 true면 시험용 환경 변수를 모두 무시한다. testhooks 없이 빌드한 것은 어디에 두든 true다.
fn find_paths(env: &Env) -> Option<Paths> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let installed = dir.join("resources/app/tower/index.html").exists();
    let packaged = installed || !cfg!(feature = "testhooks");
    let (app, harness) = if installed {
        (dir.join("resources/app"), dir.join("resources/harness"))
    } else {
        let app = match env.get("TERRARIUM_APP_DIR").filter(|_| !packaged) {
            Some(p) => std::path::PathBuf::from(p),
            None => dir.ancestors().map(|a| a.join("app")).find(|a| a.join("tower/index.html").exists())?,
        };
        let harness = app.parent()?.join("harness");
        (app, harness)
    };
    let data = env
        .get("TERRARIUM_USER_DATA")
        .filter(|_| !packaged)
        .cloned()
        .unwrap_or_else(|| {
            // Electron의 userData처럼 %APPDATA%\<productName>. 설치 연습(TerrariumRehearsal)은 진짜 데이터를 건드리지 않는다.
            let name = package(&app).and_then(|p| p["productName"].as_str().filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric())).map(str::to_string));
            format!("{}\\{}", env_var(env, "APPDATA").unwrap_or("."), name.as_deref().unwrap_or("Terrarium"))
        });
    let text = |p: std::path::PathBuf| fwd(&p.to_string_lossy());
    Some(Paths { app: text(app), harness: text(harness), data: fwd(&data), packaged })
}

/// 이름의 대소문자를 가리지 않는 환경 변수
fn env_var<'a>(env: &'a Env, name: &str) -> Option<&'a str> {
    env.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|x| x.1.as_str())
}

fn package(app: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(app.join("package.json")).ok()?).ok()
}

fn icon(file: &str) -> Option<Icon> {
    let decoder = png::Decoder::new(std::fs::File::open(file).ok()?);
    let mut reader = decoder.read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut data).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    data.truncate(info.buffer_size());
    Icon::from_rgba(data, info.width, info.height).ok()
}

/// --statusline <파일>: Claude Code의 statusline 명령(app/lib/statusline.mjs)
fn statusline(out: Option<&str>) {
    let mut raw = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut raw);
    let (snap, line) = svc::statusline(&String::from_utf8_lossy(&raw));
    if let Some(out) = out {
        let _ = std::fs::write(format!("{out}.tmp"), snap.to_string()).and_then(|()| std::fs::rename(format!("{out}.tmp"), out));
    }
    let _ = std::io::stdout().write_all(line.as_bytes());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--statusline") {
        return statusline(args.get(1).map(String::as_str));
    }
    let env: Env = std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    let Some(paths) = find_paths(&env) else {
        win::message_box(0, &json!({ "type": "warning", "buttons": ["확인"], "message": "앱 파일(app/tower)을 찾지 못했습니다." }));
        return;
    };
    let testing = !paths.packaged && env.get("TERRARIUM_SMOKE").is_some_and(|v| !v.is_empty());
    // 앱은 하나만 뜬다: 둘이면 같은 실행 폴더에 코디네이터가 둘이 된다
    if !testing && !win::single_instance(&paths.data) {
        return;
    }
    let manifest = package(Path::new(&paths.app)).unwrap_or_default();
    let version = manifest["version"].as_str().unwrap_or(env!("CARGO_PKG_VERSION")).to_string();
    report::init(&paths.data, &version, &env);
    let reporter = report::Sender::new(&paths, &env);
    // 업데이트 확인은 설치판만(update.rs). 주소를 바꾸는 것은 testhooks 빌드의 설치 연습뿐이다.
    let url = env_var(&env, "TERRARIUM_UPDATE_URL").filter(|_| cfg!(feature = "testhooks"));
    let updates = std::env::current_exe().ok().and_then(|exe| update::Updates::new(&exe, &manifest, env_var(&env, "LOCALAPPDATA")?, url));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    // 처음 크기는 1440×900이되 화면의 작업 영역(작업 표시줄을 뺀 곳)보다 크지 않게
    let factor = event_loop.primary_monitor().map_or(1.0, |m| m.scale_factor());
    let (width, height) = win::work_area().map_or((1440.0, 900.0), |(w, h)| ((f64::from(w) / factor).min(1440.0), (f64::from(h) / factor).min(900.0)));
    let window = WindowBuilder::new()
        .with_title("Terrarium")
        .with_window_icon(icon(&format!("{}/tower/icon.png", paths.app)))
        .with_inner_size(LogicalSize::new(width, height))
        .with_background_color((14, 13, 11, 255))
        .with_visible(false)
        .with_drag_and_drop(false)
        .build(&event_loop)
        .expect("창");
    win::hide_title_bar(window.hwnd());
    // 제목 표시줄을 감춘 뒤에 안쪽 크기를 다시 맞춘다(tao의 크기에는 감춘 줄의 높이가 더해진다)
    let scale = window.scale_factor();
    win::set_client_size(window.hwnd(), (width * scale).round() as i32, (height * scale).round() as i32);
    if let Some(m) = window.current_monitor() {
        let (screen, size, origin) = (m.size(), window.outer_size(), m.position());
        window.set_outer_position(tao::dpi::PhysicalPosition::new(origin.x + (screen.width as i32 - size.width as i32) / 2, origin.y + (screen.height as i32 - size.height as i32) / 2));
    }

    let millis = |name: &str| env.get(name).filter(|_| !paths.packaged).and_then(|v| v.parse::<f64>().ok());
    let (quiet, linger) = (millis("TERRARIUM_FLOW_QUIET_MS"), millis("TERRARIUM_FLOW_LINGER_MS"));
    let context = WebContext::new(Some(std::path::PathBuf::from(format!("{}/webview2", paths.data))));
    let mut app = App {
        flow: FlowTracker::new(quiet, linger),
        flow_log: testing.then(Vec::new),
        testing: Testing { on: testing, ..Default::default() },
        paths,
        version,
        env,
        proxy,
        window,
        context,
        tower: None,
        buttons: None,
        settings: None,
        settings_shown: false,
        flow_run: None,
        flow_started: false,
        cache: LineCache::default(),
        blank_seq: 0,
        testgo: None,
        test_line: String::new(),
        typed: String::new(),
        term: None,
        term_generation: 0,
        remembered: HashMap::new(),
        rechecking: None,
        verifying: false,
        closing: false,
        updates,
        reporter,
        watch: Watch::default(),
    };
    app.watch_from_settings();
    let (w, h) = app.logical_size();
    match app.webview(View::Tower, "app://localhost/tower/index.html", App::bounds(0.0, 0.0, w, h)) {
        Ok(v) => app.tower = Some(v),
        Err(e) => {
            report::note(Kind::Window, &format!("관제탑을 띄우지 못함: {e}"));
            win::message_box(0, &json!({ "type": "warning", "buttons": ["확인"], "message": "화면(WebView2)을 띄우지 못했습니다.", "detail": e.to_string() }));
            return;
        }
    }
    app.buttons = app.webview(View::Buttons, "app://localhost/__shell/buttons.html", App::bounds((w - BUTTONS_W).max(0.0), 0.0, BUTTONS_W, TITLE_H)).ok();
    app.window.set_visible(true);
    app.fit();
    app.start_flow();

    let mut next_poll = Instant::now() + POLL;
    event_loop.run(move |event, target, control_flow| {
        match event {
            Event::UserEvent(UserEvent::Do(job)) => job(&mut app, target),
            Event::UserEvent(UserEvent::Ipc { view, body }) => app.ipc(view, &body, target),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => app.request_close(target),
            Event::WindowEvent { event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }, .. } => app.fit(),
            Event::WindowEvent { event: WindowEvent::Focused(true), .. } => {
                let view = if app.settings_shown { View::Settings } else { View::Tower };
                if let Some(v) = app.view(view) {
                    let _ = v.focus();
                }
            }
            _ => {}
        }
        let now = Instant::now();
        app.play_testgo(now);
        app.poll_update(now);
        app.poll_reports(now);
        app.poll_server();
        if now >= next_poll {
            app.poll_flow();
            next_poll = now + POLL;
        }
        if app.closing {
            app.stop_term();
            *control_flow = ControlFlow::Exit;
            return;
        }
        let wake = app.testgo.as_ref().and_then(|t| t.first()).map_or(next_poll, |t| t.0.min(next_poll));
        let wake = app.update_due().map_or(wake, |t| t.min(wake));
        *control_flow = ControlFlow::WaitUntil(wake);
    });
}
