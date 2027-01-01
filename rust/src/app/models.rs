//! 설정 화면의 코디네이터·오퍼레이터·워커 탭: 회사마다의 연결 상태와 모델 목록, 고른 것 저장.
//! 고른 것의 모양과 뜻은 port::models가 정한다. 여기는 바깥 프로그램에 묻고 파일을 쓴다.
use super::services::{run_agy, run_busy, Call, Out};
use super::status::Alive;
use crate::jsx::js_trim;
use crate::port::agy::{agy_refusal, agy_version};
use crate::port::cmd::preflight::{ask_args, is_denied};
use crate::port::cmd::pi_coordinator::refusal;
use crate::port::config::load_operator_config;
use crate::port::env_file::read_secret;
use crate::port::exec::Env;
use crate::port::launch::tmp_dir;
use crate::port::model_exec::launcher;
use crate::port::models::{self, ALL, COMPANIES};
use serde_json::{json, Map, Value};
use std::time::Duration;

/// 계정이 쓸 수 있는 Claude 모델을 목록으로 주는 명령이 없어 하네스가 갖고 있는 목록이다.
/// Claude Code로 하나씩 불러 답한 것만 넣는다(2026-12-23, 구독 계정). Sonnet 4.5는 거절돼 뺐다.
const CLAUDE: [(&str, &str); 16] = [
    ("claude-fable-5-2", "Fable 5.2"),
    ("claude-fable-5-1", "Fable 5.1"),
    ("claude-fable-5", "Fable 5"),
    ("claude-opus-5-6", "Opus 5.6"),
    ("claude-opus-5-5", "Opus 5.5"),
    ("claude-opus-5", "Opus 5"),
    ("claude-opus-4-8", "Opus 4.8"),
    ("claude-opus-4-7", "Opus 4.7"),
    ("claude-opus-4-6", "Opus 4.6"),
    ("claude-opus-4-5", "Opus 4.5"),
    ("claude-sonnet-5-6", "Sonnet 5.6"),
    ("claude-sonnet-5-5", "Sonnet 5.5"),
    ("claude-sonnet-5", "Sonnet 5"),
    ("claude-sonnet-4-6", "Sonnet 4.6"),
    ("claude-haiku-5-5", "Haiku 5.5"),
    ("claude-haiku-4-5", "Haiku 4.5"),
];
/// agy를 아직 확인하지 않았거나 로그인하지 않아 물을 수 없을 때 보일 목록(agy 1.6.3이 낸 것, 2026-12-23)
const AGY: [(&str, &str); 15] = [
    ("gemini-4-neon-xhigh", "Gemini Neon (XHigh)"),
    ("gemini-4-neon-high", "Gemini Neon (High)"),
    ("gemini-4-neon-medium", "Gemini Neon (Medium)"),
    ("gemini-4-neon-low", "Gemini Neon (Low)"),
    ("gemini-4-carbon-high", "Gemini Carbon (High)"),
    ("gemini-4-carbon-medium", "Gemini Carbon (Medium)"),
    ("gemini-4-carbon-low", "Gemini Carbon (Low)"),
    ("gemini-helium-xhigh", "Gemini Helium (XHigh)"),
    ("gemini-helium-high", "Gemini Helium (High)"),
    ("gemini-helium-medium", "Gemini Helium (Medium)"),
    ("gemini-helium-low", "Gemini Helium (Low)"),
    ("gemini-4-hydrogen-xhigh", "Gemini Hydrogen (XHigh)"),
    ("gemini-4-hydrogen-high", "Gemini Hydrogen (High)"),
    ("gemini-4-hydrogen-medium", "Gemini Hydrogen (Medium)"),
    ("gemini-4-hydrogen-low", "Gemini Hydrogen (Low)"),
];
/// Pi는 키가 없는 회사의 모델을 숨긴다. 이 값을 주면 Pi에 든 모델 표를 모두 낸다. 표를 읽을 때만 쓰고 모델은 부르지 않는다.
const ANY_KEY: &str = "list-only";
const NAMES: [(&str, &str, &str); 4] = [("claude", "Claude", ""), ("gemini", "Antigravity", "google"), ("muse", "Meta", "meta"), ("opencode", "OpenCode", "opencode-go")];

