# Linux LM Studio Local Agents — AGENTS.md

This repository owns LM Studio local-agent serving: installing the LM Studio
AppImage/CLI, running the headless OpenAI-compatible server as a systemd user
service, and managing the local GGUF model registry + switch/keep-on/main logic.
It was extracted from `linux_agent_command_center` and is the single source of truth
for local model serving.

## Where things live

- `configs/lmstudio/model-profiles.json` — the model registry (the single source
  of truth for model keys, download URLs, sha256, serve flags, and the
  `switch_env_var`/`default_keep_on`/`default_main` install fields).
- `src/lib.rs` and `src/bin/lmstudio-model.rs` — registry resolution and the
  `lmstudio-model` CLI that switches the GPU-resident model via `lms`.
- `src/menu.rs` and `src/bin/lmstudio-install-menu.rs` — the interactive
  install-time model menu and selection state. Keep selection logic pure and
  testable, with TTY I/O in the wrapper. The core (`lm_studio_app` + `serve`)
  installs and serves regardless of model choice; `models` is the optional,
  fully customizable layer.
- `src/catalog_tests.rs` and `tests/*.rs` - catalog rules and command behavior.
- `lib/lm_studio.sh` — LM Studio install + serve.env + boot script + user
  service management.

## Deployment safety

GNOME/desktop deployment safety is owned by the `linux-configuration` skill.
Apply changes silently from the command line: restart the user service with
`systemctl --user restart lmstudio-serve.service`; never trigger a GNOME Shell
reload, logout, or reboot. Switching models is a runtime `lms` operation and
needs no session restart.

## Standalone first

A missing sibling repository must never block installation. The component
framework is resolved from a sibling checkout or downloaded on demand. Consumers
(`linux_agent_command_center`, `linux_programming_setup`) depend on this repo, not the
other way around.

## Installer performance

- On targeted updates, use the owner's detection checks to confirm the
  LM Studio CLI and selected model files
  are current before reuse. Run setup and recheck missing, stale or uncertain
  prerequisites. Honor explicit updates and reinstalls. Skip unrelated installers.
- Build compatible Rust targets together with one `cargo build --locked`
  per workspace and profile. Let Cargo schedule jobs and reuse its cache.
  Show progress and lock waits on stderr. Keep machine-readable stdout clean.
  Measure link-time optimization costs before changing release settings.
- Check clean, repeated and overlapping installs in isolation. Inspect shared
  build directories and final artifacts. Verify that failed detection or builds
  cannot report stale outputs as successful updates.
