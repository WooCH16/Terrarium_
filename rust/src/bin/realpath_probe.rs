//! 시험용: 표준입력의 줄마다 guard의 realpath를 적용해 한 줄씩 낸다(scripts/parity/realpath-diff.mjs가 Node 판과 대조한다).
use std::io::{BufRead, Write};

fn main() {
    // 부르는 쪽의 출력 핸들이 자식을 거쳐 분리 실행에 넘어가지 않게 한다
    terrarium_harness::port::exec::block_handle_inheritance();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let _ = writeln!(out, "{}", terrarium_harness::guard::realpath(&line));
    }
}
