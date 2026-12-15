//! 시험용: 표준입력의 줄마다 guard의 realpath를 적용해 한 줄씩 낸다(scripts/parity/realpath-diff.mjs가 Node 판과 대조한다).
use std::io::{BufRead, Write};

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let _ = writeln!(out, "{}", terrarium_harness::guard::realpath(&line));
    }
}
