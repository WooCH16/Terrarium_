# Harness, first version

[한국어](README.ko.md)

The coordinator harness that follows `docs/design/01-overview.md`, ADR 0001 (decisions 3, 4, 5), ADR 0002 (decisions A and B; how decision B runs the reviewer was replaced by ADR 0004), ADR 0003 (`docs/adr/0003-operator-harness.md`, restored text; design in `docs/design/operator.md`), and ADR 0004 (decisions A, B, C). The documents in this folder are the reference. The role documents and the linked design documents are in Korean.

## Layout

| File | What it does |
|---|---|
| `coordinator/AGENT.md` | Coordinator rules. Becomes the run folder's `CLAUDE.md` (design: `docs/design/coordinator.md`) |
| `advisor/AGENT.md` | Advisor definition. Becomes the run folder's `.claude/agents/advisor.md` (design: `docs/design/advisor.md`) |
| `worker/AGENT.md` | Worker rules. `run-worker.mjs` puts them at the very start of the worker's input (design: `docs/design/worker.md`) |
| `reviewer/AGENT.md` | Reviewer (Jev) rules and verdict questions. `run-reviewer` (`rust/src/port/cmd/run_reviewer.rs`) reads the question sections (design: `docs/design/reviewer.md`) |
| `advisor/AGENT.md` (installed as `.claude/agents/advisor.md`) | Subagents: one, the advisor. Under ADR 0004 decision B the reviewer is not a subagent but a separate run (`run-reviewer`), and the coordinator cannot call the reviewer as a subagent (a hook blocks it). The unused v1 reviewer definition (`reviewer.md`) was removed (owner decision 5-1). A worker is not a subagent either but a separate run started by `run-worker` |
| `operator/AGENT.md`, `operator/skills/operator-{work,research,reflect}/SKILL.md` | Rules of the operator session and the procedure for each mode (skills). The operator is not a subagent but an independent session started by `run-operator` or `run-research`. `rust/src/port/launch.rs` appends the skill body for the mode after AGENT.md. `operator-reflect` writes down what `run-reflect` does in code |
| `<role>/skills/<role>-<task>/SKILL.md` | The order of work for each role (skills). AGENT.md stays as the rule text; a skill lists the order and what to check, and points to AGENT.md sections as `규칙: "<title>"` (`test/skills.test.mjs` checks that the title exists). How a skill is delivered differs by role: `setup` installs coordinator skills into the run folder's `.claude/skills/` to be called with the Skill tool; advisor skills are installed in the same place and preloaded at start through the `skills:` field of the subagent definition (the advisor has no Skill tool). Operator and worker skills are appended to the instruction text (a worker may not be Claude Code). Reviewer skills document the order the code runs in and are not injected. A hook stops the coordinator from calling another role's skill |
| `operator/*.mjs` | Operator scripts (start, worker, reviewer, merge, apply, stop). Settings are in `operator/operator.config.json` |
| `operator/push-branch.mjs`, `operator/run-train.mjs`, `rust/src/port/github_flow.rs`, `github/workflows/*.yml` | PRs, CI, and the merge train (decision 8-32). After approval the coordinator uses `push-branch --branch <h<N>/issue-<number>\|integration/h<N>>` to push to the target repository and reads the PR and CI results from Actions; after the user approves, `run-train --handoffs h<N>,...` starts the train workflow. `setup --target-repo <owner/name> --add-workflows` adds the workflow templates to the target repository in one PR (it does not write to `main`). Without a target remote, the local flow (`run-reflect`) is used |
| `operator/run-reviewer.mjs` | Reviewer verdicts. The reviewer is Jev (TypeSafe System One, HTTP API) (ADR 0008). The coordinator uses `--issue <number>` for result reports; the advisor uses `--advice <run folder>/reviewer-inbox/<file> --advice-id <id>` for proposals. The script checks the format, hashes, and evidence files first, asks Jev about each completion criterion (Noul), and allows only when all are 0.7 or higher (rejects when unclear). Verdict comments (`## 리뷰어 판정: 허용`, `허용된 커밋:`) and advice run records (`advice-log.jsonl`, `handoffs/advice-<first 8 of the hash>.md`; exit code 7 after two rejections of the same id) keep the earlier format. Exit codes are listed at the top of the script (0 verdict, 2 input error or no key, 4 proposal changed, 5 posting or recording failed, 6 Jev call failed, 7 advice rejected twice) |
| `operator/route-issue.mjs`, `rust/src/port/jev.rs`, `rust/src/port/jev_review.rs` | Routing and Jev calls (ADR 0008). `route-issue.mjs --draft <name>` reads an issue draft in `.drafts/` and Jev picks the worker model and type (the descriptions of the options are in `jev.routing` in `operator.config.json`). The key is `TYPESAFE_API_KEY` (environment variable, or `.env` in the run folder or harness repository) |
| `rust/src/port/worker_slots.rs` | Concurrent-worker limit. `run-worker` takes a slot before starting; at the limit it waits (first come, first served) instead of failing. The limit is `auto` by default (starts at 2 or fewer, then uses the median per-worker memory and CPU learned from recent runs, 1 to 6) or a fixed 1 to 6 in the run folder's `worker-limit.json`. Slots are `worker-slots/`, learned costs `worker-resources.json` (both in the run folder, not tracked) |
| `operator/run-worker.mjs` | Runs a worker (ADR 0004 decision A). `runners` in `operator.config.json` sets the run path for each model value (`claude`, `gemini`, `muse`, `opencode`). By default claude runs on Claude Code (`claude -p`, account login; ADR 0015) and gemini and muse run through Pi (ADR 0009): gemini with `GEMINI_API_KEY` (environment variable or `.env`, `runners.gemini.secretEnv`), muse as plain Pi, and opencode as Pi with `OPENCODE_API_KEY` (an OpenCode Go API key, `runners.opencode.secretEnv`). By default Jev routing does not pick opencode and it is used only when an issue's worker model line names it; if you check opencode in the worker model settings, Jev can pick it (ADR 0017). The claude worker has the harness hooks, so its commands are limited to `node --test`, `npm test`, `npm run test`, `python -m unittest`, `python -m pytest` (a few options), and some git, and Claude Code's advisor tool is turned off. For Pi workers the extension (`worker/pi-ask.js`) calls the same guard on every tool call, and reads are limited to the work folder too (ADR 0016). There is no OS sandbox, so code run by tests is checked only by post-run checks, merge tests, and the Jev reviewer. An old key saved in Pi is used before `.env`, so to change a key, remove it with `pi auth logout <provider>`. A run folder can switch gemini to `agy` (ADR 0014): it runs with the hook (`worker/agy-guard.mjs`) and question server (`worker/agy-mcp.mjs`) in a fake home (`rust/src/port/agy.rs`) plus the `agy` sandbox, and only a version verified with `agy-verify.mjs` is used |
| `guard.mjs`, `rust/src/guard.rs`, `rust/src/policy.rs` | PreToolUse hooks. They apply an allow list to the coordinator (no `agent_type`) and protect secrets and harness files for every role. The advisor can only read, write inside `reviewer-inbox/`, and run one advice verdict command (ADR 0006). On error, they block |
| `preflight.mjs` | Preflight check. Checks the tools needed to install and run, worker models (at least one), and the Jev key. With `--target-repo` it reads the target repository's workflows and the Actions setting for creating PRs and warns about them (decision 8-32) |
| `setup.mjs` | Creates the run folder. If the designated repository is not `PRIVATE`, it writes nothing and ends with exit code 2. Without `--repo` it creates `<your login>/harness-issues-<target project name>` as private (the same folder reuses it; a different folder with the same name gets `-2`, decision 8-46). A repository named with `--repo` is created only with `--create-repo` (decision 8-28). Public repositories are not changed. `--advisor-stub` installs the advisor stand-in in place of the advisor. It also creates the reviewer-only folder `reviewer-inbox/` (also with `--refresh`) |
| `coordinator.config.json` | Numbers the coordinator uses (the starting values in section 8 of the overview) and the allowed worker model values (`claude`, `gemini`, `muse`, `opencode`). Values the operator uses are in `operator/operator.config.json` |
| `stubs/` | Test stand-ins: operator stand-in (`operator-stub.mjs`), advisor stand-in (`advisor-stub.md`, `proposals/`), example advisor list |
| `fixtures/memo/` | A small memo program for tests (it has no sort feature) |
| `e2e/verify.mjs` | Checks end-to-end results directly from GitHub issues, git, and tests |