pub struct Ask<'a> {
    pub run: &'a str,
    pub harness: &'a str,
    pub env: &'a Env,
    /// 앱에 넣어 둔 API 키
    pub keys: &'a [(String, String)],
    pub exec: &'a (dyn Fn(Call) -> Out + Sync),
}
struct Company {
    /// 아직 쓸 수 없는 까닭과, 고칠 수 있는 설정 탭
    why: Option<(String, &'static str)>,
    /// why가 있어도 목록을 알면 담는다: 연결하기 전에 미리 골라 둘 수 있다
    models: Vec<(String, String)>,
}
type Listed = Option<Vec<(String, String)>>;
fn off(why: impl Into<String>, tab: &'static str) -> Company {
    Company { why: Some((why.into(), tab)), models: Vec::new() }
}

impl Ask<'_> {
    fn config(&self) -> Result<Value, String> {
        load_operator_config(&format!("{}/operator/operator.config.json", self.harness), Some(self.run))
    }
    /// 이름으로 찾은 프로그램을 부른다. 없으면 None. agy는 run_agy로 부른다.
    fn call(&self, name: &str, args: &[&str], env: &[(String, String)], secs: u64) -> Option<Out> {
        let l = launcher(name, self.env)?;
        let args: Vec<String> = l.args.iter().cloned().chain(args.iter().map(|a| a.to_string())).collect();
        let cwd = tmp_dir(self.env);
        Some((self.exec)(Call { bin: &l.bin, args: &args, base: None, env, cwd: Some(&cwd), timeout: Duration::from_secs(secs) }))
    }
    /// 그 회사가 쓰는 비밀값 가운데 있는 것
    fn secrets(&self, cfg: &Value, company: &str) -> Vec<(String, String)> {
        let mut env = self.env.clone();
        env.extend(self.keys.iter().cloned());
        let names = cfg.pointer(&format!("/runners/{company}/secretEnv")).and_then(Value::as_array).cloned().unwrap_or_default();
        names.iter().filter_map(Value::as_str).filter_map(|n| Some((n.to_string(), read_secret(n, &env, Some(self.run), Some(self.harness)).ok()??.value))).collect()
    }

    fn claude(&self) -> Company {
        let Some(r) = self.call("claude", &["auth", "status"], &[], 20) else { return off("프로그램 없음", "agents") };
        let logged_in = serde_json::from_str::<Value>(js_trim(&r.stdout)).ok().and_then(|v| v.get("loggedIn").and_then(Value::as_bool));
        match logged_in {
            Some(true) => Company { why: None, models: CLAUDE.map(|(id, label)| (id.to_string(), label.to_string())).into() },
            Some(false) => off("로그인 안 됨", "accounts"),
            None => off("로그인 상태를 읽지 못함", "accounts"),
        }
    }
    /// Pi는 연결된 회사의 모델만 낸다: "provider model context …" 표
    fn pi(&self, cfg: &Value) -> Listed {
        self.pi_list(&COMPANIES.iter().flat_map(|c| self.secrets(cfg, c)).collect::<Vec<_>>())
    }
    /// 연결과 상관없이 Pi가 아는 모델 모두
    fn pi_known(&self) -> Listed {
        self.pi_list(&["GEMINI_API_KEY", "META_API_KEY", "OPENCODE_API_KEY"].map(|k| (k.to_string(), ANY_KEY.to_string())))
    }
    fn pi_list(&self, env: &[(String, String)]) -> Listed {
        let out = self.call("pi", &["--list-models"], env, 30)?;
        Some(out.stdout.lines().skip(1).filter_map(|l| { let mut w = l.split_whitespace(); Some((w.next()?.to_string(), w.next()?.to_string())) }).collect())
    }
    fn agy(&self) -> Company {
        let wait = |why: &str| Company { models: AGY.map(|(id, label)| (id.to_string(), label.to_string())).into(), ..off(why, "agents") };
        if launcher("agy", self.env).is_none() {
            return wait("프로그램 없음");
        }
        // 확인하지 않은 agy는 목록을 묻는 데도 부르지 않는다
        if agy_refusal(self.run, &|| agy_version(self.env, self.env)).is_some() {
            return wait("agy 확인 필요");
        }
        // "<ID>\t<이름>". Claude 모델과, 다른 에이전트를 부리는 orchestrator도 섞여 나온다
        let out = run_agy(self.env, &["models"], &[], self.exec).map(|r| r.stdout).unwrap_or_default();
        let models: Vec<(String, String)> = out
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(id, name)| (js_trim(id).to_string(), js_trim(name).to_string()))
            .filter(|(id, _)| models::fits("gemini", "agy", id) && !id.contains("orchestrator"))
            .collect();
        if models.is_empty() { wait("로그인 안 됨") } else { Company { why: None, models } }
    }
    fn via_pi(&self, cfg: &Value, company: &str, provider: &str, listed: &Listed, known: &Listed) -> Company {
        let Some(listed) = listed else { return off("프로그램 없음", "agents") };
        // 기본 모델에는 생각하는 정도(":medium")가 붙어 있다. 같은 모델이면 그 이름을 쓴다
        let default = cfg.pointer(&format!("/runners/{company}/modelId")).and_then(Value::as_str).unwrap_or("").to_string();
        // Google에는 조사·화면 조작·로봇 전용 모델도 섞여 있다. 코드를 고치는 워커로 쓸 것만 남긴다
        let works = |m: &str| company != "gemini" || (m.starts_with("gemini-") && !m.contains("computer-use") && !m.contains("robotics"));
        let models_of = |list: &[(String, String)]| -> Vec<(String, String)> {
            list.iter()
                .filter(|(p, m)| p == provider && works(m))
                .map(|(p, m)| (format!("{p}/{m}"), m.clone()))
                .map(|(id, m)| if default.split(':').next() == Some(id.as_str()) { (default.clone(), m) } else { (id, m) })
                .filter(|(id, _)| models::fits(company, "pi", id))
                .collect()
        };
        let models = models_of(listed);
        if !models.is_empty() {
            return Company { why: None, models };
        }
        let models = models_of(known.as_deref().unwrap_or_default());
        let needs_key = cfg.pointer(&format!("/runners/{company}/secretEnv")).is_some();
        // agy가 깔려 있으면 키를 만들지 않고 구독으로 바꿀 수 있다
        if company == "gemini" && self.secrets(cfg, company).is_empty() && launcher("agy", self.env).is_some() {
            return Company { models, ..off("API 키 없음, agy 구독은 에이전트 탭에서 켬", "agents") };
        }
        let why = off(if !needs_key { "로그인 안 됨" } else if self.secrets(cfg, company).is_empty() { "API 키 없음" } else { "모델 목록을 받지 못함" }, "accounts");
        Company { models, ..why }
    }
}

