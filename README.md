# Linux LM Studio Local Agents — LM Studio server installer

This repository is part of [Mt_stack](https://github.com/mikaeltorni/mt_stack), a collection of independent Linux setup projects.

Linux LM Studio Local Agents is an LM Studio server installer that runs a local OpenAI-compatible service and manages GGUF model selection for Ubuntu developers.

It installs [LM Studio](https://lmstudio.ai/), a desktop app for running AI models on your own computer, and keeps its server running in the background. Coding agents and editors can then use a local model through the same kind of API that OpenAI offers. GGUF is the file format of the models. It is for developers who want to download, start and switch local models without configuring each one by hand.

[![Last commit](https://img.shields.io/github/last-commit/mikaeltorni/linux_lmstudio_local_agents)](https://github.com/mikaeltorni/linux_lmstudio_local_agents/commits/master)
[![Commit activity](https://img.shields.io/github/commit-activity/m/mikaeltorni/linux_lmstudio_local_agents)](https://github.com/mikaeltorni/linux_lmstudio_local_agents/graphs/commit-activity)
[![Issues](https://img.shields.io/github/issues/mikaeltorni/linux_lmstudio_local_agents)](https://github.com/mikaeltorni/linux_lmstudio_local_agents/issues)

[Requirements](#requirements-for-the-lm-studio-server) · [Install](#install) · [Usage](#switch-gguf-models-and-check-the-server) · [Configuration](#configuration-and-environment-variables) · [FAQ](#frequently-asked-questions) · [MT Stack project guide](https://github.com/mikaeltorni/mt_stack#related-linux-setup-projects)

## Features

- Installs the LM Studio desktop app and its headless server, which needs no open window.
- Starts the server at login as `lmstudio-serve.service`, a systemd user service.
- Offers a menu to choose which GGUF models to download and which to load at startup.
- Switches the active model with one command, such as `qwen4-35b-a3b`.
- Resumes interrupted downloads in the background and checks pinned files by SHA-256.
- Downloads no model unless you ask for one.

It is an installer and model switcher for LM Studio. It is not a model, a chat interface, or an official LM Studio product.

## Requirements for the LM Studio server

| Need | Details |
| --- | --- |
| Operating system | Tested on Ubuntu 24.04.5 LTS (x86_64) with a desktop and systemd user session |
| Administrator access | Needed to install the desktop app and system packages; the server and models install without it |
| Internet connection | Downloads LM Studio, its headless server and your chosen models |
| Python 3 and Bash | Used by the installer |
| Rust `cargo` | Builds the model tools; the installer adds a pinned toolchain if it is missing |
| Node.js | Used to load the Qwen profile; the full install adds it |
| Graphics card | Optional for small models; the Qwen profile was fitted on a 24 GB RTX 4090 |

ARM64 has not been tested. On it you must supply the desktop app's checksum in `LMLA_APPIMAGE_SHA256`.

## Install

```bash
git clone https://github.com/mikaeltorni/linux_lmstudio_local_agents.git
cd linux_lmstudio_local_agents
sudo bash install.sh
```

A menu opens in a terminal. The desktop app goes to `/opt/lm-studio`; the server and models go to your own account. Without `sudo`, the installer skips the steps that need it and tells you which command to run.

Other ways to install:

```bash
# App and server only: no models, no questions
sudo bash install.sh --default

# Choose models in a menu and download them (LM Studio already installed)
bash install.sh --reconfigure models

# Install one model without the menu
LMLA_INSTALL_MODELS=qwen4-35b-a3b bash install.sh --select models
```

### Inspect the installer components

List the optional choices before installing:

```bash
bash install.sh --list-components
```

![Terminal output from the installer query, showing component IDs, labels and default states.](docs/component-catalog.png)

| Component | What it does | Default |
| --- | --- | --- |
| `models` | Choose models to install and load at startup, or add your own | off |
| `lm_studio_app` | Refresh the LM Studio desktop app | on |

The app, server and background service are the core. They are set up whatever you select.

### Install through Mt_stack

[Mt_stack](https://github.com/mikaeltorni/mt_stack) can install this project next to its other tools. Remove `--dry-run` after checking the preview:

```bash
git clone https://github.com/mikaeltorni/mt_stack.git
cd mt_stack
bash install.sh --select linux_lmstudio_local_agents --dry-run
```

### Verify, update and uninstall

```bash
bash install.sh --detect
systemctl --user status lmstudio-serve.service
```

`models` is reported as installed once LM Studio lists at least one local model, so it can read `absent` during a download.

To update, run `git pull` and then the install command again. To remove parts:

```bash
bash install.sh --uninstall models               # model list and commands; keeps downloaded files
sudo bash install.sh --uninstall lm_studio_app   # desktop app only; keeps models and the server
```

These two commands leave the background server in place. To remove everything, follow [remove the whole project](docs/configuration.md#remove-the-whole-project). All other flags are in the [installer reference](docs/configuration.md#installer-commands).

### What the installer changes

- With `sudo`: installs the Ubuntu packages `curl`, `unzip`, `wget`, `xdg-utils` and `nodejs`, puts the desktop app in `/opt/lm-studio` and adds the `/usr/local/bin/lm-studio` command.
- In your home folder: LM Studio's server in `~/.lmstudio`, helper commands in `~/.local/bin`, settings in `~/.config`, and a service that starts the server at login. The [full file list](docs/configuration.md#files-and-services) has every path.

The server starts during the install, so no restart is needed. If a new command such as `lmstudio-model` is not found, make sure `~/.local/bin` is on your `PATH`, then open a new terminal.

## Switch GGUF models and check the server

```bash
qwen4-35b-a3b                  # make an installed model the active one
lmstudio-model qwen4-35b-a3b   # the same, by profile name
lmstudio-model --restore     # load the last chosen model again
~/.lmstudio/bin/lms ps       # list loaded models
systemctl --user restart lmstudio-serve.service
```

The choice is remembered across restarts. The project ships two model profiles, both off by default:

| Profile | Best for | Download | Memory setup |
| --- | --- | --- | --- |
| `qwen4-35b-a3b` | Uncensored coding agents (Qwen4-35B-A3B Heretic v3), 131,072-token context | 28.1 GB (2 files) | Weights and cache on the graphics card; n-gram table stays on disk/RAM |
| `vibethinker` | Older editor autocomplete setups; command `vibethinker-1.5b` | 1.1 GB | Processor only |

You can add others from Hugging Face. The [model guide](docs/models.md) covers the menu, custom models and startup choices.

## Configuration and environment variables

All variables are optional.

| Variable | Default | What it does |
| --- | --- | --- |
| `LMLA_MAIN_MODEL` | unset | Model to use as the active one |
| `LMLA_USE_QWEN4_35B_A3B` | unset | Set to `1` to make Qwen4-35B-A3B active |
| `LMLA_USE_VIBETHINKER` | unset | Set to `1` to make VibeThinker active |
| `LMLA_INSTALL_MODELS` | unset | Models to install without the menu, separated by commas |
| `LMLA_ADD_MODELS` | unset | Models to add to an existing selection |
| `LMLA_APP_INSTALL_DIR` | `/opt/lm-studio` | Folder for the desktop app |
| `LMLA_BIN_DIR` | `~/.lmstudio/bin` | Folder containing LM Studio's `lms` command |

Server settings such as the graphics cards to use live in a file rather than in your shell. See the [server settings and full variable reference](docs/configuration.md).

## Frequently asked questions

### Can LM Studio start without choosing a model?

Yes. The core installer sets up the app and the server. Choosing a GGUF model is optional and has its own menu.

### How do I choose a GGUF model to load at startup?

Run `bash install.sh --reconfigure models`. Type a model's number to install it and `s` plus the number to load it at startup, then press Enter to apply.

### What can I enter in the model picker?

Enter a Hugging Face repository URL or an exact `owner/model@quant` name, where `quant` is the compression level. A direct link to a `.gguf` file also needs its SHA-256 checksum, which the menu cannot take; use the [environment variables for custom models](docs/models.md#add-a-custom-model-without-the-menu).

### How do model switch groups work?

Models in the same group replace each other when you switch. Ungrouped models are loaded in addition to the others. Loading fails if the graphics card runs out of memory.

### Which process serves the OpenAI-compatible endpoint?

LM Studio's own server does, started by `lmstudio-serve.service` in your user session. This project does not change the port, so LM Studio's own setting applies.

### Why is no model loaded?

A default install downloads none. Check `~/.lmstudio/bin/lms ls` for downloaded models, then `journalctl --user -u lmstudio-serve.service` for load errors. Large downloads continue in `lmstudio-model-download.service`.

## Related projects

- [Linux Codex and Claude Code setup](https://github.com/mikaeltorni/linux_codex_claude_code_setup) connects Qwen4-35B-A3B and custom models to coding agents.
- [Linux Programming Setup](https://github.com/mikaeltorni/linux_programming_setup) connects VibeThinker and custom models to editors.
- [Linux Agent Command Center](https://github.com/mikaeltorni/linux_agent_command_center) uses the running service.

None of them is required.

## Development and license

See the [development guide](docs/development.md) for code layout. Released under the [MIT License](LICENSE.md) without warranty; read the [disclaimer](DISCLAIMER.md) before relying on it.
