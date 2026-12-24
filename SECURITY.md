# Security Policy

[한국어](SECURITY.ko.md)

## How to report

**Do not open a public issue** for a security problem (a way secrets leak, a command that bypasses the hooks, a GitHub write beyond the allowed permissions, and so on).
Report it through **Security → Report a vulnerability** (private vulnerability reporting) on the GitHub repository.

Helpful things to include:

- The kind of problem and its impact
- Steps to reproduce (with fake tokens and fake repositories)
- The affected commit or version

Do not put real secrets in a report.

## Supported versions

- Fixes go into the latest commits of the `beta` and `main` branches. Old installs are not patched separately.
- The harness safeguards (the hook `harness/guard.mjs`, whose rules are in `rust/src/guard.rs` and `rust/src/policy.rs`) and their limits are described in [docs/known-limitations.md](docs/known-limitations.md) (Korean). You may still report a limit already listed there, but please check that document first.

## What users should do

- Keep the designated repository (where the issues go) **private**. The preflight check (`node harness/preflight.mjs`) verifies it.
- Keep keys in `.env` at the repository root or in the app's secure storage. `.env` is not committed to git.