/// 지금 도는 설정에서 회사마다 쓰는 모델
fn current(cfg: &Value) -> Map<String, Value> {
    let allowed = cfg["allowedModels"].as_array().cloned().unwrap_or_default();
    allowed
        .iter()
        .filter_map(Value::as_str)
        .map(|c| {
            let r = &cfg["runners"][c];
            (c.to_string(), r.get("tiers").cloned().unwrap_or_else(|| json!({ ALL: r["modelId"] })))
        })
        .collect()
}

/// 윗 역할의 Antigravity는 agy로만 돈다
const AGY_FIRST: &str = "이 역할은 agy 구독으로만 됨, 에이전트 탭에서 켬";
/// 워커 말고 이 회사가 맡을 수 있는 역할(ADR 0023, 0025, 0026)
fn upper_roles(company: &str) -> &'static [&'static str] {
    match company {
        "claude" | "gemini" => &["coordinator", "operator"],
        c if models::UPPER_VIA_PI.contains(&c) => &["coordinator", "operator"],
        _ => &[],
    }
}

/// 탭이 그릴 것. 바깥 프로그램은 함께 부른다.
pub fn state(ask: &Ask, alive: Alive) -> Value {
    let read = || -> Result<(Value, Value), String> { Ok((models::read(ask.run)?.unwrap_or_else(|| json!({})), ask.config()?)) };
    let (file, cfg) = match read() {
        Ok(v) => v,
        Err(e) => return json!({ "supported": true, "error": e }),
    };
    let on_agy = cfg.pointer("/runners/gemini/cli").and_then(Value::as_str) == Some("agy");
    let (claude, listed, known, agy) = std::thread::scope(|s| {
        let claude = s.spawn(|| ask.claude());
        let agy = on_agy.then(|| s.spawn(|| ask.agy()));
        let known = s.spawn(|| ask.pi_known());
        let listed = ask.pi(&cfg);
        (claude.join().unwrap_or_else(|_| off("확인하지 못함", "accounts")), listed, known.join().unwrap_or(None), agy.map(|a| a.join().unwrap_or_else(|_| off("확인하지 못함", "agents"))))
    });
    let (mut claude, mut agy) = (Some(claude), agy);
    let chosen = file.get("workers").is_some();
    let mut workers = current(&cfg);
    if !chosen {
        workers.shift_remove("opencode"); // 켜지 않은 동안은 이슈에 적은 때만 쓴다
    }
    let companies: Vec<Value> = NAMES
        .iter()
        .map(|(id, name, provider)| {
            let c = match *id {
                "claude" => claude.take(),
                "gemini" => agy.take(),
                _ => None,
            }
            .unwrap_or_else(|| ask.via_pi(&cfg, id, provider, &listed, &known));
            let mut models: Vec<Value> = c.models.iter().map(|(id, label)| json!({ "id": id, "label": label })).collect();
            // 고른 모델이 목록에서 사라져도 무엇을 쓰는지 보이게 한다
            if !models.is_empty() {
                for used in workers.get(*id).and_then(Value::as_object).into_iter().flatten().map(|(_, v)| v) {
                    if !models.iter().any(|m| m["id"] == *used) {
                        models.push(json!({ "id": used, "label": format!("{} (목록에 없음)", used.as_str().unwrap_or("")) }));
                    }
                }
            }
            let route = if *id == "gemini" { Some(if on_agy { "agy 구독" } else { "Pi + Gemini API 키" }) } else { None };
            json!({ "id": id, "name": name, "route": route, "upper": upper_roles(id), "why": c.why.as_ref().map(|w| &w.0), "tab": c.why.as_ref().map(|w| w.1), "models": models,
                "upperWhy": (*id == "gemini" && !on_agy).then_some(AGY_FIRST) })
        })
        .collect();
    json!({
        "supported": true, "busy": run_busy(ask.run, alive), "coordinator": file.get("coordinator"), "operator": file.get("operator"),
        "workers": workers, "chosen": chosen, "companies": companies,
    })
}

