# GGUF model guide for the LM Studio server

How [Linux LM Studio Local Agents](../README.md) installs, starts and switches models.

## Terms

- **Profile:** the saved settings for one model, such as its download link and context size.
- **Catalog:** the file holding all profiles. Your copy is `~/.config/lmstudio-local-agents/configs/lmstudio/model-profiles.json`; the shipped one is [`configs/lmstudio/model-profiles.json`](../configs/lmstudio/model-profiles.json).
- **Main model:** the one active model that you switch.
- **Keep-on model:** a model that stays loaded next to the main one, such as an autocomplete model.

## Choose models in the menu

Run `bash install.sh --reconfigure models` in a terminal to choose models and apply the choice. To save a choice without downloading, run `bash install.sh --configure-component models`, or highlight `models` in the component menu and press the right arrow.

| Input | Action |
| --- | --- |
| `3` | Install or skip model 3 |
| `s3` | Load model 3 at startup, or stop doing so |
| `a` | Add a Hugging Face URL or an `owner/model@quant` name |
| `e3` | Edit the environment variable that activates model 3 |
| `g3` | Set the group for model 3; `0` means ungrouped |
| `all` / `none` | Select or clear every model |
| Enter | Finish and save |

A model that you install without startup is downloaded and can be switched to, but is not loaded at login.

Models in one group replace each other. Ungrouped models are added, and LM Studio reports an error if memory runs out.

## How the active model is chosen

1. The first model whose own variable, such as `LMLA_USE_QWEN4_35B_A3B`, is set to a true value
2. The model named by `LMLA_MAIN_MODEL`
3. The model last chosen with a switch command, when neither variable is set
4. The catalog's default main model

At login, this choice replaces the model set to start. If no such model is set to start, only a true switch variable loads one. Keep-on models load in addition. The last choice is stored in `~/.config/lm-studio/selected-model`.

## Install models without the menu

```bash
LMLA_INSTALL_MODELS=qwen4-35b-a3b,vibethinker bash install.sh --select models
```

Without that variable, `--select models` applies the catalog as it is. The shipped catalog selects no models, so nothing downloads.

## Shipped profiles

| Profile | Model | Shipped settings |
| --- | --- | --- |
| `qwen4-35b-a3b` | Qwen4-35B-A3B Uncensored Heretic v3, GSQ-RCO-IQ3_S (MTP) | Not installed, not started, default main model; 131,072-token context, weights and cache on the graphics card |
| `vibethinker` | VibeThinker 1.5B, Q4_K_M | Not installed, not started; 8,192-token context, on the processor |

### Qwen4-35B-A3B

- The API name stays `qwen4-35b-a3b`, mapped to LM Studio's indexed `qwen4-35b-a3b-uncensored-heretic-v3` key.
- It ships as two SHA-256-pinned GGUF files (16.6 GB model weights + 11.5 GB n-gram table). The downloader fetches and verifies both files automatically.
- It loads through LM Studio's JavaScript SDK, using `lmstudio-sdk-loader.mjs` and Node.js, because `lms load` has no options for conversation-cache compression, context checkpoints, or turning off the strict VRAM cap and memory lock so the n-gram table stays lazily memory-mapped instead of spilling layers to the processor.
- It uses native multi-token prediction (MTP) and never unloads when idle.
- On a 24 GB RTX 4090, all transformer layers plus a 131,072-token Q8 conversation cache fit in graphics memory (~21.9 GiB used), leaving ~2 GiB free for the desktop.

### VibeThinker

This profile is kept for older Continue autocomplete setups. It is no longer downloaded, kept loaded or started by default.

Catalogs from older versions adopt these defaults once. Later choices of yours are kept on update.

## Downloads

Selected models download in the background through `lmstudio-model-download.service`. It resumes partial files and runs again at each login until the files are complete. Set `LMLA_DOWNLOAD_MODELS_SYNC=1` to make the installer wait instead.

- Files with a direct link must have a SHA-256 checksum. A file that does not match is deleted and not installed.
- Hugging Face repository names go through LM Studio's own `lms get` downloader.
- Direct files are saved as `owner/repo/file.gguf` under `~/.lmstudio/models`, the layout LM Studio reads. If you added a custom model with an old version, select it again to correct its path. The file stays on disk.

## Add a custom model without the menu

```bash
LMLA_ADD_CUSTOM_MODEL=1 \
LMLA_CUSTOM_MODEL_NAME="My model" \
LMLA_CUSTOM_MODEL_KEY="my-model" \
LMLA_CUSTOM_MODEL_URL="https://huggingface.co/OWNER/REPO/resolve/main/FILE.gguf" \
LMLA_CUSTOM_MODEL_SHA256="64-character-checksum" \
bash install.sh --select models
```

| Variable | Needed | What it does |
| --- | --- | --- |
| `LMLA_ADD_CUSTOM_MODEL` | yes | Set to `1` to add the model described below |
| `LMLA_CUSTOM_MODEL_NAME` | yes | Display name |
| `LMLA_CUSTOM_MODEL_KEY` | yes | Name LM Studio uses for the model |
| `LMLA_CUSTOM_MODEL_URL` | for direct files | Download link |
| `LMLA_CUSTOM_MODEL_SHA256` | with a link | Checksum of the file |
| `LMLA_CUSTOM_MODEL_SOURCE` | instead of a link | Hugging Face repository or `owner/model@quant` name |
| `LMLA_CUSTOM_MODEL_SWITCH_ENV_VAR` | no | Variable that activates the model; may be empty for keep-on models |
| `LMLA_CUSTOM_MODEL_ROLE` | no | `main` (default) or `keep-on` |

## Model commands

| Command | What it does |
| --- | --- |
| `qwen4-35b-a3b`, `vibethinker-1.5b` | Switch to that model; created for installed models |
| `lmstudio-model PROFILE` | Switch the main model, remember it and print its key |
| `lmstudio-model --restore` | Load the remembered model |
| `lmstudio-models COMMAND --catalog PATH` | Read or edit the catalog; used by the installer and services |

`lmstudio-model` also accepts `--catalog PATH` and `--state-file PATH`. `LMS_CLI` overrides the `lms` program it calls.

`lmstudio-models` accepts `active-main`, `keep-on`, `boot-load`, `download-list`, `default-plan`, `apply-selection`, `custom-selection`, `profile-from-source` and `upgrade-catalog`. Its options are `--catalog`, `--shipped-catalog`, `--selection`, `--name`, `--model-key`, `--download-url`, `--source`, `--sha256`, `--switch-env-var` and `--role`.