## Preparation

```bash
node harness/preflight.mjs   # preflight check
# setup creates the designated repository as private: <your login>/harness-issues-<target project name>
node harness/setup.mjs --run C:/Users/<you>/terrarium-run [--project <target project git folder>]
# to choose the name yourself: --repo <owner/name> [--create-repo]
```

The preflight check (`preflight.mjs`) looks at Node 22 or later, git, `gh` installed and logged in, whether the designated repository is private, Claude Code (2.1.295 or later), the account for each model that runs through Pi (`pi auth check --model`), access to that model (it sends one short request, which costs a tiny amount), and the Jev key (`TYPESAFE_API_KEY`). It fails when no worker model is usable or the key is missing. The reviewer is Jev, so one worker model is enough (changes decision 9-3, ADR 0008). Two or more are better if you want another model as a fallback. For each failed item it says what to do. `--json` prints the same result as JSON. It does not check whether the CLI accounts are logged in. With `--run <run folder>`, however, it uses that folder's `operator.local.json`, and for gemini on `agy` it checks the verified version and the login (`agy usage`). Verify with `node harness/agy-verify.mjs --run <run folder>` (calls `agy` twice; when `agy` is not signed in it says so instead).

To choose a target project, add `--project <git folder>` (it needs a `main` branch). The repository is cloned into `<folder name>/` inside the run folder and the link to the original (origin) is cut, so the harness never writes to the original repository. Take the results from the clone's `main`. Without it, the test memo program (`fixtures/memo`) is used. The record document is `issues/records/<folder name>.md`.

