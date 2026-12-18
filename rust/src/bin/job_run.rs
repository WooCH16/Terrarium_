//! 감독자: 명령 하나를 Job 개체 안에서 실행한다. 명령이 끝나거나 부모(하네스)가 죽으면 그 명령이 남긴 손자 프로세스까지 모두 끝낸다.
//!   job-run [--parent <pid>] -- <실행 파일> [인자...]
//! 표준입출력은 그대로 물려주고, 종료 코드는 명령의 것을 그대로 낸다(없으면 1). 알려진 한계 8번("오퍼레이터가 끝나도 분리된 워커가 남는다")용이다.
use std::process::Command;
use terrarium_harness::job::{process_alive, Job};

fn main() {
    // 부르는 쪽의 출력 핸들이 자식을 거쳐 분리 실행에 넘어가지 않게 한다
    terrarium_harness::port::exec::block_handle_inheritance();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut parent: Option<u32> = None;
    let mut i = 0;
    while i < args.len() && args[i] != "--" {
        if args[i] == "--parent" {
            parent = args.get(i + 1).and_then(|p| p.parse().ok());
            i += 1;
        }
        i += 1;
    }
    let Some(prog) = args.get(i + 1) else {
        eprintln!("쓰임: job-run [--parent <pid>] -- <실행 파일> [인자...]");
        std::process::exit(2);
    };
    let job = match Job::new() {
        Ok(j) => j,
        Err(e) => {
            eprintln!("job-run: {e}");
            std::process::exit(1);
        }
    };
    let mut child = match Command::new(prog).args(&args[i + 2..]).spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("job-run: 시작할 수 없다: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = job.assign(&child) {
        // Job에 못 넣으면 감독이 안 되므로 명령을 끝내고 실패로 낸다(조용히 감독 없이 돌지 않는다).
        let _ = child.kill();
        eprintln!("job-run: {e}");
        std::process::exit(1);
    }
    let code = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.code().unwrap_or(1),
            Ok(None) => {}
            Err(_) => break 1,
        }
        if let Some(p) = parent {
            if !process_alive(p) {
                job.terminate();
                std::process::exit(1);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    job.terminate();
    std::process::exit(code);
}
