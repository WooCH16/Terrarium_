//! 옮긴 명령의 제품 실행 파일. `harness/bin/terrarium-harness.exe <명령> <인자…>`
//! 진입 파일(operator/<명령>.mjs)이 harness/native.mjs를 거쳐 부른다. 인자·출력·종료 코드는 원본과 같다.
use std::io::Write;
use terrarium_harness::port::background::{cli_entry, CliOptions, Entry, Io};
use terrarium_harness::port::exec::{block_handle_inheritance, Env};
use terrarium_harness::port::host::RealHost;
use terrarium_harness::port::{cmd, launch::fwd, remote};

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
    // 원격 오퍼레이터(docs/plans/plan-remote-operator.md): 설정이 꺼져 있으면 아래 명령들은 전과 똑같이 이 PC에서 돈다
    if name == "remote-agent" {
        std::process::exit(remote::agent::main(&argv, &env));
    }
    if name == "pi-coordinator" {
        std::process::exit(cmd::pi_coordinator::main(&argv, &env));
    }
    // agy로 도는 코디네이터(ADR 0025)와, agy가 부르는 훅·실행기·MCP·상태줄
    let agy_part: Option<fn(&[String]) -> i32> = match name.as_str() {
        cmd::agy_tools::GUARD => Some(cmd::agy_tools::guard_main),
        cmd::agy_tools::RUN => Some(cmd::agy_tools::run_main),
        cmd::agy_tools::MCP => Some(cmd::agy_tools::mcp_main),
        cmd::agy_tools::STATUS => Some(cmd::agy_tools::status_main),
        cmd::agy_tools::BROKEN => Some(cmd::agy_tools::broken_main),
        _ => None,
    };
    if let Some(part) = agy_part {
        std::process::exit(part(&argv));
    }
    if name == cmd::agy_coordinator::COMMAND {
        std::process::exit(cmd::agy_coordinator::main(&argv, &env));
    }
    if name == remote::server::COMMAND {
        std::process::exit(remote::server::main());
    }
    // 앱 없이 토큰을 잠가 둘 때(시험): remote-token <파일>, 값은 표준 입력
    if name == "remote-token" {
        let value = std::io::read_to_string(std::io::stdin()).unwrap_or_default();
        let saved = argv.first().ok_or("파일 경로가 필요합니다.".to_string()).and_then(|f| remote::secrets::save_token(f, &value));
        if let Err(e) = &saved {
            eprintln!("오류: {e}");
        }
        std::process::exit(if saved.is_ok() { 0 } else { 2 });
    }
    // 앱의 [연결 확인]·서버 확인과 같은 일, 그리고 손으로 띄우고 끄기: remote-check | server-check | server-on | server-off <설정 파일>. 결과는 JSON 한 줄
    if ["remote-check", "server-check", "server-on", "server-off"].contains(&name.as_str()) {
        let exe = std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).unwrap_or_default();
        let r = match remote::read_target(argv.first().map(String::as_str).unwrap_or_default()) {
            Ok(Some(t)) if name == "server-check" || name == "server-on" => {
                let mut seen = remote::server_look(&t, &exe, &env, name == "server-on");
                seen["ok"] = serde_json::json!(seen["state"] == "ok" || seen["state"] == "started");
                seen
            }
            Ok(Some(t)) if name == "server-off" => {
                let r = remote::server_off(&t, &exe, &env);
                serde_json::json!({ "ok": r.is_ok(), "error": r.err() })
            }
            Ok(Some(t)) => remote::check(&t, &exe, &env),
            Ok(None) => serde_json::json!({ "ok": false, "error": "원격 오퍼레이터가 켜져 있지 않습니다." }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
        println!("{r}");
        std::process::exit(if r["ok"] == true { 0 } else { 1 });
    }
    if name == remote::ATTACH {
        let exe = std::env::current_exe().map(|e| fwd(&e.to_string_lossy())).unwrap_or_default();
        let entry = Entry { exe, command: name.clone(), script: "run-operator.mjs".into() };
        let code = cli_entry(&entry, &argv, &env, CliOptions { record: None, detachable: false }, &mut |a, e, io| remote::attach_main(a, e, &mut RealHost(io)));
        std::process::exit(code.unwrap_or(1));
    }
    if name == "stop-operator" {
        if let Some(code) = remote::stop(&argv, &env, &mut RealHost(&mut Io::console())) {
            std::process::exit(code);
        }
    }
    if name == "wait-operator" {
        remote::revive(&argv, &env);
    }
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
            cli_entry(&entry, &argv, &env, CliOptions { record, detachable }, &mut |a, e, io| {
                if name == "run-operator" {
                    match remote::target_of(e) {
                        Ok(None) => {}
                        Ok(Some(t)) => return remote::dispatch_main(a, e, &mut RealHost(io), &t),
                        Err(m) => {
                            io.write(&format!("오류: {m}"));
                            return Ok(2);
                        }
                    }
                }
                run(a, e, &mut RealHost(io))
            })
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
