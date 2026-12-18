//! 옮긴 명령의 제품 실행 파일. `harness/bin/terrarium-harness.exe <명령> <인자…>`
//! 진입 파일(operator/<명령>.mjs)이 harness/native.mjs를 거쳐 부른다. 인자·출력·종료 코드는 원본과 같다.
use std::io::Write;
use terrarium_harness::port::background::{cli_entry, CliOptions, Entry, Io};
use terrarium_harness::port::exec::{block_handle_inheritance, Env};
use terrarium_harness::port::host::RealHost;
use terrarium_harness::port::{cmd, launch::fwd};

fn main() {
    block_handle_inheritance();
    let mut args = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned());
    let name = args.next().unwrap_or_default();
    let argv: Vec<String> = args.collect();
    // 안전장치 훅: harness/guard.mjs가 판정을 넘긴다. 종료 코드가 판정이라 아래의 명령 처리(분리 실행·종료 코드 1)를 거치지 않는다.
    if name == "guard" {
        terrarium_harness::guard::main_with(argv);
    }
    let env: Env = std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    let Some((run, _)) = cmd::find(&name).filter(|_| !name.starts_with("local-")) else {
        eprintln!("오류: 모르는 명령입니다: {name}");
        std::process::exit(2);
    };
    // 분리 실행(cliEntry)을 거치는 명령: (last-wait 기록 이름, --detach를 받는가)
    let detached = match name.as_str() {
        "run-worker" => Some((None, true)),
        "run-operator" => Some((Some("last-wait"), false)),
        "run-research" => Some((Some("last-wait-research"), false)),
        "push-branch" => Some((Some("last-wait-push"), false)),
        "run-train" => Some((Some("last-wait-train"), false)),
        _ => None,
    };
    let result = match detached {
        Some((record, detachable)) => std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| {
            // script는 원본처럼 진입 파일의 이름만 적는다(last-wait)
            let entry = Entry { exe: fwd(&exe.to_string_lossy()), command: name.clone(), script: format!("{name}.mjs") };
            cli_entry(&entry, &argv, &env, CliOptions { record, detachable }, &mut |a, e, io| run(a, e, &mut RealHost(io)))
        }),
        None => run(&argv, &env, &mut RealHost(&mut Io::console())),
    };
    let code = result.unwrap_or_else(|e| {
        eprintln!("{e}");
        1
    });
    let _ = std::io::stdout().flush();
    std::process::exit(code);
}
