# Linux LM Studio Local Agents — LM Studio server installer

This repository is part of [Mt_stack](https://github.com/mikaeltorni/mt_stack), a collection of independent Linux setup projects.

[![Last commit](https://img.shields.io/github/last-commit/mikaeltorni/linux_lmstudio_local_agents)](https://github.com/mikaeltorni/linux_lmstudio_local_agents/commits/master)
[![Commit activity](https://img.shields.io/github/commit-activity/m/mikaeltorni/linux_lmstudio_local_agents)](https://github.com/mikaeltorni/linux_lmstudio_local_agents/graphs/commit-activity)
[![Issues](https://img.shields.io/github/issues/mikaeltorni/linux_lmstudio_local_agents)](https://github.com/mikaeltorni/linux_lmstudio_local_agents/issues)

Linux LM Studio Local Agents is an LM Studio server installer that runs a local OpenAI-compatible service and manages GGUF model selection for Ubuntu developers.

Use it to manage GGUF model selection and an OpenAI-compatible systemd user service on Ubuntu. It uses [LM Studio's lms CLI](https://lmstudio.ai/docs/cli) for model and server operations.

[Installation guide](#install) · [MT Stack project guide](https://github.com/mikaeltorni/mt_stack#related-linux-setup-projects) · [FAQ](#frequently-asked-questions) · [MIT License](LICENSE.md)

## Inspect the installer components

On Ubuntu, list the installer components and their defaults before choosing what to install.

```bash
git clone https://github.com/mikaeltorni/linux_lmstudio_local_agents.git
cd linux_lmstudio_local_agents
bash install.sh --list-components
```

The catalog gives the component ID, label, and default state for each selection.

![Terminal output from the installer query, showing component IDs, labels and default states.](docs/component-catalog.png)

Run `bash install.sh`, highlight `models`, and press `→` to open the same nested
screen used by the aggregate `installation_scripts` installer. Press `A` repeatedly to
add Hugging Face repository URLs or exact `owner/model@quant` catalog specs,
`S<number>` to toggle startup, `E<number>` to customize the model's switch
environment variable, and `G<number>` to set an exclusivity group (`0` means
ungrouped). A grouped model selected by its environment variable replaces other
startup models in that group; an ungrouped selection is additive and LM Studio
reports a load error if available VRAM is insufficient.

Full Hugging Face repository URLs are passed to LM Studio's downloader. Direct
`.gguf` file URLs retain resumable curl/checksum handling. Catalog specs use the
documented `owner/model@quant` form.

Standalone installer and runtime for **LM Studio local-agent serving**: it installs
the LM Studio AppImage plus the official llmster/CLI bundle, runs the headless
OpenAI-compatible server as a systemd user service, and manages a registry of local GGUF models with an
interactive installer for choosing which models to install, which stays loaded,
and which the active "main" model switches to.

A root-assisted install publishes the shared AppImage for desktop users and
runs the official llmster installer as the target desktop user. The root
installer makes the full extracted app tree readable and traversable, including
the resources needed by the GUI. Set `LMLA_APP_INSTALL_DIR` to place the
app on another volume, and use the same value with `bash install.sh --detect`.
The llmster bootstrap is pinned to version `0.1.5-1`. The installer verifies
the downloaded script’s SHA-256 and embedded version before it runs.
The core reports a failed llmster installation before configuring serving.

This subsystem used to live inside
`linux_agent_command_center`; it
now lives here as the single source of truth for local model serving. Agent
Codex/Claude setup and `linux_programming_setup` expose consumer-facing model
choices that delegate here; Agent Command Center only consumes the running
service. This repository still installs and runs **standalone**.

## Model switching model

Every model in [`configs/lmstudio/model-profiles.json`](configs/lmstudio/model-profiles.json)
carries three install-time fields:

- **`switch_env_var`** — a per-model environment variable. Set it truthy and the
  active served model switches to that model (e.g. `LMLA_USE_QWEN3_8_27B=1`).
- **`default_keep_on`** — the model is always kept loaded (it is not part of the
  switchable "main" slot). Optional profiles can remain in the catalog without
  being installed or resident by default.
- **`default_main`** — the model the top-level `main_env_var`
  (`LMLA_MAIN_MODEL`) resolves to, and the default active model when no
  per-model switch variable is set.

On a terminal the `models` component opens an interactive menu where, per model,
you toggle **install** and **autostart** (load at boot), and can **add your own
model** by typing a name + `lms` model key + download URL + optional switch
environment variable. The menu shows each model's switch variable beside it.
Your choices are
written into a customized catalog, so downloads, boot-load, and the per-model
switch commands all follow exactly what you picked — a model you install but do
not autostart is downloaded and runtime-switchable yet not loaded at boot. The
shipped model catalog installs no models by default. Saving a new selection
restarts the background downloader so it reads the updated catalog. Partial
transfers resume from their saved progress. Qwen remains available as an
explicit choice in `models`. Its profile stays designated as main when
selected, with download and startup turned off by default.

| Model | Role | Shipped profile defaults |
|---|---|---|
| `vibethinker` (VibeThinker 1.5B) | optional legacy editor autocomplete | **not installed, startup off** (`LMLA_USE_VIBETHINKER`) |
| `qwen3.8-27b` (Qwen3.8-27B, Unsloth Dynamic 3.0 UD-Q3_K_XL) | agentic coder, 98,304-token context; GPU-resident Q8 KV cache + MTP | **not installed, startup off; main slot when selected** (`LMLA_USE_QWEN3_8_27B`, `LMLA_MAIN_MODEL`) |

The Qwen profile uses LM Studio's official JavaScript SDK because `lms
load` does not expose KV-cache quantization or context-checkpoint controls. The
installer deploys `lmstudio-sdk-loader.mjs`, and full root installs include
Node.js. The helper locates the SDK bundled with LM Studio's standard plugins;
its load transitions and failures are written to the service journal. Qwen is
not downloaded or loaded unless selected. After selection it remains
runtime-switchable; enable startup for it in the model menu if it should load at
boot. It uses a zero TTL while loaded so idle eviction cannot remove it.
The public API identifier remains `qwen3.8-27b`; an internal quant-specific
`load_key` selects Q3_K_XL deterministically when multiple local variants
exist. Weights stay fully GPU-offloaded with the KV cache on the RTX 4090.
The 98,304-token GPU-resident Q8 window keeps the same GGUF fully offloaded
with headroom on a 24 GB RTX 4090; a 131,072-token GPU KV load fits but leaves
almost no free VRAM beside the desktop.
VibeThinker remains selectable for an explicit legacy Continue setup, but is no
longer downloaded, kept resident, or loaded at boot by the shipped defaults;
Cursor Autotab is the default editor completion path.
Older catalogs adopt the shipped install-off and startup-off policy once.
Explicit choices made under schema 15 or later remain preserved by subsequent
upgrades.

At runtime the active main model is resolved by precedence: the first model whose
`switch_env_var` is truthy, else `LMLA_MAIN_MODEL` when it names a model, else
`default_main`. Keep-on models are always loaded alongside it.

## Requirements

- **Tested on:** Ubuntu 24.04.5 LTS (x86_64). desktop.
- An Ubuntu desktop with a systemd user session, and an internet connection — the installer downloads the LM Studio AppImage and the official lms CLI bundle

## Repository dependencies

Installs and runs **standalone**; siblings below only enhance it.

- **Installer support:** the maintained MIT library is included in
  `.installer-support/`, with its license and verifiable source manifest.
  Framework discovery works offline without a private checkout or credentials.
- **Consumers:** [`linux_codex_claude_code_setup`](https://github.com/mikaeltorni/linux_codex_claude_code_setup)
  exposes Qwen3.8-27B and custom switchable coding models;
  [`linux_programming_setup`](https://github.com/mikaeltorni/linux_programming_setup)
  exposes VibeThinker and custom switch-free autocomplete models; and
  `linux_agent_command_center`
  talks to the resulting service. None is required for this repo to function.

See the [public MT Stack project guide](https://github.com/mikaeltorni/mt_stack#related-linux-setup-projects) for standalone installation options.

## Install

The **core** is the LM Studio app, the official llmster/`lms` bundle, and the
serving service; it runs no matter what else you pick. Everything model-related
is optional and fully customizable through the `models` component's interactive
menu, and the server starts fine before any model is downloaded (the boot script
skips models that are not present locally).

```bash
git clone https://github.com/mikaeltorni/linux_lmstudio_local_agents.git
cd linux_lmstudio_local_agents
bash install.sh                 # interactive component menu, then per-model menu
bash install.sh --default       # non-interactive: core app/service, no models
bash install.sh --select models  # core plus model selector; choose Qwen to opt in
bash install.sh --select ""      # core serving only, no optional components
```

Installing the LM Studio application itself writes to `/opt/lm-studio` and
`/usr/local/bin`, so that step needs root; run `sudo bash install.sh` for a full
install, or run unprivileged to configure serving and models for an already
installed LM Studio (root-only steps are skipped and reported).

Every core run validates `~/.lmstudio/bin/lms --help`. A missing, truncated, or
crashing executable is repaired with LM Studio's official headless installer
before `lmstudio-serve.service` starts. AppImage extraction is staged and
validated before replacing the installed GUI, so a failed download or extraction
cannot leave a false version marker or an empty `/opt/lm-studio`.

## Components

| id | description | default | role |
|---|---|---|---|
| `lm_studio_app` | GUI autostart selection and app refresh (app is installed by the core) | on | Applications |
| `models` | Choose models to install + autostart, or add your own (interactive) | off | optional |

`models` is default-off so a default or unattended install does not download or
register any LLM models. Select it in the menu or pass `--select models` when
model installation is wanted; leave it off for core serving only. The core
installs `serve.env`, the boot script, and `lmstudio-serve.service` independently
of optional component selection.

The LM Studio GUI is available through `[S]` on the `lm_studio_app` row in the
master installer. It defaults off because `lmstudio-serve.service` provides
headless model serving independently of the desktop application.

Consumer installers add custom profiles non-interactively with
`LMLA_ADD_CUSTOM_MODEL=1` plus `LMLA_CUSTOM_MODEL_NAME`,
`LMLA_CUSTOM_MODEL_KEY`, `LMLA_CUSTOM_MODEL_URL`, optional
`LMLA_CUSTOM_MODEL_SHA256`, `LMLA_CUSTOM_MODEL_SWITCH_ENV_VAR`, and
`LMLA_CUSTOM_MODEL_ROLE=main|keep-on`. A keep-on autocomplete profile may
set the switch variable to an empty string.

Direct Hugging Face weights use the `owner/repo/file.gguf` folder layout that
LM Studio indexes. Re-select a custom model installed with an older version to
update its catalog path. The existing weight stays on disk.

## Environment variables

All repo-owned knobs use the `LMLA_` prefix (the dynamic per-model switch family
is `LMLA_USE_<MODEL_ID>`). Serving defaults come from
`configs/lmstudio/defaults.sh` (the single source of truth, sourced by
`install.sh` and the boot script). Before writing `serve.env` or
`environment.d/90-lmstudio.conf`, the installer prints a notice when a variable
is already set in the current environment, `~/.bashrc`, `~/.profile`,
`~/.zshrc`, `/etc/environment`, the systemd user environment, or the existing
`90-lmstudio.conf` (see `lmla_env_notices` in `lib/lm_studio.sh`).

| Variable | Meaning | Default | Where read/written |
| --- | --- | --- | --- |
| `LM_STUDIO_VERSION` | LM Studio AppImage version (repo pin, not an env knob) | `0.4.21-2` | `configs/lmstudio/defaults.sh` |
| `LMLA_APP_INSTALL_DIR` | AppImage install directory (root-owned) | `/opt/lm-studio` | read in `lib/lm_studio.sh` |
| `LMLA_APP_WRAPPER_PATH` | Wrapper command path (root-owned) | `/usr/local/bin/lm-studio` | read in `lib/lm_studio.sh` |
| `LMLA_APPIMAGE_SHA256` | AppImage checksum (fail-closed) | pinned; empty **refuses** the app install | read in `lib/lm_studio.sh` |
| `LMLA_APPIMAGE_X64_SHA256` | Pinned x64 AppImage checksum (internal pin) | pinned sha256 | `lib/lm_studio.sh` |
| `LMLA_DAEMON_INSTALLER_URL` / `LMLA_DAEMON_INSTALLER_SHA256` | Daemon installer; an override URL requires a matching pin | pinned llmster/`lms` bundle | read in `lib/lm_studio.sh` |
| `LMLA_DAEMON_INSTALLER_PIN_SHA256` | Fail-closed pin of the default installer URL (internal pin) | pinned sha256 | `lib/lm_studio.sh` |
| `LMLA_DAEMON_VERSION` | Daemon (`llmster`) release the installer must pin | `0.1.5-1` | `lib/lm_studio.sh` |
| `LMLA_BIN_DIR` | Where the `lms` CLI is installed | `~/.lmstudio/bin` | `configs/lmstudio/defaults.sh`, `lmstudio-boot.sh`, `lib/lm_studio.sh` |
| `LMLA_MODELS_DIR` | GGUF weights directory | `~/.lmstudio/models` | `lib/lm_studio.sh`, `scripts/lmstudio_models.py` |
| `LMLA_DOWNLOAD_MODELS` | Whether the installer downloads models (`0` = offline/test) | `1` | `lib/lm_studio.sh`, `scripts/lmstudio_models.py` |
| `LMLA_DOWNLOAD_MODELS_SYNC` | `1` downloads inline instead of via the background unit | `0` | `lib/lm_studio.sh` |
| `LMLA_DAEMON_SETTLE_SECONDS` | Wait after `lms daemon up` before loading | `8` | `defaults.sh`; written to `~/.config/lm-studio/serve.env`; read by `lmstudio-boot.sh` |
| `LMLA_DAEMON_MAX_ATTEMPTS` | Daemon-up readiness polls | `12` | `defaults.sh`; `serve.env`; `lmstudio-boot.sh` |
| `LMLA_ENABLE_LOCAL_SERVICE` | Install/enable the user serve unit | `1` | `defaults.sh`, `lib/lm_studio.sh` |
| `LMLA_USER_SERVICE_NAME` | systemd user unit name | `lmstudio-serve.service` | `defaults.sh`, `lib/lm_studio.sh` |
| `LMLA_DOWNLOAD_SERVICE_NAME` | Background download unit | `lmstudio-model-download.service` | `lib/lm_studio.sh` |
| `LMLA_CUDA_VISIBLE_DEVICES` | GPU visibility for the server | unset | `defaults.sh`; `serve.env`; exported as `CUDA_VISIBLE_DEVICES` in `lmstudio-boot.sh` |
| `LMLA_LLM_RUNTIME_ALIAS` | llama.cpp runtime LM Studio loads | `llama.cpp-linux-x86_64-nvidia-cuda12-avx2@2.29.1` | `defaults.sh`; `serve.env`; `configs/lmstudio/defaults.py` |
| `LMLA_SERVER_START_EXTRA` | Extra flags for `lms server start` | unset | `defaults.sh`; `serve.env`; `lmstudio-boot.sh` |
| `LMLA_BOOT_CONTEXT` / `LMLA_BOOT_GPU` / `LMLA_BOOT_PARALLEL` | Fallback boot flags when a model profile omits them | `131072` / `max` / `1` | `defaults.sh`, `lmstudio-boot.sh` |
| `LMLA_MAIN_MODEL` | Active main model key | unset | read in `src/registry.rs`, `scripts/lmstudio_models.py`, `lmstudio-boot.sh`; written to `~/.local/share/environment.d/90-lmstudio.conf` and `~/.config/lm-studio/selected-model` |
| `LMLA_MODEL_CATALOG` | Deployed profile catalog | `~/.config/lmstudio-local-agents/configs/lmstudio/model-profiles.json` | `lib/lm_studio.sh`, `scripts/lmstudio_models.py` |
| `LMLA_INSTALL_MODELS` / `LMLA_ADD_MODELS` | Non-interactive model install/add lists (consumer installers) | unset | `src/cli.rs`, `scripts/lmstudio_models.py`, `lib/lm_studio.sh` |
| `LMLA_ADD_CUSTOM_MODEL` | `1` adds one custom model via `LMLA_CUSTOM_MODEL_{NAME,KEY,URL,SHA256,SOURCE,ROLE,SWITCH_ENV_VAR}` | `0` | `lib/lm_studio.sh`, `src/custom.rs` |
| `LMLA_USE_<MODEL_ID>` (e.g. `LMLA_USE_VIBETHINKER`, `LMLA_USE_QWEN3_8_27B`) | Per-model enable switches | unset | `src/registry.rs` (`LMLA_USE_` prefix), `scripts/lmstudio_models.py`, `lmstudio-boot.sh` |
| `LMLA_SDK_LOADER` | Loader script name for the model switcher | `lmstudio-sdk-loader.mjs` | `src/switcher.rs`, `scripts/lmstudio_model_selector.py` |
| `LMLA_SDK_PATH` | Explicit path to the SDK loader | repo asset | `scripts/lmstudio_sdk_loader.mjs` |
| `LMLA_MODELS_CLI` / `LMLA_MODELS_PY` | Explicit paths to the built model CLI / models module | built in repo / `~/.local/bin/lmstudio-models` | `lib/lm_studio.sh`, `configs/lmstudio/lmstudio-boot.sh` |
| `LMLA_CATALOG` | Model catalog path override | default catalog path | `scripts/lmstudio_download_models.sh`, `lmstudio-boot.sh` |
| `LMLA_MODEL_SELECTION_JSON` | Non-interactive model selection payload | unset | `lib/lm_studio.sh` |
| `LMLA_INTERACTIVE` | Interactive menu behavior override | unset | `scripts/lmstudio_install_menu.py` |
| `LMLA_CONFIGURE_MODELS` | Skip/force model configuration step | unset | `lib/lm_studio.sh` |
| `LMS_CLI` | `lms` binary override for `lmstudio-model` (upstream LM Studio product var, kept) | `~/.lmstudio/bin/lms` | `src/bin/lmstudio-model.rs`, `scripts/lmstudio_model_selector.py` |

Internal installer shell locals (`LMLA_DIR`, `LMLA_LIB_DIR`, `LMLA_CONFIG_DIR`,
`LMLA_DIR_OVERRIDE`, `LMLA_MODELS_CONFIGURED`) are not exported and are not
user-facing.

## Configuration files and services

| Path | Purpose |
| --- | --- |
| `~/.config/lmstudio-local-agents/configs/lmstudio/model-profiles.json` | Deployed model catalog (schema_version 15; profiles `vibethinker`, `qwen3.8-27b` with switch env vars, keep-on and default-main flags). |
| `~/.config/lm-studio/serve.env` | Server environment written by the core. |
| `~/.config/lm-studio/selected-model` | Persisted active model key (`lmstudio-model` state file). |
| `~/.local/share/environment.d/90-lmstudio.conf` | `LMLA_MAIN_MODEL=` for login shells. |
| `~/.config/systemd/user/lmstudio-serve.service` | Headless OpenAI-compatible server unit. |
| `~/.config/systemd/user/lmstudio-model-download.service` | Background model download unit. |
| `~/.local/bin/lmstudio-model`, `lmstudio-models`, `lmstudio-snippets`, `lmstudio-install-menu`, `lmstudio-boot.sh`, `lmstudio-sdk-loader.mjs` | Installed CLI tools. |

## Tooling

- `lmstudio-model PROFILE|--restore [--catalog PATH] [--state-file PATH]` —
  switch the active GPU-resident model and persist the choice (used by the
  boot service and the per-model switch vars); prints the model key. `LMS_CLI`
  overrides the `lms` binary.
- `lmstudio-install-menu --catalog PATH` reads the model checklist and writes the
  selection JSON. `lmstudio-model PROFILE` switches the loaded model and prints its model key.
- `lmstudio-snippets` is the Rust catalog helper: `selection-from-ids`,
  `additive-selection`, `switch-commands`, `stale-commands`, `resolve-load-key`.
- `lmstudio-models` is the Rust registry command (`Cargo.toml`, `src/`):
  `active-main`, `keep-on`, `boot-load`, `download-list`, `default-plan`,
  `apply-selection`, `custom-selection`, `profile-from-source`, `upgrade-catalog`
  (flags `--catalog`, `--shipped-catalog`, `--selection`, `--name`, `--model-key`,
  `--download-url`, `--source`, `--sha256`, `--switch-env-var`, `--role`).
  [`scripts/lmstudio_models.py`](scripts/lmstudio_models.py) remains as a
  tested Python implementation and a Rust parity reference.
- The installed interactive menu uses [`src/menu.rs`](src/menu.rs) and
  [`src/bin/lmstudio-install-menu.rs`](src/bin/lmstudio-install-menu.rs). The
  retained Python menu and selector also have their own tests.

## Detect, reconfigure, and uninstall

This installer tracks what it has installed and can re-apply or remove it, so you
can refresh configuration after a repo update or cleanly back a feature out.

```bash
bash install.sh --detect            # show each component as installed|absent
bash install.sh --reconfigure a,b   # re-apply (idempotent) these component ids
bash install.sh --uninstall a,b     # uninstall these component ids
```

To remove the GUI, run `sudo bash install.sh --uninstall lm_studio_app`.
If you installed the app at a custom location, pass the same
`LMLA_APP_INSTALL_DIR` to the uninstall command. The installer removes
its marked app directory and keeps model weights and the headless service.

The `models` row is installed once LM Studio indexes at least one local model.
During a background download it can still report absent.

In the interactive menu (run `bash install.sh` on a terminal, or via the master
installer), already-installed components show a green `✓`. Select one with
**space** to **reconfigure** it (`~`), press **`u`** to mark it for **uninstall**
(`✗`), or press **`r`** to reconfigure every installed component at once. Detection
uses a live check where deterministic and otherwise an install receipt under
`${XDG_STATE_HOME:-~/.local/state}/isc/receipts/`; a component without a reversal
step simply clears that receipt on uninstall.

## Frequently asked questions

### Can LM Studio start without choosing a model?

The core installer stages the app and the user service. GGUF model selection is an optional component and opens its own menu.

### How do I choose a GGUF model to load at startup?

Open the Models component and use its startup selection command. The saved model registry controls the startup flags consumed by the user service.

### What can I enter in the model picker?

The picker accepts a Hugging Face repository URL, a direct GGUF file URL, or the catalog form documented below. Direct files can use resumable downloads and checksum verification.

### How do model switch groups work?

An environment-selected model replaces the other startup models in its exclusivity group. Ungrouped selections are additive and can fail if the GPU runs out of VRAM.

### Which process serves the OpenAI-compatible endpoint?

The installation configures LM Studio serving through a systemd user unit. The unit runs in the user's session and uses the model settings selected through this project.

## Disclaimer

This software is provided under the MIT License on an **“as is”** basis, without warranties of any kind. To the maximum extent permitted by applicable law, the authors and copyright holders shall not be liable for any claims, damages, losses, or other liability arising from the use of this software.

You are solely responsible for determining whether this software is suitable, safe, lawful, and appropriate for your intended use. Unless explicitly stated otherwise, this project is general-purpose software and is not designed, tested, certified, or approved for safety-critical, medical, automotive, aviation, industrial-control, life-support, cybersecurity-critical, financial-critical, or other high-risk use cases.

The authors and copyright holders make no guarantees regarding security, reliability, availability, correctness, compliance, non-infringement, or fitness for any particular purpose.

This notice is intended to clarify the nature of the project and does not impose additional restrictions beyond the MIT License.

## Installer lifecycle

Run these commands from this checkout. The component IDs printed by discovery
are the same IDs used by the terminal menu and programmatic actions.

| Command | Behavior |
| --- | --- |
| `bash install.sh` | Open component selection on a terminal; use the default/config selection otherwise. |
| `bash install.sh --help` | Show accepted options (`-h` is equivalent). |
| `bash install.sh --list-components` | Print component IDs, labels and defaults. |
| `bash install.sh --list-startup-components` | Print app startup metadata (`id<TAB>desktop<TAB>default`) for the master menu's `[S]` action. |
| `bash install.sh --default` | Apply default-on components. |
| `bash install.sh --all` | Apply every component. |
| `bash install.sh --select ID,...` | Apply exactly the named components. |
| `bash install.sh --reconfigure ID,...` | Reapply those components through the same install operations. |
| `bash install.sh --uninstall ID,...` | Run the selected removal operations. |
| `bash install.sh --detect` | Print `ID<TAB>installed` or `ID<TAB>absent`. |
| `bash install.sh --export-selection` | Print selection JSON without applying it. |

The shared interface also accepts `--config NAME` (an installation JSON name
or path) and `--auth` (explicit permission for authenticated component actions).
`--config=NAME`, `--select=ID,...`, `--reconfigure=ID,...`,
`--uninstall=ID,...` and `--configure-component=ID` are equivalent forms.
Advanced discovery is available through `--list-configurable-components`,
`--list-select-configure-components` and `--list-component-config-values`;
`--configure-component ID` opens an available nested screen. Atomic owners
return empty advanced listings and reject unavailable nested configuration.

Explicit `--select ""` selects no optional components; a defined mandatory core
or installation preflight still runs. `--uninstall ""` is a no-op. Unknown or
duplicate IDs, missing operands and conflicting modes reject before component
installation/removal. Help, discovery, detection and export perform no installation.
Cancelling the component menu performs no install/removal. Configuration screens
may save their own settings when explicitly accepted.

The shared terminal screen uses arrows to move, Space to toggle, Enter to
apply and `q`/Escape to cancel; installed components support `u` for removal.
A right-arrow detail action appears where the owner provides configuration.
Removal-only selections skip core installation.

The licensed `.installer-support/` package is generated by
`linux_installation_scripts_functions`; `manifest.json` records provenance and
SHA-256 hashes, and `LICENSE.md` retains the MIT grant. It is a shared library
subset, not an application checkout. The default bootstrap requires no private
download or sibling repository. Explicit `ISC_COMPONENT_LIB_DIR` /
`ISC_FUNCTIONS_DIR` overrides remain available for development and the old setup
chain. Regenerate support from its owner rather than editing copies. Bash and
Python 3 are needed for this library; project build/runtime requirements above
still apply.

For example, inspect IDs first, then use the same ID with either interface:

```bash
bash install.sh --list-components
bash install.sh --select models
bash install.sh --detect
bash install.sh --uninstall models
```
