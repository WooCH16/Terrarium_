# Contributing

[한국어](CONTRIBUTING.ko.md)

Thank you for your interest in Terrarium. This document briefly explains how to send issues and pull requests.

Everyone who takes part is expected to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Getting started

1. Fork and clone the repository.
2. You need Node.js 24 or later. To change the app, run `npm install` in `app/`.
3. Run the tests.

   ```bash
   node scripts/test.mjs --fast   # fast tests
   node scripts/check.js          # the same checks as CI
   ```

   When you only need harness tests, run the ones related to the files you changed. Running everything at once uses a lot of memory.

   ```bash
   cd harness && node --test --test-concurrency=1 test/<file>.test.mjs
   ```

## Issues

- For a bug, give the steps to reproduce, the expected result, the actual result, and your operating system.
- For a feature request, start with the problem you want to solve.
- Do not report security problems in public issues. See [SECURITY.md](SECURITY.md).

## Pull requests

- Put one change in each PR.
- When you change behaviour, add tests with it (write a failing test first, then fix).
- For a design change, read the decision records in `docs/adr/` and `docs/checks/owner-decisions.md` first. If your change differs from an existing decision, explain why in the PR description.
- Most documents are written in short Korean sentences with decision numbers; follow that style. PRs in English are welcome.
- Pages visitors read first (the READMEs, this guide, the code of conduct, the security policy and the templates) are in English with a Korean copy. When you change one, change both.
- Discuss large design changes to the control-tower screen (`app/tower/`) in an issue first. After a change, `node rust/shell/test/run.mjs` must pass (and `npm run smoke` in `app` while the Electron build remains).

## What must not be committed

This repository is public. Do not commit:

- API keys, tokens, `.env`, login information
- Personal paths (`C:/Users/<name>/...`), email addresses, private repository names
- Records from run folders (`terrarium-run-*`), app settings files

Use fake example values such as `o/r`, `owner/app`, or `ghp_` followed by repeated `A`. The harness hooks also block token shapes, but check once more before committing.

## License

By sending a contribution you agree that it is distributed under this repository's [MIT License](LICENSE).
