//! fn-replay의 3단계 갈래: runners, 출력 관찰기, jev, launch, background, model-exec.
use serde_json::{json, Value};
use std::collections::HashSet;
use terrarium_harness::jsx::{get, js_str, str_or_empty, truthy};
use terrarium_harness::port::cmd::preflight::{format_report, run_preflight, Deps, Options, Run};
use terrarium_harness::port::exec::Env;
use terrarium_harness::port::model_exec::Launch;
use terrarium_harness::port::{ask, background, jev, launch, merge, model_exec, observer, runners};

type Args<'a> = &'a [Option<Value>];

fn env_of(v: Option<&Value>) -> Env {
    v.and_then(Value::as_object).map(|o| o.iter().map(|(k, x)| (k.clone(), js_str(Some(x)))).collect()).unwrap_or_default()
}
fn full_env(over: Option<&Value>) -> Env {
    let mut env: Env = std::env::vars().collect();
    for (k, v) in env_of(over) {
        env.retain(|name, _| !name.eq_ignore_ascii_case(&k));
        env.insert(k, v);
    }
    env
}
fn outcome(r: Result<Value, String>) -> Value {
    match r {
        Ok(v) => json!({ "value": v }),
        Err(e) => json!({ "error": e }),
    }
}

struct Fake<'a> {
    f: &'a Value,
    env: Env,
}
impl Deps for Fake<'_> {
    fn env(&self) -> &Env {
        &self.env
    }
    fn exec(&self, bin: &str, args: &[String], _extra: &[(String, String)], _allowed_only: bool) -> Run {
        let mut key = vec![bin.to_string()];
        key.extend_from_slice(args);
        match self.f["exec"].get(json!(key).to_string()) {
            Some(r) => Run {
                status: r["status"].as_i64(),
                stdout: str_or_empty(r.get("stdout")),
                stderr: str_or_empty(r.get("stderr")),
                error: r.get("error").map(|e| js_str(Some(e))),
            },
            None => Run { status: Some(1), stderr: "모르는 호출".into(), ..Default::default() },
        }
    }
    fn launcher(&self, name: &str) -> Option<Launch> {
        let l = self.f["launchers"].get(name).filter(|l| !l.is_null())?;
        Some(Launch { bin: js_str(l.get("bin")), args: l["args"].as_array().into_iter().flatten().map(|x| js_str(Some(x))).collect() })
    }
    fn node_version(&self) -> String {
        js_str(self.f.get("nodeVersion"))
    }
    fn harness_dir(&self) -> String {
        String::new()
    }
    fn config(&self, _run: Option<&str>) -> Result<Value, String> {
        Ok(self.f["cfg"].clone())
    }
    fn jev_key_source(&self) -> Option<String> {
        self.f["jev"].get("source").map(|s| js_str(Some(s)))
    }
    fn secret(&self, name: &str) -> Option<String> {
        self.f["secrets"].get(name).map(|s| js_str(Some(s)))
    }
    fn agy_refusal(&self, _run: Option<&str>) -> Option<String> {
        self.f["agyRefusal"].as_str().map(str::to_string)
    }
    fn agy_usage(&self) -> Option<String> {
        self.f["agyUsage"].as_str().map(str::to_string)
    }
}
fn preflight_case(opts: &Value, f: &Value) -> Value {
    let text = |k: &str| opts.get(k).map(|v| js_str(Some(v)));
    let opts = Options { repo: text("repo"), target_repo: text("targetRepo"), run: text("run") };
    match run_preflight(&opts, &Fake { f, env: env_of(f.get("env")) }) {
        Ok(res) => json!({ "json": serde_json::to_string_pretty(&res).unwrap_or_default(), "text": format_report(&res) }),
        Err(e) => json!({ "error": e }),
    }
}