Keep the run folder **outside** Terrarium. Settings (`claudeMdExcludes`) also exclude `CLAUDE.md` files from parent folders, but inside the harness repository they easily mix with harness documents. When only the role documents changed, add `--refresh` to rewrite just `CLAUDE.md`, the agents, and the settings.

## Running

```bash
cd C:/Users/<you>/terrarium-run
claude --setting-sources project,local --allowedTools "Bash Write Edit Read Glob Grep Agent TodoWrite Skill CronCreate CronList CronDelete"
```

- `--setting-sources project,local`: turns off plugins and hooks from your user-wide settings. The global `~/.claude/CLAUDE.md`, `~/.claude/rules/`, and `CLAUDE.md` files in parents of the run folder are excluded by the `claudeMdExcludes` that `setup` writes into the run folder settings (operator and worker sessions too). A managed policy `CLAUDE.md` deployed by an organisation cannot be excluded.
- On the first run Claude Code asks whether you trust this folder. **You must accept.** Commands in the settings, including the permission hook (`guard.mjs`), run only in a trusted folder. It asks once per folder.
- `--allowedTools`: the allow list in the settings file is ignored until you accept trust, so it is passed on the command line. The hooks enforce what is forbidden.
- Follow progress in the issue list of the designated repository on GitHub. Hook decisions are logged in `<run folder>/guard.log`.
- By default only content marked `공개 가능: 예` (publishable: yes) is passed to Muse. (The limit comes from the Contributor tier first used, whose inputs may train models; the default is now the standard `muse-spark-1.3`, and the limit stays.) If private content may be passed too, create `operator.local.json` in the run folder yourself: `{ "runners": { "muse": { "publicOnly": false } } }`. This file is not in git, and no harness role can write it (ADR 0007).

## Tests

```bash
node scripts/test.mjs --fast                             # fast tests (under a minute)
node scripts/test.mjs --slow                             # slow integration tests (many git repositories and child processes, several minutes)
node scripts/test.mjs                                    # everything
node harness/e2e/jev-probe.mjs                           # real Jev API test (needs a key, costs money)
node harness/e2e/verify.mjs --run <run folder> --since <start time ISO> [--test-cmd "<target project test command>"] [--example memo]   # check an end-to-end run (general checks; --example memo adds the memo sorting checks)
```

`scripts/test.mjs` limits concurrency to 2 (more causes `uv_spawn` errors on Windows) and sets the defaults of `HARNESS_PI_BIN`, `HARNESS_AGY_BIN`, and `HARNESS_CLAUDE_BIN` to traps so real model CLIs are never called. A test that tries to call a real one without providing a fake fails. Add a new test file that takes more than 10 seconds to the `SLOW` list in the script.

## Platforms

Process cleanup (`taskkill`, the PowerShell cleanup after merge tests) and some sinks (`NUL`, `\.\NUL`) were built for Windows first. Other platforms are untested.
