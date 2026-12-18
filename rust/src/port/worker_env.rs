//! operator/worker-env.mjs: 워커 같은 자식 프로세스에 넘기는 환경 변수(허용 목록만).
use crate::jsx::{js_str, js_trim};
use serde_json::{Map, Value};

pub const ENV_PASS: &[&str] = &[
    "PATH", "PATHEXT", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "TEMP", "TMP", "TMPDIR",
    "HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "HOMEDRIVE", "HOMEPATH", "USERNAME", "USER", "LOGNAME", "SHELL",
    "LANG", "LANGUAGE", "TERM", "TZ", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMW6432", "COMMONPROGRAMFILES", "PROGRAMDATA",
    "ALLUSERSPROFILE", "PUBLIC", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "PROCESSOR_IDENTIFIER", "OS", "COMPUTERNAME",
    "MSYSTEM", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR", "NODE_EXTRA_CA_CERTS", "SSL_CERT_FILE",
    "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_NOSYSTEM", "HARNESS_CLI_TRAP_LOG",
];
pub const ENV_PASS_PREFIX: [&str; 3] = ["LC_", "PI_", "GIT_CONFIG_"];

pub fn worker_env(base: &Map<String, Value>) -> Map<String, Value> {
    let extra: Vec<String> = match base.get("HARNESS_WORKER_PASS_ENV") {
        None | Some(Value::Null) => Vec::new(),
        v => js_str(v).split(',').map(|s| js_trim(s).to_uppercase()).filter(|s| !s.is_empty()).collect(),
    };
    base.iter()
        .filter(|(k, _)| {
            let up = k.to_uppercase();
            ENV_PASS.contains(&up.as_str())
                || ENV_PASS_PREFIX.iter().any(|p| up.starts_with(p))
                || extra.iter().any(|e| match e.strip_suffix('*') {
                    Some(prefix) => up.starts_with(prefix),
                    None => &up == e,
                })
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}