pub fn call(f: &str, a: Args) -> Option<Value> {
    let arg = |i: usize| a.get(i).and_then(|x| x.as_ref());
    let text = |i: usize| str_or_empty(arg(i));
    let opt = |i: usize| arg(i).filter(|v| !v.is_null()).map(|v| js_str(Some(v)));
    let null = Value::Null;
    Some(match f {
        "collectAllowed" => {
            let login = arg(1).and_then(|o| get(o, "reviewerLogin")).and_then(Value::as_str);
            Value::Array(merge::collect_allowed(arg(0).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]), login))
        }
        "rejectionOf" => json!(merge::rejection_of(arg(0).unwrap_or(&null), arg(1).and_then(|o| get(o, "reviewerLogin")).and_then(Value::as_str))),
        "excludeDependents" => {
            let blocked: Vec<u64> = arg(1).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).collect();
            Value::Array(merge::exclude_dependents(arg(0).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]), &blocked))
        }
        "orderAllowed" => {
            let (ordered, cyclic) = merge::order_allowed(arg(0).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]));
            json!({ "ordered": ordered, "cyclic": cyclic })
        }
        "classifyCommand" => json!(ask::classify_command(arg(0))),
        "addedDependencies" => json!(ask::added_dependencies(&text(0), opt(1).as_deref(), &text(2))),
        "permissionQuestion" => json!(ask::permission_question(&text(0))),
        "commandFound" => json!(ask::command_found(arg(0).unwrap_or(&null))),
        "dependencyFound" => json!(ask::dependency_found(&text(0), &arg(1).and_then(Value::as_array).into_iter().flatten().map(|x| js_str(Some(x))).collect::<Vec<_>>())),
        "allowed" | "refusal" | "toolText" => {
            let r = arg(if f == "refusal" { 1 } else { 0 }).unwrap_or(&null);
            let answer = match get(r, "answer").filter(|a| truthy(Some(a))) {
                Some(a) => ask::Answer::Text(js_str(Some(a))),
                None if truthy(get(r, "limit")) => ask::Answer::Limit,
                None => ask::Answer::None,
            };
            match f {
                "allowed" => json!(ask::allowed(&answer)),
                "refusal" => json!(ask::refusal(&text(0), &answer)),
                _ => json!(ask::tool_text(&answer, arg(1).and_then(Value::as_f64).unwrap_or(3.0))),
            }
        }
        "preflight" => preflight_case(arg(0).unwrap_or(&null), arg(1).unwrap_or(&null)),
        "publicOkOf" => json!(runners::public_ok_of(&text(0))),
        "difficultyOf" => json!(runners::difficulty_of(&text(0))),
        "resolveModel" => {
            let available: HashSet<String> = arg(2).and_then(Value::as_array).map(|l| l.iter().map(|x| js_str(Some(x))).collect()).unwrap_or_default();
            match runners::resolve_model(arg(0), arg(1).unwrap_or(&null), &|m| available.contains(m), truthy(arg(3)), &|_| None) {
                Ok(v) => json!({ "value": v }),
                Err(e) => json!({ "error": e.message(), "blocked": matches!(e, runners::RunnerError::Blocked(_)) }),
            }
        }
        "modelIdFor" => runners::model_id_for(arg(0).unwrap_or(&null), &text(1), opt(2).as_deref()).unwrap_or(Value::Null),
        "runnerCommand" => {
            let vars = arg(1).unwrap_or(&null);
            let v = |k: &str| get(vars, k).filter(|x| !x.is_null()).map(|x| js_str(Some(x)));
            outcome(
                runners::runner_command(&text(0), v("worktree").as_deref(), v("promptFile").as_deref(), v("logFile").as_deref(), v("difficulty").as_deref(), arg(2).unwrap_or(&null))
                    .map(|c| json!({ "bin": c.bin, "args": c.args, "modelId": c.model_id }))
                    .map_err(|e| e.message().to_string()),
            )
        }
        "observe" => {
            let mut o = observer::Observer::new(&text(0));
            for chunk in arg(1).and_then(Value::as_array).into_iter().flatten() {
                o.write(chunk.as_str().unwrap_or(""));
            }
            o.finish(opt(2).as_deref())
        }
        "modelMatches" => json!(observer::model_matches(&text(0), arg(1).and_then(Value::as_str))),
        "agyLogModel" => json!(observer::agy_log_model(&text(0))),
        "readNoul" => {
            let t = arg(1).unwrap_or(&null);
            let n = |v: Option<&Value>| v.and_then(Value::as_f64).unwrap_or(f64::NAN);
            json!(jev::read_noul(n(arg(0)), n(get(t, "yes")), n(get(t, "no"))))
        }
        "checkAnswers" => outcome(jev::check_answers(arg(0).unwrap_or(&null), arg(1).unwrap_or(&null)).map(|()| json!(true)).map_err(|e| e.message)),
        "askJev" => {
            let sleeps = std::cell::RefCell::new(Vec::new());
            let got = jev::ask_jev_with_retry(arg(0).unwrap_or(&null), opt(1).as_deref(), arg(2).unwrap_or(&null), arg(3).unwrap_or(&null), &|ms| sleeps.borrow_mut().push(ms), jev::RETRIES, &jev::https);
            let sleeps = sleeps.into_inner();
            match got {
                Ok((body, attempts)) => json!({ "value": body, "attempts": attempts, "sleeps": sleeps }),
                Err(e) => json!({ "error": e.message, "retryable": e.retryable, "sleeps": sleeps }),
            }
        }
        "sessionSettings" => outcome(launch::session_settings(arg(0).unwrap_or(&null), &env_of(arg(1)))),
        "claudeMdExcludes" => json!(launch::claude_md_excludes(&text(0), &text(1))),
        "sessionCwd" => outcome(launch::session_cwd(&text(0), &text(1), &env_of(arg(2))).map(Value::from)),
        "stripFrontmatter" => json!(launch::strip_frontmatter(&text(0))),
        "operatorModel" => json!(launch::operator_model(&env_of(arg(0)))),
        "waitMsOf" => {
            let ms = background::wait_ms_of(&env_of(arg(0)));
            if ms.fract() == 0.0 { json!(ms as i64) } else { json!(ms) }
        }
        "report" => {
            let r = arg(0).unwrap_or(&null);
            let list = |k: &str| get(r, k).and_then(Value::as_array).map(|l| l.iter().map(|x| js_str(Some(x))).collect::<Vec<_>>()).unwrap_or_default();
            let waited = if truthy(get(r, "done")) {
                background::Waited::Done { lines: list("lines"), err_lines: list("errLines"), code: get(r, "code").and_then(Value::as_i64).unwrap_or(0) as i32 }
            } else if truthy(get(r, "dead")) {
                background::Waited::Dead
            } else if let Some(asking) = get(r, "asking") {
                background::Waited::Asking(asking.clone())
            } else {
                background::Waited::Waiting
            };
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = background::report(waited, &text(1), &text(2), opt(3).as_deref(), &mut |l| out.push(l.to_string()), &mut |l| err.push(l.to_string()));
            json!({ "code": code, "out": out, "err": err })
        }
        "launcher" => model_exec::launcher(&text(0), &env_of(arg(1))).map(|l| json!({ "bin": l.bin, "args": l.args })).unwrap_or(Value::Null),
        "runCapture" => {
            let s = arg(0).unwrap_or(&null);
            let args: Vec<String> = get(s, "args").and_then(Value::as_array).map(|l| l.iter().map(|x| js_str(Some(x))).collect()).unwrap_or_default();
            let env = full_env(get(s, "env"));
            let mut obs = observer::Observer::new(&js_str(get(s, "cli")));
            let spec = model_exec::Capture {
                bin: &js_str(get(s, "bin")),
                args: &args,
                cwd: None,
                env: Some(&env),
                stdin: &str_or_empty(get(s, "stdin")),
                timeout_ms: get(s, "timeoutMs").and_then(Value::as_u64).unwrap_or(0),
            };
            let got = model_exec::run_capture(spec, &mut obs, None);
            json!({ "code": got.code, "stderr": got.stderr, "timedOut": got.timed_out, "spawnError": got.spawn_error.is_some(), "seen": obs.finish(None) })
        }
        "launchSession" => {
            let o = arg(0).unwrap_or(&null);
            let t = |k: &str| str_or_empty(get(o, k));
            let (mode, handoff, run, harness_dir, prompt) = (t("mode"), t("handoff"), t("run"), t("harnessDir"), t("prompt"));
            let issues: Vec<u64> = get(o, "issues").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
            let session = launch::Session {
                mode: &mode,
                handoff: &handoff,
                run: &run,
                harness_dir: &harness_dir,
                issue: get(o, "issue").and_then(Value::as_u64),
                issues: &issues,
                prompt: &prompt,
                timeout_ms: get(o, "timeoutMs").and_then(Value::as_u64).unwrap_or(0),
                base_handoff: None,
                driver_pid: std::process::id(),
            };
            outcome(launch::launch_session(&session, &full_env(arg(1))).map(|r| json!({ "code": r.code, "timedOut": r.timed_out, "stdout": r.stdout, "spawnError": r.spawn_error.is_some() })))
        }
        "cleanupOp" => {
            let o = arg(0).unwrap_or(&null);
            let t = |k: &str| str_or_empty(get(o, k));
            let (op, handoff, run, memo) = (t("op"), t("handoff"), t("run"), t("memo"));
            let proven: HashSet<u64> = get(o, "proven").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
            let git: launch::Git = &launch::default_git;
            outcome(match op.as_str() {
                "cleanupHandoff" => launch::cleanup_handoff(&handoff, &run, &memo, git).map(|()| Value::Null),
                "removeHandoffWorktrees" => launch::remove_handoff_worktrees(&handoff, &run, &memo, git).map(|v| json!(v)),
                "handoffHasWork" => launch::handoff_has_work(&handoff, &memo, git).map(Value::from),
                "handoffRunning" => Ok(json!(launch::handoff_running(&run, &handoff))),
                "readPruned" => launch::read_pruned(&run, &handoff).map(|v| json!(v)),
                _ => launch::prune_reflected_handoffs(&run, &memo, &proven, &|h| launch::handoff_running(&run, h), git),
            })
        }
        _ => return None,
    })
}
