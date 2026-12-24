# Code signing policy

[한국어](code-signing-policy.ko.md)

**Status: releases are not signed yet.** The SignPath Foundation did not accept Terrarium's first application (2026-12-23), because the project is not widely known yet. Terrarium may apply again later. This page describes how releases would be signed if the project is accepted:

> Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)

## What is signed

Only files built from the source code in this repository:

| File | Built from |
|---|---|
| `Terrarium.exe` | `rust/shell` |
| `terrarium-harness.exe` | `rust` |
| `Terrarium-Setup-<version>.exe` (installer) | `scripts/build-release.mjs` |

All three carry the product name `Terrarium` and the same version. Files from other projects inside the installer (for example `WebView2Loader.dll`) are not signed with this certificate. See [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).

## How a release is signed

1. The [Release build](../.github/workflows/release-build.yml) workflow builds the files on GitHub-hosted runners from a commit in this repository.
2. The workflow sends a signing request to SignPath. SignPath checks that the files came from that workflow run.
3. An approver reviews and approves each signing request by hand. Nothing is signed automatically.

## Team roles

| Role | Members |
|---|---|
| Authors (may commit) | [WooCH16](https://github.com/WooCH16) |
| Reviewers (review changes from outside contributors) | [WooCH16](https://github.com/WooCH16) |
| Approvers (approve each signing request) | [WooCH16](https://github.com/WooCH16) |

Changes proposed by anyone else are reviewed by a reviewer before they are merged. Team members use multi-factor authentication for GitHub and SignPath.

## Privacy policy

Terrarium collects no usage data, and the project runs no server that receives your data. Error reports are off until you turn them on. The program connects to other systems only for these purposes:

| Connects to | When | What is sent |
|---|---|---|
| GitHub (this repository's releases) | When the app checks for updates | An ordinary download request. No personal data is added |
| GitHub (your repositories, through `gh` and `git`) | When you use the harness | Issues, comments, labels, and branches in the repositories you choose |
| The AI providers you connect (Anthropic, Google, Meta, OpenCode) | When a coordinator, operator, or worker runs | Your instructions and the parts of the target project the agent reads |
| TypeSafe (Jev) | When a proposal or report is reviewed, or an issue is routed | The issue text and the report or proposal being judged |
| A computer you register yourself (over SSH) | Only if you turn on the remote operator | The target project's `main` branch, the harness files, and the access tokens for that handoff |
| Sentry (error reports) | Only if you turn on **Settings → 오류 기록 (Error log) → 오류를 개발자에게 보내기 (Send errors to the developer)**. Builds without a reporting address cannot send at all | App version, Windows version, the kind of error, the source file and line, how many times and when it happened, and a random number for each report. No error messages, conversations, project content, folder paths, names, or keys |

These services have their own privacy policies: [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement), [Anthropic](https://www.anthropic.com/legal/privacy), [Google](https://policies.google.com/privacy), [Meta](https://www.facebook.com/privacy/policy/), [Sentry](https://sentry.io/privacy/). For other providers, see the provider's site.

The app keeps API keys on your computer in Windows-encrypted storage. If you use the harness without the app, keys stay in the `.env` file you create.

## Changes to your system

The installer copies the app into the folder you choose, adds shortcuts, and registers an uninstaller. To remove the app, use **Settings → Apps → Installed apps → Terrarium → Uninstall**. Run folders you created are your data and are not removed.

## Reporting a problem

If you think a signed file is malicious or was not built from this repository, report it as described in [SECURITY.md](../SECURITY.md).
