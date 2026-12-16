//! 자바스크립트의 동작을 그대로 옮긴 작은 도우미들.
//! 정책(policy.mjs)은 `String(x ?? '')`, `\s`, `posix.normalize`, `toLowerCase` 같은 자바스크립트 의미에 기대어 판정한다.
//! 같은 입력에 같은 판정을 내야 하므로 Rust의 비슷한 기능(`trim`, `\s`, `Path`)을 쓰지 않고 이 의미를 따로 구현한다.
use serde_json::Value;

/// 자바스크립트 `\s`와 `String.prototype.trim`이 공백으로 보는 글자(Rust의 White_Space와 다르다: U+FEFF 포함, U+0085 제외).
pub fn is_js_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
}

/// 정규식 안에 넣는 자바스크립트 `\s` 글자 집합(대괄호 안 내용).
pub const JS_WS_CLASS: &str = r"\t\n\x{0B}\x{0C}\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

/// String.prototype.trimEnd
pub fn js_trim_end(s: &str) -> &str {
    s.trim_end_matches(is_js_ws)
}

pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_ws)
}

pub fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object().and_then(|o| o.get(key))
}

pub fn get_path<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let mut cur = v;
    for k in keys {
        cur = get(cur, k)?;
    }
    Some(cur)
}

/// 자바스크립트의 숫자 → 문자열(정수는 정수로).
fn js_number(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let f = n.as_f64().unwrap_or(f64::NAN);
    // JS는 1e21 이상과 1e-7 미만을 지수 모양("1e+21", "1e-7")으로 쓴다.
    if f != 0.0 && (f.abs() >= 1e21 || f.abs() < 1e-6) {
        let s = format!("{f:e}");
        return if s.contains("e-") { s } else { s.replace('e', "e+") };
    }
    if f.fract() == 0.0 {
        format!("{}", f as i128)
    } else {
        format!("{f}")
    }
}

