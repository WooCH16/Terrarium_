//! operator/env-file.mjs: 비밀값 한 줄 읽기(환경 변수 → 실행 폴더 .env → 하네스 저장소 루트 .env). 값은 출력·기록에 남기지 않는다.
use super::exec::env_get;
use crate::jsx::{js_trim, posix_dirname};
use regex::Regex;
use std::collections::HashMap;
use std::fs;

fn fwd(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_string()
}

fn valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty() && b.len() <= 64 && b[0].is_ascii_uppercase() && b.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
}

fn from_file(file: &str, name: &str) -> Option<String> {
    let text = fs::read(file).ok().map(|b| String::from_utf8_lossy(&b).into_owned())?;
    // JS `.`은 줄 끝 문자를 뺀 모든 글자다.
    let re = Regex::new(&format!(r"^[ \t]*(?:export[ \t]+)?{name}[ \t]*=[ \t]*([^\n\r\x{{2028}}\x{{2029}}]*?)[ \t]*$")).expect("이름은 검증됨");
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some(m) = re.captures(line) else { continue };
        let raw = &m[1];
        let quoted = raw.len() >= 2 && ((raw.starts_with('"') && raw.ends_with('"')) || (raw.starts_with('\'') && raw.ends_with('\'')));
        let v = if quoted { &raw[1..raw.len() - 1] } else { raw };
        return (!v.is_empty()).then(|| v.to_string());
    }
    None
}

pub struct Secret {
    pub value: String,
    pub source: String,
}

pub fn read_secret(name: &str, env: &HashMap<String, String>, run: Option<&str>, harness_dir: Option<&str>) -> Result<Option<Secret>, String> {
    if !valid_name(name) {
        return Err(format!("비밀값 이름이 올바르지 않습니다: {name}"));
    }
    if let Some(v) = env_get(env, name).map(|v| js_trim(v)).filter(|v| !v.is_empty()) {
        return Ok(Some(Secret { value: v.to_string(), source: format!("환경 변수 {name}") }));
    }
    let mut files = Vec::new();
    if let Some(r) = run.filter(|r| !r.is_empty()) {
        files.push(format!("{}/.env", fwd(r)));
    }
    if let Some(h) = harness_dir.filter(|h| !h.is_empty()) {
        // win32 dirname: 드라이브 바로 아래면 "C:/"
        let d = posix_dirname(&fwd(h));
        let d = if d.len() == 2 && d.ends_with(':') { format!("{d}/") } else { d };
        files.push(format!("{d}/.env"));
    }
    Ok(files.into_iter().find_map(|f| from_file(&f, name).map(|value| Secret { value, source: f })))
}
