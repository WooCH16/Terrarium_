//! 원격 하달에 넘길 토큰. 값은 SSH 표준 입력으로만 나가고 출력·기록·오류 문장에 넣지 않는다.
use crate::jsx::{js_str, js_trim};
use crate::port::env_file::read_secret;
use crate::port::exec::{env_get, exec_file, script_aware, Env, Opts};
use crate::port::model_exec::launcher;
use serde_json::{json, Map, Value};
use std::time::Duration;

pub const CLAUDE_TOKEN: &str = "CLAUDE_CODE_OAUTH_TOKEN";
/// 같은 토큰을 claude 워커까지 나르는 이름. Claude Code는 자기가 띄우는 명령의 환경에서 CLAUDE_TOKEN을 지워,
/// 오퍼레이터 세션이 부르는 run-worker에는 원래 이름으로 오지 않는다.
pub const CLAUDE_WORKER_TOKEN: &str = "TERRARIUM_CLAUDE_WORKER_TOKEN";

/// run-worker가 받은 환경에서 나르던 이름을 원래 이름으로 돌려놓는다. 원래 이름이 있으면 그것을 쓴다.
pub fn restore_claude_token(env: &mut Env) {
    if let Some(v) = env.remove(CLAUDE_WORKER_TOKEN) {
        env.entry(CLAUDE_TOKEN.into()).or_insert(v);
    }
}
pub const META_KEY: &str = "META_API_KEY";
/// 하달의 상한(8시간)보다 길게 남은 키만 넘긴다
const META_MIN_EXPIRY: &str = "9h";

#[repr(C)]
struct Blob {
    len: u32,
    data: *mut u8,
}
#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(input: *const Blob, name: *const u16, entropy: *const Blob, reserved: *mut u8, prompt: *mut u8, flags: u32, output: *mut Blob) -> i32;
    fn CryptUnprotectData(input: *const Blob, name: *mut *mut u16, entropy: *const Blob, reserved: *mut u8, prompt: *mut u8, flags: u32, output: *mut Blob) -> i32;
}
extern "system" {
    fn LocalFree(memory: *mut u8) -> *mut u8;
}

/// 이 Windows 사용자만 풀 수 있게 잠그거나(protect) 푼다.
fn dpapi(bytes: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    let input = Blob { len: bytes.len() as u32, data: bytes.as_ptr() as *mut u8 };
    let mut output = Blob { len: 0, data: std::ptr::null_mut() };
    let null = std::ptr::null_mut::<u8>();
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, std::ptr::null(), std::ptr::null(), null, null, 1, &mut output)
        } else {
            CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), null, null, 1, &mut output)
        };
        if ok == 0 || output.data.is_null() {
            return Err("Windows 암호화 저장소를 쓸 수 없습니다.".into());
        }
        let out = std::slice::from_raw_parts(output.data, output.len as usize).to_vec();
        LocalFree(output.data);
        Ok(out)
    }
}

/// 빈 값이면 지운다. 터미널에서 줄이 나뉘어 복사된 토큰은 이어 붙인다.
pub fn save_token(file: &str, value: &str) -> Result<(), String> {
    let token: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    if token.is_empty() {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    if token.len() > 1024 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Claude 토큰 모양이 올바르지 않습니다. claude setup-token이 낸 값만 넣으세요.".into());
    }
    let sealed = dpapi(token.as_bytes(), true)?;
    if let Some(dir) = std::path::Path::new(file).parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = format!("{file}.tmp");
    std::fs::write(&tmp, sealed).and_then(|()| std::fs::rename(&tmp, file)).map_err(|e| e.to_string())
}
pub fn load_token(file: &str) -> Option<String> {
    String::from_utf8(dpapi(&std::fs::read(file).ok()?, false).ok()?).ok()
}

/// 바깥 명령이 낸 한 줄. 실패해도 그 명령의 출력은 옮기지 않는다(토큰이 섞일 수 있다).
fn one_value(bin: String, mut pre: Vec<String>, args: &[&str], env: &Env) -> Option<String> {
    pre.extend(args.iter().map(|a| a.to_string()));
    let out = exec_file(&bin, &pre, Opts { env: Some(env), timeout: Some(Duration::from_secs(60)), ..Default::default() }).ok()?;
    let v = js_trim(&out).to_string();
    (!v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic())).then_some(v)
}