/// 고른 것을 적는다. pick: { coordinator, operator, workers } (null이면 기본값)
pub fn save(ask: &Ask, alive: Alive, pick: &Value) -> Result<(), String> {
    // 도는 워커는 이 파일이 바뀌면 보호하는 파일을 건드린 것으로 보고 멈춘다
    if run_busy(ask.run, alive) {
        return Err("이 실행 폴더에서 하달이 도는 중이라 모델을 바꾸지 않았습니다. 끝난 뒤 다시 저장하세요.".into());
    }
    let next = Value::Object(pick.as_object().ok_or("모델 선택의 모양이 올바르지 않습니다.")?.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect());
    models::check(&next).map_err(|e| format!("모델 선택이 올바르지 않습니다: {e}"))?;
    // 고장 난 파일은 새로 고른 것으로 덮어쓸 수 있어야 한다
    let cfg = if models::read(ask.run).is_ok() { ask.config()? } else { load_operator_config(&format!("{}/operator/operator.config.json", ask.harness), None)? };
    let used = current(&cfg);
    let mut refused = Vec::new();
    let mut listed: Listed = None;
    // 윗 역할은 대신할 회사가 없다: 아직 연결하지 않은 회사를 골라 두면 멈춘다
    for role in ["coordinator", "operator"] {
        let Some(id) = next.get(role).and_then(Value::as_str).filter(|id| models::via_agy(id)) else { continue };
        if models::role_model(ask.run, role).ok().flatten().as_deref() != Some(id) {
            if cfg.pointer("/runners/gemini/cli").and_then(Value::as_str) != Some("agy") {
                return Err(format!("{id}: {AGY_FIRST}"));
            }
            let agy = ask.agy();
            if let Some((why, _)) = agy.why {
                return Err(format!("{id}를 고를 수 없습니다: {why}"));
            }
            if !agy.models.iter().any(|(m, _)| m == id) {
                return Err(format!("이 계정의 agy에는 {id}가 없습니다."));
            }
        }
    }
    for role in ["coordinator", "operator"] {
        let Some((id, company)) = next.get(role).and_then(Value::as_str).and_then(|id| Some((id, models::pi_upper_company(id)?))) else { continue };
        if models::role_model(ask.run, role).ok().flatten().as_deref() == Some(id) {
            continue;
        }
        if role == "coordinator" {
            if let Some(why) = refusal(ask.run, ask.harness, id)? {
                return Err(why);
            }
        }
        if listed.is_none() {
            listed = Some(ask.pi(&cfg).ok_or("Pi(pi)를 찾지 못했습니다.")?);
        }
        if !listed.iter().flatten().any(|(p, _)| id.split('/').next() == Some(p.as_str())) {
            return Err(format!("{id}의 회사가 아직 연결되지 않아 고를 수 없습니다. 계정 탭에서 먼저 연결하세요."));
        }
        let r = ask.call("pi", &ask_args(id), &ask.secrets(&cfg, company), 60).ok_or("Pi(pi)를 찾지 못했습니다.")?;
        if !r.ok() && is_denied(&format!("{}\n{}", r.stdout, r.stderr)) {
            refused.push(id.to_string());
        }
    }
    for (company, slots) in next.get("workers").and_then(Value::as_object).into_iter().flatten() {
        let cli = cfg.pointer(&format!("/runners/{company}/cli")).and_then(Value::as_str).unwrap_or("pi");
        let before: Vec<&Value> = used.get(company).and_then(Value::as_object).into_iter().flatten().map(|(_, v)| v).collect();
        let mut fresh: Vec<&str> = slots.as_object().into_iter().flatten().filter(|(_, id)| !before.contains(id)).filter_map(|(_, id)| id.as_str()).collect();
        fresh.dedup();
        for id in fresh {
            if !models::fits(company, cli, id) {
                return Err(format!("{id}는 지금 부르는 방법으로는 쓸 수 없습니다. 설정을 다시 열어 고르세요."));
            }
            // 로그인이 있어도 그 모델을 쓸 권한은 없을 수 있다. 분명한 거절만 막는다(네트워크 오류로는 막지 않는다)
            if cli == "pi" {
                if listed.is_none() {
                    listed = Some(ask.pi(&cfg).ok_or("Pi(pi)를 찾지 못했습니다.")?);
                }
                // 아직 연결하지 않은 회사는 미리 골라 두는 것이라 물어볼 수 없다. 연결한 뒤에는 사전 점검이 본다
                if !listed.iter().flatten().any(|(p, _)| id.split('/').next() == Some(p.as_str())) {
                    continue;
                }
                let r = ask.call("pi", &ask_args(id), &ask.secrets(&cfg, company), 60).ok_or("Pi(pi)를 찾지 못했습니다.")?;
                if !r.ok() && is_denied(&format!("{}\n{}", r.stdout, r.stderr)) {
                    refused.push(id.to_string());
                }
            }
        }
    }
    if !refused.is_empty() {
        return Err(format!("이 계정으로 쓸 수 없는 모델입니다: {}. 저장하지 않았습니다.", refused.join(", ")));
    }
    let file = models::file_of(ask.run);
    if next.as_object().is_none_or(Map::is_empty) {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let tmp = format!("{file}.tmp");
    let text = serde_json::to_string_pretty(&next).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, format!("{text}\n")).and_then(|()| std::fs::rename(&tmp, &file)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{agy_calls_without_secrets, env_with_secrets, repo, Temp};
    use crate::port::models::MODELS_FILE;
    use std::sync::Mutex;

    const PI: &str = "provider   model   context\nmeta   muse-spark-1.3   1.0M\nmeta   muse-ember-1.0   1.0M\ngoogle   gemini-4-hydrogen   1M\ngoogle   gemini-4-neon   1M\n";

    const KNOWN: &str = "opencode-go   kimi-k3   1.0M\nopencode-go   glm-5.3   1M\ngoogle   gemini-2.5-computer-use-preview   128K\ngoogle   gemma-4-31b-it   262K\n";

    struct World {
        run: Temp,
        env: Env,
        calls: Mutex<Vec<String>>,
        logged_in: bool,
        listed: &'static str,
        /// 짧은 요청의 답
        answer: Out,
    }
    fn world() -> World {
        let run = Temp::new("app-models");
        let mut env = Env::new();
        for name in ["claude", "pi", "agy"] {
            run.write(&format!("bin/{name}.exe"), "");
            env.insert(format!("HARNESS_{}_BIN", name.to_uppercase()), run.path(&format!("bin/{name}.exe")));
        }
        env.insert("TEMP".into(), run.0.clone());
        World { run, env, calls: Mutex::default(), logged_in: true, listed: PI, answer: Out { status: Some(0), ..Default::default() } }
    }
    impl World {
        fn with<T>(&self, keys: &[(String, String)], then: impl FnOnce(&Ask) -> T) -> T {
            // 개발하는 PC의 .env(하네스 옆)에 든 키를 읽지 않게 설정만 베껴 쓴다
            self.run.write("kit/harness/operator/operator.config.json", &std::fs::read_to_string(format!("{}/harness/operator/operator.config.json", repo())).unwrap());
            let harness = self.run.path("kit/harness");
            let exec = |c: Call| {
                let line = c.args.join(" ");
                self.calls.lock().unwrap().push(line.clone());
                let out = |s: &str| Out { status: Some(0), stdout: s.into(), ..Default::default() };
                if line == "auth status" {
                    out(&format!("{{\"loggedIn\":{}}}", self.logged_in))
                } else if line == "--list-models" {
                    let all = c.env.iter().any(|(_, v)| v == ANY_KEY);
                    out(&if all { format!("{PI}{KNOWN}") } else { self.listed.to_string() })
                } else if line == "models" {
                    out("Fetching available models...\ngemini-4-neon-high\tGemini Neon (High)\ngemini-pro-orchestrator\tOrchestrator\nclaude-opus-5-5-low\tClaude Opus 5.5 (Low)\n")
                } else {
                    self.answer.clone()
                }
            };
            then(&Ask { run: &self.run.0, harness: &harness, env: &self.env, keys, exec: &exec })
        }
        fn state(&self) -> Value {
            self.with(&[("GEMINI_API_KEY".into(), "k".into())], |a| state(a, &|_| false))
        }
        fn save(&self, pick: Value) -> Result<(), String> {
            self.with(&[("GEMINI_API_KEY".into(), "k".into())], |a| save(a, &|_| false, &pick))
        }
    }
    fn company<'a>(s: &'a Value, id: &str) -> &'a Value {
        s["companies"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()
    }
    fn ids(c: &Value) -> Vec<&str> {
        c["models"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn companies_show_what_is_connected_and_why_not() {
        let w = world();
        let s = w.state();
        assert_eq!((&s["chosen"], &s["coordinator"], &s["operator"]), (&json!(false), &Value::Null, &Value::Null));
        assert_eq!(s["workers"]["claude"], json!({ "쉬움": "claude-haiku-5-5", "어려움": "claude-sonnet-5-5" }));
        assert!(s["workers"].get("opencode").is_none());
        // 목록의 이름은 모두 저장할 수 있는 모양이어야 한다
        let claude = ids(company(&s, "claude"));
        assert!(claude.contains(&"claude-opus-5-6") && claude.contains(&"claude-haiku-4-5"));
        assert!(claude.iter().all(|id| models::is_claude_id(id)), "{claude:?}");
        assert_eq!(ids(company(&s, "muse")), ["meta/muse-spark-1.3", "meta/muse-ember-1.0"]);
        let google = company(&s, "gemini");
        assert_eq!((&google["name"], ids(google)), (&json!("Antigravity"), vec!["google/gemini-4-hydrogen:medium", "google/gemini-4-neon"]));
        let open = company(&s, "opencode");
        // 연결하지 않은 회사도 목록은 보인다
        assert_eq!((&open["why"], &open["tab"], ids(open)), (&json!("API 키 없음"), &json!("accounts"), vec!["opencode-go/kimi-k3", "opencode-go/glm-5.3"]));
        let no_key = World { listed: "provider model\nmeta muse-spark-1.3\n", ..world() }.with(&[], |a| state(a, &|_| false));
        let google = company(&no_key, "gemini");
        assert_eq!((&google["tab"], ids(google)), (&json!("agents"), vec!["google/gemini-4-hydrogen:medium", "google/gemini-4-neon"]));
        assert!(google["why"].as_str().unwrap().contains("agy 구독"), "{google}");

        let out = World { logged_in: false, listed: "provider model\n", ..world() };
        let s = out.state();
        assert_eq!(company(&s, "claude")["why"], "로그인 안 됨");
        assert_eq!((&company(&s, "muse")["why"], ids(company(&s, "muse")).len()), (&json!("로그인 안 됨"), 2));
        assert_eq!(company(&s, "gemini")["why"], "모델 목록을 받지 못함");
        let mut gone = world();
        gone.env.insert("HARNESS_PI_BIN".into(), "C:/none/pi.exe".into());
        let s = gone.state();
        assert_eq!((&company(&s, "muse")["why"], ids(company(&s, "muse")).len()), (&json!("프로그램 없음"), 0));
    }

    #[test]
    fn agy_needs_its_check_before_its_models_are_offered() {
        let w = world();
        w.run.write("operator.local.json", r#"{"runners":{"gemini":{"cli":"agy"}}}"#);
        let s = w.state();
        assert_eq!((&company(&s, "gemini")["why"], &company(&s, "gemini")["tab"]), (&json!("agy 확인 필요"), &json!("agents")));
        let offered = ids(company(&s, "gemini"));
        assert!(offered.contains(&"gemini-4-neon-high") && offered.iter().all(|id| models::fits("gemini", "agy", id)), "{offered:?}");
        assert!(!w.calls.lock().unwrap().contains(&"models".to_string()), "확인하지 않은 agy를 불렀다");
        w.save(json!({ "workers": { "gemini": { "모두": "gemini-4-neon-high" } } })).unwrap();
    }

    #[test]
    fn agy_lists_its_models_without_seeing_the_keys() {
        let run = Temp::new("app-models-secrets");
        let env = env_with_secrets(&run);
        let keys = [("META_API_KEY".to_string(), "secret".to_string())];
        let ask = Ask { run: &run.0, harness: "", env: &env, keys: &keys, exec: &crate::app::services::run };
        assert_eq!(ask.agy().models, [("gemini-4-neon-high".to_string(), "Gemini Neon (High)".to_string())]);
        assert_eq!(agy_calls_without_secrets(&run), ["--version", "models"]);
    }

    #[test]
    fn a_choice_is_saved_and_read_back_by_the_harness() {
        let w = world();
        let pick = json!({ "coordinator": "claude-opus-5-6", "operator": null, "workers": { "claude": { "모두": "claude-sonnet-5-6" }, "muse": { "쉬움": "meta/muse-ember-1.0", "어려움": "meta/muse-spark-1.3" } } });
        w.save(pick.clone()).unwrap();
        assert_eq!(w.run.json(MODELS_FILE), json!({ "coordinator": "claude-opus-5-6", "workers": pick["workers"] }));
        let s = w.state();
        assert_eq!((&s["chosen"], &s["coordinator"], &s["workers"]), (&json!(true), &pick["coordinator"], &pick["workers"]));
        // 새로 고른 Pi 모델에만 물어본다
        let asked = |w: &World| w.calls.lock().unwrap().iter().filter(|c| c.contains("Reply with OK.")).count();
        assert_eq!(asked(&w), 1);
        w.save(pick).unwrap();
        assert_eq!(asked(&w), 1);
        // 모두 기본값이면 파일을 남기지 않는다
        w.save(json!({ "coordinator": null, "operator": null, "workers": null })).unwrap();
        assert!(!std::path::Path::new(&w.run.path(MODELS_FILE)).exists());
    }

    #[test]
    fn a_company_can_be_chosen_before_it_is_connected() {
        let mut w = world();
        // 부르면 거절당하는 상태여도, 연결 전에는 묻지 않으므로 저장된다
        w.answer = Out { status: Some(1), stderr: "Error (401): invalid_api_key".into(), ..Default::default() };
        let pick = json!({ "workers": { "opencode": { "모두": "opencode-go/kimi-k3" } } });
        w.save(pick.clone()).unwrap();
        assert_eq!(w.run.json(MODELS_FILE), pick);
        assert!(!w.calls.lock().unwrap().iter().any(|c| c.contains("Reply with OK.")));
        let s = w.state();
        assert_eq!((&s["workers"], &company(&s, "opencode")["why"]), (&pick["workers"], &json!("API 키 없음")));
    }

    #[test]
    fn the_operator_can_be_another_company_once_it_is_connected() {
        let w = world();
        let s = w.state();
        assert_eq!(["claude", "gemini", "muse", "opencode"].map(|c| company(&s, c)["upper"].clone()), [json!(["coordinator", "operator"]), json!(["coordinator", "operator"]), json!(["coordinator", "operator"]), json!(["coordinator", "operator"])]);
        w.save(json!({ "operator": "meta/muse-spark-1.3" })).unwrap();
        assert_eq!(w.run.json(MODELS_FILE), json!({ "operator": "meta/muse-spark-1.3" }));
        assert!(w.calls.lock().unwrap().iter().any(|c| c.contains("meta/muse-spark-1.3")), "쓸 수 있는 모델인지 물어본다");
        // 연결하지 않은 회사, 윗 역할에 열지 않은 회사, 코디네이터
        assert!(w.save(json!({ "operator": "opencode-go/kimi-k3" })).unwrap_err().contains("연결되지 않아"));
        assert!(w.save(json!({ "operator": "google/gemini-4-neon" })).unwrap_err().contains("올바르지 않습니다"));
        assert!(w.save(json!({ "coordinator": "google/gemini-4-neon" })).unwrap_err().contains("올바르지 않습니다"));
        // 공개 표시가 필요한 회사는 제한을 끈 뒤에만 코디네이터가 된다
        assert!(w.save(json!({ "coordinator": "meta/muse-spark-1.3" })).unwrap_err().contains("공개해도 되는 일"));
        assert_eq!(w.run.json(MODELS_FILE), json!({ "operator": "meta/muse-spark-1.3" }));
        w.run.write("operator.local.json", r#"{"runners":{"muse":{"publicOnly":false}}}"#);
        w.save(json!({ "coordinator": "meta/muse-spark-1.3" })).unwrap();
        assert_eq!(w.run.json(MODELS_FILE), json!({ "coordinator": "meta/muse-spark-1.3" }));
    }

    #[test]
    fn antigravity_takes_the_upper_roles_only_on_a_checked_agy() {
        let run = Temp::new("app-models-agy-upper");
        let env = env_with_secrets(&run);
        let harness = format!("{}/harness", crate::app::testing::repo());
        let ask = || Ask { run: &run.0, harness: &harness, env: &env, keys: &[], exec: &crate::app::services::run };
        let pick = |id: &str| save(&ask(), &|_| false, &json!({ "coordinator": id }));
        let gemini = || company(&state(&ask(), &|_| false), "gemini").clone();
        assert_eq!(gemini()["upperWhy"], json!(AGY_FIRST));
        assert!(pick("gemini-4-neon-high").unwrap_err().contains("에이전트 탭"));
        run.write("operator.local.json", r#"{"runners":{"gemini":{"cli":"agy"}}}"#);
        assert_eq!((&gemini()["upperWhy"], &gemini()["why"]), (&Value::Null, &Value::Null));
        assert!(pick("gemini-4-none").unwrap_err().contains("없습니다"));
        pick("gemini-4-neon-high").unwrap();
        assert_eq!(run.json(MODELS_FILE), json!({ "coordinator": "gemini-4-neon-high" }));
        run.write(crate::port::agy::VERIFIED_FILE, "{}");
        pick("gemini-4-neon-high").unwrap(); // 이미 고른 것을 다시 저장하는 것은 막지 않는다
        let operator = |id: &str| save(&ask(), &|_| false, &json!({ "operator": id }));
        assert!(operator("gemini-4-neon-high").unwrap_err().contains("확인"), "코디네이터로 고른 것이 오퍼레이터까지 열지 않는다");
        pick("opus").unwrap();
        assert!(pick("gemini-4-neon-high").unwrap_err().contains("확인"));
        run.write("operator.local.json", r#"{"runners":{"gemini":{"cli":"pi"}}}"#);
        let e = operator("gemini-4-neon-high").unwrap_err();
        assert!(e.contains("에이전트 탭"), "{e}");
    }

    #[test]
    fn a_refused_model_is_not_saved_but_a_bad_network_does_not_block() {
        let pick = json!({ "workers": { "muse": { "모두": "meta/muse-ember-1.0" } } });
        let mut w = world();
        w.answer = Out { status: Some(1), stderr: "Error (404): model_not_found".into(), ..Default::default() };
        let e = w.save(pick.clone()).unwrap_err();
        assert!(e.contains("meta/muse-ember-1.0"), "{e}");
        assert!(!std::path::Path::new(&w.run.path(MODELS_FILE)).exists());
        w.answer = Out { status: Some(1), stderr: "connect ETIMEDOUT".into(), ..Default::default() };
        w.save(pick).unwrap();
        assert!(w.save(json!({ "workers": {} })).is_err());
        assert!(w.save(json!({ "workers": { "gemini": { "모두": "gemini-4-neon-high" } } })).unwrap_err().contains("부르는 방법"));
    }

    #[test]
    fn nothing_is_saved_while_a_handoff_runs() {
        let w = world();
        w.run.write("handoffs/h1/session.json", r#"{"mode":"work","issues":[1],"pid":7,"pids":[7],"driverPid":7}"#);
        let e = w.with(&[], |a| save(a, &|p| p.as_i64() == Some(7), &json!({ "operator": "opus" }))).unwrap_err();
        assert!(e.contains("하달이 도는 중"), "{e}");
    }

    #[test]
    fn a_broken_file_is_shown_not_hidden() {
        let w = world();
        w.run.write(MODELS_FILE, "{");
        assert!(w.state()["error"].as_str().unwrap().contains(MODELS_FILE));
        // 고장 난 파일은 화면에서 다시 저장할 수 없으면 안 된다
        w.save(json!({ "operator": "opus" })).unwrap();
        assert_eq!(w.run.json(MODELS_FILE), json!({ "operator": "opus" }));
    }
}