/// `String(v)`: 값이 없으면(undefined) "undefined", null이면 "null".
pub fn js_str(v: Option<&Value>) -> String {
    match v {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => js_number(n),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a.iter().map(|x| if x.is_null() { String::new() } else { js_str(Some(x)) }).collect::<Vec<_>>().join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

/// `String(v ?? '')`
pub fn str_or_empty(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        other => js_str(other),
    }
}

/// 자바스크립트 참/거짓.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(true),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `a || b`로 고른 값.
pub fn or_val<'a>(a: Option<&'a Value>, b: Option<&'a Value>) -> Option<&'a Value> {
    if truthy(a) { a } else { b }
}

pub fn eq_str(v: Option<&Value>, s: &str) -> bool {
    matches!(v, Some(Value::String(x)) if x == s)
}

/// UTF-16 코드 유닛 기준 `slice(0, n)`.
pub fn utf16_prefix(s: &str, n: usize) -> String {
    let u: Vec<u16> = s.encode_utf16().collect();
    String::from_utf16_lossy(&u[..u.len().min(n)])
}

/// `posix.normalize`(Node의 구현을 그대로).
pub fn posix_normalize(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let p: Vec<u16> = path.encode_utf16().collect();
    let is_abs = p[0] == b'/' as u16;
    let trailing = p[p.len() - 1] == b'/' as u16;
    let mut res = normalize_string(&p, !is_abs);
    if res.is_empty() {
        if is_abs {
            return "/".to_string();
        }
        return if trailing { "./".to_string() } else { ".".to_string() };
    }
    if trailing {
        res.push(b'/' as u16);
    }
    let out = if is_abs {
        let mut v = vec![b'/' as u16];
        v.extend(res);
        v
    } else {
        res
    };
    String::from_utf16_lossy(&out)
}

fn normalize_string(path: &[u16], allow_above_root: bool) -> Vec<u16> {
    let slash = b'/' as u16;
    let dot = b'.' as u16;
    let mut res: Vec<u16> = Vec::new();
    let mut last_segment_length: i64 = 0;
    let mut last_slash: i64 = -1;
    let mut dots: i64 = 0;
    let len = path.len() as i64;
    let mut i: i64 = 0;
    while i <= len {
        let code = if i < len { path[i as usize] } else { slash };
        if code == slash {
            if last_slash == i - 1 || dots == 1 {
                // 아무것도 하지 않는다
            } else if dots == 2 {
                let n = res.len();
                if n < 2 || last_segment_length != 2 || res[n - 1] != dot || res[n - 2] != dot {
                    if n > 2 {
                        match res.iter().rposition(|&c| c == slash) {
                            None => {
                                res.clear();
                                last_segment_length = 0;
                            }
                            Some(idx) => {
                                res.truncate(idx);
                                last_segment_length = res.len() as i64 - 1 - res.iter().rposition(|&c| c == slash).map(|x| x as i64).unwrap_or(-1);
                            }
                        }
                        last_slash = i;
                        dots = 0;
                        i += 1;
                        continue;
                    } else if n != 0 {
                        res.clear();
                        last_segment_length = 0;
                        last_slash = i;
                        dots = 0;
                        i += 1;
                        continue;
                    }
                }
                if allow_above_root {
                    if !res.is_empty() {
                        res.push(slash);
                    }
                    res.push(dot);
                    res.push(dot);
                    last_segment_length = 2;
                }
            } else {
                let seg = &path[(last_slash + 1) as usize..i as usize];
                if !res.is_empty() {
                    res.push(slash);
                }
                res.extend_from_slice(seg);
                last_segment_length = i - last_slash - 1;
            }
            last_slash = i;
            dots = 0;
        } else if code == dot && dots != -1 {
            dots += 1;
        } else {
            dots = -1;
        }
        i += 1;
    }
    res
}

/// `posix.dirname`
pub fn posix_dirname(path: &str) -> String {
    let p: Vec<u16> = path.encode_utf16().collect();
    if p.is_empty() {
        return ".".to_string();
    }
    let slash = b'/' as u16;
    let has_root = p[0] == slash;
    let mut end: i64 = -1;
    let mut matched_slash = true;
    let mut i = p.len() as i64 - 1;
    while i >= 1 {
        if p[i as usize] == slash {
            if !matched_slash {
                end = i;
                break;
            }
        } else {
            matched_slash = false;
        }
        i -= 1;
    }
    if end == -1 {
        return if has_root { "/".to_string() } else { ".".to_string() };
    }
    if has_root && end == 1 {
        return "//".to_string();
    }
    String::from_utf16_lossy(&p[..end as usize])
}

/// `posix.basename`(확장자 인자 없음)
pub fn posix_basename(path: &str) -> String {
    let p: Vec<u16> = path.encode_utf16().collect();
    let slash = b'/' as u16;
    let mut end = p.len();
    while end > 0 && p[end - 1] == slash {
        end -= 1;
    }
    let start = p[..end].iter().rposition(|&c| c == slash).map(|x| x + 1).unwrap_or(0);
    String::from_utf16_lossy(&p[start..end])
}

/// JS의 toFixed(2): 정확히 절반이면 올린다(Rust의 {:.2}는 짝수로 간다).
pub fn to_fixed2(v: f64) -> String {
    let exact = format!("{:.40}", v.abs());
    let dot = exact.find('.').expect("소수점");
    let mut digits: Vec<u8> = exact[..dot].bytes().chain(exact[dot + 1..dot + 3].bytes()).collect();
    if exact.as_bytes()[dot + 3] >= b'5' {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let text = String::from_utf8(digits).expect("숫자");
    let (whole, frac) = text.split_at(text.len() - 2);
    format!("{}{whole}.{frac}", if v < 0.0 { "-" } else { "" })
}

#[cfg(test)]
mod tests {
    #[test]
    fn to_fixed2_matches_javascript() {
        for (v, want) in [(0.125, "0.13"), (0.375, "0.38"), (0.005, "0.01"), (1.005, "1.00"), (0.995, "0.99"), (0.0, "0.00"), (1.0, "1.00"), (9.995, "9.99"), (0.7, "0.70")] {
            assert_eq!(super::to_fixed2(v), want, "{v}");
        }
    }

    use super::*;

    #[test]
    fn normalize_matches_node() {
        for (i, o) in [
            ("", "."), ("a/b/../c", "a/c"), ("/a/./b//c/", "/a/b/c/"), ("../a", "../a"), ("/..", "/"), ("a/..", "."),
            ("a/../..", ".."), ("c:/a/../../b", "b"), ("/../..", "/"), ("a//b", "a/b"), ("./", "./"), ("a/b/", "a/b/"),
            ("...", "..."), ("a/.../b", "a/.../b"), ("c:/x/y/../z", "c:/x/z"),
        ] {
            assert_eq!(posix_normalize(i), o, "normalize({i})");
        }
    }

    #[test]
    fn dirname_basename_match_node() {
        assert_eq!(posix_dirname("/a/b/c"), "/a/b");
        assert_eq!(posix_dirname("a"), ".");
        assert_eq!(posix_dirname("/a"), "/");
        assert_eq!(posix_dirname("c:/run/x.md"), "c:/run");
        assert_eq!(posix_basename("/a/b/c.md"), "c.md");
        assert_eq!(posix_basename("/a/b/"), "b");
        assert_eq!(posix_basename("/"), "");
    }

    #[test]
    fn js_whitespace_differs_from_rust() {
        assert!(is_js_ws('\u{FEFF}'));
        assert!(!is_js_ws('\u{85}'));
        assert_eq!(js_trim("\u{FEFF} a \u{85}"), "a \u{85}");
    }
}