fn without(env: &Env, name: &str) -> Env {
    env.iter().filter(|(k, _)| !k.eq_ignore_ascii_case(name)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// 원격에 둘 설정 사본: 모델마다 자기 토큰만 받게 secretEnv를 적는다.
pub fn remote_config(mut config: Value) -> Value {
    for (model, name) in [("claude", CLAUDE_TOKEN), ("muse", META_KEY)] {
        let Some(r) = config.pointer_mut(&format!("/runners/{model}")).and_then(Value::as_object_mut) else { continue };
        let mut names = r.get("secretEnv").and_then(Value::as_array).cloned().unwrap_or_default();
        if !names.contains(&json!(name)) {
            names.push(json!(name));
        }
        r.insert("secretEnv".into(), Value::Array(names));
    }
    config
}

/// 넘길 토큰과, 없어서 쓰지 못할 모델의 안내. Claude 토큰은 오퍼레이터(operator_is_claude)나 워커가 Claude일 때만 있어야 한다.
pub fn gather(config: &Value, operator_is_claude: bool, token_file: &str, run: &str, harness_dir: &str, env: &Env) -> Result<(Map<String, Value>, Vec<String>), String> {
    let mut out = Map::new();
    let mut notes = Vec::new();
    let allowed: Vec<String> = config.get("allowedModels").and_then(Value::as_array).into_iter().flatten().map(|m| js_str(Some(m))).collect();
    match load_token(token_file) {
        Some(claude) => {
            out.insert(CLAUDE_TOKEN.into(), json!(claude));
        }
        None if operator_is_claude || allowed.iter().any(|m| m == "claude") => return Err("원격 오퍼레이터용 Claude 토큰이 없습니다. 터미널에서 claude setup-token을 실행하고, 나온 값을 앱 [설정]의 오퍼레이터 컴퓨터 탭에 넣으세요.".into()),
        None => {}
    }
    // 가짜 gh(시험)는 JS 파일일 수 있다
    let (gh, pre) = env_get(env, "HARNESS_GH_BIN").filter(|b| !b.is_empty()).map(|b| script_aware(b)).unwrap_or_else(|| ("gh".into(), Vec::new()));
    let token = one_value(gh, pre, &["auth", "token"], env).ok_or("GitHub 토큰을 읽지 못했습니다. 이 PC에서 gh auth login을 확인하세요.")?;
    out.insert("GH_TOKEN".into(), json!(token));

    for model in &allowed {
        let names = config.pointer(&format!("/runners/{model}/secretEnv")).and_then(Value::as_array).cloned().unwrap_or_default();
        for name in names.iter().map(|n| js_str(Some(n))).filter(|n| n != CLAUDE_TOKEN) {
            // muse는 구독 로그인이 내는 약 하루짜리 키만 보낸다. 이 PC의 환경 변수에 있는 오래 가는 META_API_KEY는 보내지 않는다
            let found = if name == META_KEY {
                let own = without(env, META_KEY);
                let l = env_get(env, "HARNESS_PI_BIN").filter(|b| !b.is_empty()).map(|b| script_aware(b)).or_else(|| launcher("pi", env).map(|l| (l.bin, l.args)));
                l.and_then(|(bin, pre)| one_value(bin, pre, &["auth", "print-bearer-token", "--provider", "meta", "--min-expiry", META_MIN_EXPIRY], &own))
            } else {
                read_secret(&name, env, Some(run), Some(harness_dir))?.map(|s| s.value)
            };
            match found {
                Some(v) => {
                    out.insert(name, json!(v));
                }
                None if name == META_KEY => notes.push(format!("{model}: 구독 로그인의 임시 키를 받지 못함(이 PC에서 pi auth login meta)")),
                None => notes.push(format!("{model}: {name} 없음")),
            }
        }
    }
    Ok((out, notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_sealed_on_disk_and_removed_when_empty() {
        let dir = std::env::temp_dir().join(format!("terrarium-token-{}", std::process::id()));
        let file = dir.join("t.bin").to_string_lossy().into_owned();
        save_token(&file, " fake-token-\r\n  part2 ").unwrap();
        assert!(!String::from_utf8_lossy(&std::fs::read(&file).unwrap()).contains("fake-token"));
        assert_eq!(load_token(&file).as_deref(), Some("fake-token-part2"));
        assert!(save_token(&file, "한글").is_err());
        save_token(&file, "").unwrap();
        assert_eq!(load_token(&file), None);
        save_token(&file, "").unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_remote_config_scopes_each_token_to_its_model() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../harness/operator/operator.config.json")).unwrap();
        let c = remote_config(serde_json::from_str(&text).unwrap());
        let names = |m: &str| c["runners"][m]["secretEnv"].clone();
        assert_eq!((names("claude"), names("muse")), (json!([CLAUDE_TOKEN]), json!([META_KEY])));
        assert_eq!((names("gemini"), names("opencode")), (json!(["GEMINI_API_KEY"]), json!(["OPENCODE_API_KEY"])));
        assert_eq!(remote_config(c.clone()), c);
    }
}
