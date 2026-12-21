# Third-party notices

Terrarium's own code is under the MIT license (see [LICENSE](LICENSE)).

The harness bundles the third-party agent skills below under `harness/third-party/skills/`. They are **copied unmodified** from the sources listed here, each together with its original `LICENSE` file. `harness/setup.mjs` installs them into a run folder's `.claude/skills/` for the coordinator, again unmodified and with the `LICENSE` file.

하네스에 넣은 외부 스킬 목록입니다. 원본을 고치지 않고 원본 `LICENSE`와 함께 복사했습니다. 각 스킬의 라이선스는 그 폴더의 `LICENSE`에 있습니다.

| Skill | Author / copyright | License | Source (version) | Modified |
|---|---|---|---|---|
| `systematic-debugging` | Copyright (c) 2025 Jesse Vincent | MIT | https://github.com/obra/superpowers (v7.0.2, commit `22f0b463e7a5e579904dd6211a520321035526f7`), `skills/systematic-debugging` | No |
| `test-driven-development` | Copyright (c) 2025 Jesse Vincent | MIT | https://github.com/obra/superpowers (v7.0.2, commit `22f0b463e7a5e579904dd6211a520321035526f7`), `skills/test-driven-development` | No |
| `verification-before-completion` | Copyright (c) 2025 Jesse Vincent | MIT | https://github.com/obra/superpowers (v7.0.2, commit `22f0b463e7a5e579904dd6211a520321035526f7`), `skills/verification-before-completion` | No |
| `ponytail` | Copyright (c) 2026 DietrichGebert | MIT | https://github.com/DietrichGebert/ponytail (commit `ebd8654c2c627f721eb8f9c0d1bd4090a29f9e10`), `skills/ponytail` | No |
| `task-observer` | Eoghan Henn and contributors | CC-BY-4.0 | https://github.com/rebelytics/one-skill-to-rule-them-all (v3.14.0, commit `407f62489d7553c67e7579c4f16ecd20f05371c2`), `skills/task-observer` | No |

## Logos in the settings screen

`app/renderer/icons/` holds provider logos used only to identify each provider in the settings screen. The names and logos are trademarks of their owners; Terrarium is not affiliated with or endorsed by them.

| File | Source | License of the file | Modified |
|---|---|---|---|
| `claude.svg`, `antigravity.svg`, `gemini.svg`, `meta.svg`, `github.svg` | [`@lobehub/icons-static-svg`](https://github.com/lobehub/lobe-icons) 1.107.0, Copyright (c) 2023 LobeHub | MIT | `github.svg`: fill color only |
| `pi.svg` | Drawn from the logo grid and colors in [`@earendil-works/pi-coding-agent`](https://github.com/earendil-works/pi) | MIT | Redrawn as SVG |

## Attribution for CC-BY-4.0 material

- **Material:** "Task Observer" (the `task-observer` skill), version 3.14.0.
- **Creator:** Eoghan Henn and contributors.
- **Source:** https://github.com/rebelytics/one-skill-to-rule-them-all
- **License:** Creative Commons Attribution 4.0 International, https://creativecommons.org/licenses/by/4.0/ (full text in `harness/third-party/skills/task-observer/LICENSE`).
- **Changes:** none. The files are used as published at the commit above.
- The material is provided "as is", without warranties of any kind, as stated in the license.

## MIT-licensed material

The MIT license text and copyright notice for each MIT-licensed skill are in that skill's `LICENSE` file next to its `SKILL.md`. Those files must stay with the skill wherever it is copied.

## Not included

`karpathy-guidelines` is not bundled: its repository declares MIT in its README and metadata but has no `LICENSE` file or copyright holder.

## Rust libraries

The Rust build of the app (`Terrarium.exe`, `terrarium-harness.exe`, `WebView2Loader.dll`) includes third-party libraries. Their licenses are in `rust/THIRD_PARTY_LICENSES.txt`, installed as `resources/THIRD_PARTY_LICENSES.txt`.
