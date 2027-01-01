https://github.com/user-attachments/assets/51b5a980-d97b-46d3-b984-6d4dc0a4acc1

<p align="center"><img src="app/tower/icon.png" width="160" alt="Terrarium icon"></p>

# Terrarium

[한국어](README.ko.md)

Terrarium is a personal harness that splits work across layered Claude Code agents. You talk to one agent only: the coordinator.

| Role | What it does | Runs as |
|---|---|---|
| Coordinator | Talks with you, clarifies the request, splits work into GitHub issues, hands them off, checks results against the completion criteria, and reports back | A Claude Code session (the run folder's `CLAUDE.md`) |
| Advisor | Reads the target project and writes a proposal for how to split the work. Advises only | A subagent of the coordinator |
| Operator | Takes issues, hands them to workers, merges results, writes the result report | A separate Claude Code session |
| Worker | Does the actual change, one git worktree per task | Claude Code for claude; Pi for gemini and muse. Gemini can [optionally use `agy`](#3-optional-run-the-gemini-worker-on-your-subscription-agy) |
| Reviewer | Allows or rejects proposals and result reports. Also routes each issue to a worker model, type, and difficulty | Jev (TypeSafe System One API). Jev judges; the scripts decide |

Results flow upward: operator report → reviewer verdict → coordinator check against the criteria → report to you. The target project's `main` changes only after you decide to apply the results. If the target project has a GitHub remote and the harness workflows, its GitHub Actions run the issue PRs, handoff PRs, CI, and the merge train (the harness only pushes branches and reads the results, and starts the train only after you approve); without a remote the harness keeps the local flow (`run-reflect`) (decision 8-32, [docs/adr/workflow.md](docs/adr/workflow.md), Korean). See [docs/design/00-definition.md](docs/design/00-definition.md) (Korean) for the full definition.

## Scope (v0)

- **The protocol is Korean.** Role documents, issue templates, and verdict comments are in Korean, and the scripts parse that text (`rust/src/port/protocol.rs`). The coordinator answers in Korean.
- **Tested on Windows only.** Other operating systems are untested.
- **Accounts you need:** GitHub (`gh` logged in, a private designated repository), Claude Code (logged in), at least one worker model provider (your Claude Code login already gives you the claude worker; add a Gemini API key or similar to have a fallback model), and a TypeSafe Jev key (`TYPESAFE_API_KEY`).
- Read the [known limitations](docs/known-limitations.md) (Korean) first. Pi workers have no OS sandbox, and anyone using the same `gh` account can forge a verdict.

## Only want the issue flow?

The issue-flow part of Terrarium is also available as a single text skill, without the app, hooks or scripts: [Code Review & Merge Approval for Coding Agents](https://www.agensi.io/skills/code-review-merge-approval-for-coding-agents) on Agensi (free for now). Because it is instructions only, nothing in it is enforced by code.

## What you need first: a private designated repository

To use this harness, **each user needs their own private GitHub repository (the designated repository).** The harness does not run without it.

- **What it holds:** work issues, advisor proposals, reviewer verdicts, operator result reports, and record documents (`records/`).
- **Why it must be private:** your instructions and the target project's content pile up there as written. If the repository is public, `setup`, `preflight`, and the coordinator stop and write nothing.
- **One user only:** several people do not share one repository.
- **You do not need to create it:** when setup runs without `--repo`, it creates `<your login>/harness-issues-<target project folder name>` as a private repository and prints the name. The second project works the same way. Reinstalling the same folder reuses its repository; an existing public repository is left unchanged and setup stops.
- **To choose the name yourself:** pass `--repo <owner/name>` (add `--create-repo` if it does not exist). The app's install screen currently asks for a repository name and asks before creating a missing one.

## Two ways to use it: the app and the Claude CLI

There are two ways to use the harness. Either way, the coordinator is the same interactive Claude Code session running in a run folder. It uses the same rules (`CLAUDE.md`) and the same hooks, so it does the same work. Only the window and the setup steps differ.

| | App | Claude CLI |
|---|---|---|
| Where you talk to the coordinator | The coordinator window in the middle of the app's control-tower screen | `claude` started in your own terminal |
| Preflight check, run folder setup | The gear at the tower's top right → [설정 열기] (Open settings) | Run `preflight.mjs` and `setup.mjs` yourself |
| API keys (`TYPESAFE_API_KEY`, `GEMINI_API_KEY`) | Kept in this computer's encrypted storage and passed to the coordinator as environment variables | `.env` at the repository root |
| Checking progress | The Progress tab in [설정] (issues, handoffs, verdicts; read-only) | GitHub issues and the record files in the run folder |
| Good for | Installing and using it without a terminal | Changing or testing the harness, or not installing the app |

Both need Node 22 or later, git, [GitHub CLI](https://cli.github.com/) (`gh auth login`), [Claude Code](https://claude.com/claude-code) 2.1.295 or later (logged in). For the gemini or muse workers, also install Pi (`npm install -g @earendil-works/pi-coding-agent`, and `pi auth login meta` for the muse worker). The designated repository must be private.

You can open the same run folder from either one. To open a run folder made in the terminal, use **다른 폴더 열기…** (Open another folder) in the run folder button at the tower's top left (or **열기…** at the top of the settings window). Do not run two coordinators on one run folder at once: opening it in the app and the terminal together makes handoffs collide.

### 1. App

`app/` holds a Windows desktop app (ADR 0010, 0011, 0013). The main window is the control-tower screen (`app/tower/`). The real Claude Code coordinator terminal runs inside the coordinator window in the middle, and only the sessions the coordinator actually calls appear around it: advisors on the right, one operator window per handoff (named by its team), and below it one worker window per issue that handoff started a worker for. Teams that were not handed work and issues not in a handoff do not appear. The screen only reads the run folder's records (`guard.log`, `advice-log.jsonl`, `handoffs/`; `rust/src/app/flow.rs`, event shapes in [docs/app-screen.md](docs/app-screen.md)). Drag the background to pan, use the wheel to zoom, and double-click an operator window to see that handoff's workers and models. Usage in the top bar comes from the coordinator's statusline (Claude Pro or Max subscriptions, after the first response). Clicking it opens per-account limits: Claude (5-hour, weekly, context) and GitHub (API calls left) as bars, and Antigravity and Jev as connection status only, because those providers do not report remaining limits (Pi is not listed in this window) (in a run folder with `agy` turned on, Antigravity shows 5-hour and weekly limit bars). The top-left and top-right panels can be dragged, and they stay on screen when the window size or resolution changes. Operator windows are named by their team (`개발 Operator` dev, `디자인 Operator` design, `테스터 Operator` tester, `기획 Operator` plan, `보안 Operator` security). A session that finished its work (an advisor whose advice passed, a finished worker, an operator whose handoff ended) shows ✓ briefly and then disappears; calling it again brings up a new window. Sessions that ended in an error stay. A new instruction does not redraw the screen from scratch: the remaining windows stay and new sessions are added. The JEV marks light up while Jev is judging (the advisor side for advice verdicts, the operator side for reviewer verdicts and worker model routing). Closing the window while sessions are running shows a "진행중인 세션이 있습니다." (sessions are running) warning with [확인] (OK) and [돌아가기] (Back); operators and workers already handed off keep running to the end even if the app closes.

```bash
cd app
npm install          # app dependencies (the screens use them; electron-builder makes the installer)
npm test             # app logic tests
cd ..
node scripts/build-shell.mjs        # build the app into rust/shell/dist/Terrarium (needs cargo)
./rust/shell/dist/Terrarium/Terrarium.exe   # run it
node rust/shell/test/run.mjs        # app tests with real windows
node scripts/build-release.mjs      # Windows installer: rust/shell/dist/release
```

Releases up to 0.3.15 were an Electron build. That code is in the `v0.3.15` tag.

**Screen preview `/tpreview`:** see what the screen looks like while work is running, before running anything. Type `/tpreview` in the coordinator terminal and press Enter: for 1 minute the app shows made-up sessions, with a short explanation (in Korean) at the top. No real work is done. Three advisors and operators for all five teams appear, workers are added one every 0.8 seconds (n workers under the n-th team, 15 in all, all up within about 15 seconds), and the JEV marks light up every 6 seconds, alternating between the advisor and operator sides. After 1 minute they all disappear and the screen returns to what it showed before. The line is not sent to the coordinator, no model or GitHub call is made, and nothing is written to the run folder. It also works while the coordinator is not running. See "화면 미리보기 `/tpreview`" in [docs/app-screen.md](docs/app-screen.md).

With several projects, **[모든 프로젝트]** (All projects) at the top left shows them on one screen. Pressing a card opens that project's operators, workers, and issues. The app switches to that project only when you press **[코디네이터 화면 열기]** (Open coordinator screen).

Press the gear at the tower's top right, then **[설정 열기]** (Open settings), to switch the main window to the settings screen. The run folder choice, API keys, and designated repository take effect only after **[저장]** (Save) → **저장하기** (Save), which also returns you to the tower. **[앱으로 돌아가기]** (Back to app), ✕, or Esc returns without saving.

First use:

1. **[설정] → 계정** (Accounts tab): log in to Claude Code, GitHub, Antigravity, and Meta (the ones you use) with **[로그인]** (Log in). When the login window closes, the row changes to "연결됨" (connected). If Pi is needed and missing, the app installs it (Node.js is required). Enter API keys and press **사전 점검** (preflight check). It finds the repositories from the selected run folder or project folder and shows at the top of the result which ones it recognized; leave the repository field empty unless you want to check a specific name. The coordinator terminal opens only after this check passes. After updating the app, the check runs again by itself the first time the coordinator starts, and lists what failed if it does not pass. To use your Gemini subscription limits, see [section 3](#3-optional-run-the-gemini-worker-on-your-subscription-agy). **Concurrent workers:** the **에이전트** (Agents) tab has a **동시 워커 수** (concurrent workers) box. The default is **자동** (automatic): the app starts conservatively (at most 2 at once) and, as you develop with it, measures how much memory and CPU each worker uses on this computer and adjusts the limit (up to 6). You can instead pick a fixed 1 to 6; it applies immediately. When the limit is reached, a new worker does not fail: it waits until a slot is free. The measurements are estimates from whole-computer changes (your other programs are included), so a fixed value is the way to override them.
2. **[+]** at the top left (새 프로젝트 만들기, New project) or **[설정] → 설치** (Run folder setup tab): enter a run folder name and the target project folder (leave empty for the sample memo program), then press **생성** (Create; **설치**, Install, in the setup tab). If the folder is not a git repository or has no `main` branch, the app creates it without changing your files. Leave the designated repository empty and the app makes a private one for this project, `<your account>/harness-issues-<project name>`. If you type a repository that does not exist, the app asks whether to create it as private (if the step 1 check failed because the repository was missing, press the preflight check again after it is created).
3. **Coordinator window** in the middle of the main window: when the terminal appears, talk to the coordinator. The first time, Claude Code asks whether you trust the folder. **The default selection is "No", so pressing Enter alone chooses No. Move down to "Yes, I trust this folder" and press Enter.** With No, the allow list does not apply and the harness hooks may not run.
   - Esc interrupts a turn, and Claude Code commands such as `/compact` work as usual. Pressing Esc while a handoff is running does not stop the handoff; on the next turn the coordinator picks it up again. To stop a handoff, ask the coordinator to stop it (`stop-operator`), not Esc.
   - When the coordinator exits, press Enter in the terminal to reopen the same conversation, or N for a new one.
   - When you restart the app, it reopens the previous conversation for that run folder.

Download the latest `Terrarium-Setup-<version>.exe` from [GitHub releases](https://github.com/WooCH16/Terrarium_/releases). The installer is not code-signed. If Windows shows "Windows protected your PC" on first launch, choose **More info → Run anyway**.

Updates (installed app, from 0.2.0-beta.4): 10 seconds after launch and every hour, the app checks GitHub releases for a new version. If one exists, it only shows a notice at the top of the tower; nothing is downloaded or installed until you act. Pressing **[업데이트]** (Update) once downloads it, then installs it and reopens the app automatically. **[나중에]** (Later) just hides the notice; closing the app never installs anything behind your back. You don't reinstall, and your settings (`%APPDATA%\Terrarium`) stay. Pressing Update while sessions are running shows the same "진행중인 세션이 있습니다." (sessions in progress) warning as closing the window. Harness scripts (hooks and run scripts) update with the app, because a run folder points to the harness inside the app's install folder (`resources/harness`). The rules, agents, and settings copied into a run folder (`CLAUDE.md`, `.claude/`) do not change; from 0.3.1, the tower shows a notice when a run folder's rules differ from the app's, and **[적용]** (Apply) copies the old files to `.harness-backup/` in the run folder, updates them, and restarts the coordinator (run folders made in a terminal that use another harness folder get no notice). To do it by hand, run `node <app install folder>/resources/harness/setup.mjs --run <run folder> --refresh`. 0.2.0-beta.3 and earlier lack this feature, so install beta.4 by hand once.

Error log: errors in the app are recorded on your computer in `%APPDATA%\Terrarium\reports`. You can view and delete them in **Settings → 오류 기록** (Error log). Sending them to the developer is off by default. If you turn it on, only [a fixed set of fields](docs/code-signing-policy.md#privacy-policy), such as the version and the source file and line, goes to Sentry.

### 2. Claude CLI

Run the scripts in a terminal yourself, then start `claude` in the run folder and talk to the coordinator.

```bash
# 1. Keys: put them in .env at the repository root (not committed)
#    TYPESAFE_API_KEY=...      (required, reviewer and routing)
#    GEMINI_API_KEY=...        (when using the gemini worker)

# 2. Preflight check (the designated repository is created in step 3)
#    The harness commands run on the Rust executable. In a fresh checkout build it first (needs cargo):
#      node scripts/build-native.mjs
#    Without harness/bin/terrarium-harness.exe the commands exit with code 127 and the safety hook denies every tool call.
node harness/preflight.mjs

# 3. Set up a run folder (without a target project, the sample memo program is used)
node harness/setup.mjs --run C:/Users/<you>/my-run --project C:/path/to/your/git/project
#    To choose the repository name yourself: --repo <owner/name> [--create-repo]

# 4. Run: start the coordinator in the run folder (same settings the app uses)
cd C:/Users/<you>/my-run
claude --setting-sources project,local --allowedTools "Bash Write Edit Read Glob Grep Agent TodoWrite Skill CronCreate CronList CronDelete"
#    To pick up where you left off, add --continue or --resume <session id> to the same command

# 5. Check (after the run finishes)
node harness/e2e/verify.mjs --run C:/Users/<you>/my-run --since <start time ISO>
```

`--project` clones your repository into the run folder and cuts its `origin`, so the harness never writes to your original repository. Use a separate designated repository for each target project. Details (folder trust prompt, the Muse public-content gate, tests) are in [harness/README.md](harness/README.md).

### Optional: choose the models

Settings → 모델 (Models) has a tab each for the coordinator (코디네이터), operator (오퍼레이터) and workers (워커). Open a company, check the models you want, and press [저장] (Save). The choice applies to the selected run folder only.

- A company that is not connected shows 비활성화 (disabled) with the reason. You can still open it and choose models ahead of time; they are used once it is connected, and another checked company does the work until then. OpenCode has a search box. The coordinator and operator can use Claude, Antigravity, Meta or OpenCode once connected. Antigravity needs a run folder where `agy` is turned on and verified ([section 3](#3-optional-run-the-gemini-worker-on-your-subscription-agy), [ADR 0025](docs/adr/0025-coordinator-on-agy.md), [ADR 0026](docs/adr/0026-operator-on-agy.md), Korean), and an Antigravity operator runs only on this PC. Models other than Claude run on Pi or `agy` under the same guard. Research handoffs and the issue loop are Claude only ([ADR 0023](docs/adr/0023-operator-on-other-models.md), [ADR 0024](docs/adr/0024-coordinator-on-other-models.md), Korean). Without the app, run `<harness>/bin/terrarium-harness.exe pi-coordinator` (`agy-coordinator` for Antigravity) in the run folder.
- Workers can use up to two models per company: one does everything, two split easy and hard work. Companies you leave unchecked are not used. Jev still decides which company gets each issue.
- Nothing is saved while a handoff is running. If you choose nothing, the defaults stay as they were ([ADR 0017](docs/adr/0017-models-per-role.md), Korean).

### 3. Optional: run the Gemini worker on your subscription (`agy`)

The default is Pi with `GEMINI_API_KEY`. If you want, each run folder can switch to [Antigravity CLI](https://antigravity.google/docs/cli/reference/) (`agy`) and use your Antigravity subscription limits (ADR 0014).

1. **Install and log in:** install `agy`, then log in with the Antigravity **[로그인]** button in Settings → 계정 (Accounts), or with `agy login` in a terminal.
2. **Turn on and verify (app):** in Settings → 에이전트 (Agents), open `Antigravity CLI`, choose `agy` and press [저장] (Save), then open the settings again and press **[agy 확인하기]** (Verify agy). It calls `agy` twice (uses your subscription limits).
3. **Turn on and verify (CLI):** put `{"runners":{"gemini":{"cli":"agy"}}}` in the run folder's `operator.local.json` (keep any existing values), run `node harness/agy-verify.mjs --run <run folder>`, then `node harness/preflight.mjs --run <run folder>`.

When `agy` updates itself, or an app update changes what the check looks at, another model takes over until you verify again. The same happens when the target repository contains an `agy` settings folder such as `.agents/`.

**Remaining limitations** (details in [ADR 0014](docs/adr/0014-gemini-worker-agy.md), Korean)

- Protection relies on `agy`'s sandbox. Its documentation says it works only on Windows 11 24H2 or later (from the August 2026 update). We verified `agy` 1.5.24 on one PC only (on 1.5.25 we ran only the check command and one worker).
- Unlike Pi workers, it reads the target repository's `AGENTS.md` and `GEMINI.md`.
- `agy` 1.5.25 lets tools through when the safety hook itself fails. Commands now run only if the hook approves them, but in that case file writes inside the work folder, web search and subagents are still not blocked ([T9](docs/checks/T9-agy-hook-failure.md), Korean).
- We have not checked what files the worker's shell can read, or whether network addresses that are not allowed are blocked. Do not use it on repositories you do not trust.
- A worker can write to other issue branches of the same handoff, and anywhere under `%TEMP%`.
- [agy 확인하기] (Verify agy) has not yet been tried with a real `agy` from the installed app.

## Folders

| Path | Contents |
|---|---|
| `harness/` | Harness code and role documents. Each role (coordinator, advisor, operator, worker, reviewer) has `harness/<role>/AGENT.md` and a design document `docs/design/<role>.md` (Korean). The coordinator document becomes the run folder's `CLAUDE.md` |
| `app/` | Desktop app screens: the control tower is `app/tower/`, the settings screen `app/renderer/`. The app shell is `rust/shell/` |
| `rust/` | The app shell (`rust/shell/`) and the harness executable, in Rust |
| `docs/` | Designs (`design/`), decisions (`adr/`), plans (`plans/`), check and run records (`checks/`), release notes (`releases/`). Index: [docs/README.md](docs/README.md) |
| `scripts/` | Test runner (`test.mjs`) and CI checks (`check.js`) |

## Tests

```bash
node scripts/test.mjs --fast   # fast tests
node scripts/test.mjs          # everything (over 10 minutes)
node scripts/check.js          # CI checks
```

## Contributing and security

- How to send issues and PRs: [CONTRIBUTING.md](CONTRIBUTING.md)
- Report security problems privately, not in public issues: [SECURITY.md](SECURITY.md)
- Code of conduct: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- Changelog: [CHANGELOG.md](CHANGELOG.md) (Korean)

## Code signing policy

Releases are not signed yet. How they will be signed, who approves them, and the privacy policy are in the [code signing policy](docs/code-signing-policy.md).

## License

[MIT](LICENSE). The harness also bundles a few third-party agent skills under their own licenses (MIT, CC-BY-4.0); see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Documentation

The full list is in [docs/README.md](docs/README.md), which also says which documents describe the current state and which are past records. Unless a document has an English version, it is in Korean.

| Looking for | Document |
|---|---|
| Known limitations | [docs/known-limitations.md](docs/known-limitations.md) |
| Definition and design of each role | [docs/design/](docs/design/): [definition](docs/design/00-definition.md), [overview](docs/design/01-overview.md), [coordinator](docs/design/coordinator.md), [advisor](docs/design/advisor.md), [operator](docs/design/operator.md), [worker](docs/design/worker.md), [reviewer](docs/design/reviewer.md) |
| Control tower screen | [docs/app-screen.md](docs/app-screen.md) |
| Decisions and reasons | [ADR index](docs/adr/README.md), [owner decisions](docs/checks/owner-decisions.md) |
| Plans and their status | [docs/plans/](docs/plans/) |
| Problems and fixes | [docs/checks/problem-log.md](docs/checks/problem-log.md) |
| Test and run records | [docs/checks/](docs/checks/); Rust port records are in [docs/checks/rust/](docs/checks/rust/) |
| Changes by version | [CHANGELOG.md](CHANGELOG.md), [docs/releases/](docs/releases/) |
| Using the harness | [harness/README.md](harness/README.md) |
| Rules agents follow | [AGENT.md](AGENT.md) (working on this repository; `CLAUDE.md` and `AGENTS.md` only point to it), `harness/<role>/AGENT.md` (each harness role) |
