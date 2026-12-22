//! 이 PC와 원격 에이전트가 주고받는 말. 줄마다 base64라 원격 기본 셸이나 줄바꿈 변환의 영향을 받지 않는다.
//! `@<머리 JSON>` 한 줄 뒤에 `+<본문 조각>`이 머리의 `chunks`만큼 온다. 셸이 앞에 찍는 다른 줄은 건너뛴다.
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

const CHUNK: usize = 1024 * 1024;
const MAX_LINE: u64 = 4 * 1024 * 1024;
const MAX_CHUNKS: u64 = 2048;

#[derive(Debug)]
pub struct Msg {
    pub head: Value,
    pub body: Vec<u8>,
}

pub fn send(w: &mut dyn Write, head: &Value, body: &[u8]) -> Result<(), String> {
    let mut head = head.clone();
    head["chunks"] = json!(body.chunks(CHUNK).count());
    let fail = |e: std::io::Error| e.to_string();
    writeln!(w, "@{}", B64.encode(head.to_string())).map_err(fail)?;
    for c in body.chunks(CHUNK) {
        writeln!(w, "+{}", B64.encode(c)).map_err(fail)?;
    }
    w.flush().map_err(fail)
}

/// 다음 줄. 끝이면 None. touched는 바이트가 올 때마다 불린다(멈춤 판정용).
fn line(r: &mut dyn BufRead, touched: &dyn Fn()) -> Result<Option<Vec<u8>>, String> {
    let mut out = Vec::new();
    loop {
        let buf = r.fill_buf().map_err(|e| e.to_string())?;
        if buf.is_empty() {
            return Ok((!out.is_empty()).then_some(out));
        }
        touched();
        let end = buf.iter().position(|b| *b == b'\n');
        let take = end.map_or(buf.len(), |i| i + 1);
        out.extend_from_slice(&buf[..take]);
        r.consume(take);
        if out.len() as u64 > MAX_LINE {
            return Err("받은 줄이 너무 깁니다".into());
        }
        if end.is_some() {
            return Ok(Some(out));
        }
    }
}
fn decode(line: &[u8]) -> Result<Vec<u8>, String> {
    B64.decode(line[1..].trim_ascii()).map_err(|_| "받은 줄의 모양이 올바르지 않습니다".to_string())
}

/// 말 하나. 통로가 닫혔으면 None.
pub fn recv(r: &mut dyn BufRead, touched: &dyn Fn()) -> Result<Option<Msg>, String> {
    let head = loop {
        match line(r, touched)? {
            None => return Ok(None),
            Some(l) if l.first() == Some(&b'@') => break serde_json::from_slice::<Value>(&decode(&l)?).map_err(|_| "받은 머리가 JSON이 아닙니다".to_string())?,
            Some(_) => {}
        }
    };
    let chunks = head.get("chunks").and_then(Value::as_u64).unwrap_or(0);
    if chunks > MAX_CHUNKS {
        return Err("받은 본문이 너무 큽니다".into());
    }
    let mut body = Vec::new();
    for _ in 0..chunks {
        match line(r, touched)? {
            Some(l) if l.first() == Some(&b'+') => body.extend(decode(&l)?),
            _ => return Err("받은 본문이 중간에 끊겼습니다".into()),
        }
    }
    Ok(Some(Msg { head, body }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_skips_shell_noise_and_keeps_bytes() {
        let body: Vec<u8> = (0..CHUNK * 2 + 7).map(|i| (i % 251) as u8).collect();
        let mut wire = b"Microsoft Windows\r\n\r\n".to_vec();
        send(&mut wire, &json!({ "op": "한글" }), &body).unwrap();
        send(&mut wire, &json!({ "op": "b" }), &[]).unwrap();
        // 원격 셸이 줄바꿈을 CRLF로 바꿔도 읽는다
        let crlf: Vec<u8> = wire.iter().flat_map(|b| if *b == b'\n' { vec![b'\r', b'\n'] } else { vec![*b] }).collect();
        for w in [wire, crlf] {
            let mut r = std::io::Cursor::new(w);
            let m = recv(&mut r, &|| {}).unwrap().unwrap();
            assert_eq!(m.head["op"], "한글");
            assert!(m.body == body);
            assert_eq!(recv(&mut r, &|| {}).unwrap().unwrap().head["op"], "b");
            assert!(recv(&mut r, &|| {}).unwrap().is_none());
        }
    }

    #[test]
    fn a_cut_body_is_an_error() {
        let mut wire = Vec::new();
        send(&mut wire, &json!({}), &[1, 2, 3]).unwrap();
        let cut = wire.iter().position(|b| *b == b'\n').unwrap() + 1;
        assert!(recv(&mut std::io::Cursor::new(&wire[..cut]), &|| {}).is_err());
    }
}
