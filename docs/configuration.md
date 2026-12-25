# LM Studio server settings, variables and installer reference

Reference for [Linux LM Studio Local Agents](../README.md). Models have their own [model guide](models.md).

## Change server settings

Some settings are fixed in [`configs/lmstudio/defaults.sh`](../configs/lmstudio/defaults.sh). The installer reads that file last, so setting them in your shell has no effect. Edit the file and run the installer again.

For a quick change, edit `~/.config/lm-studio/serve.env` and run `systemctl --user restart lmstudio-serve.service`. The next install rewrites that file.

| Setting in `defaults.sh` | Default | What it does |
| --- | --- | --- |
| `LMLA_CUDA_VISIBLE_DEVICES` | empty | NVIDIA cards the server may use, such as `0`; empty means all |
| `LMLA_LLM_RUNTIME_ALIAS` | `llama.cpp-linux-x86_64-nvidia-cuda12-avx2@2.89.0` | LM Studio engine selected at start |
| `LMLA_DAEMON_SETTLE_SECONDS` | `8` | Wait before models load |
| `LMLA_DAEMON_MAX_ATTEMPTS` | `12` | Readiness checks before giving up |
| `LMLA_DOWNLOAD_MODELS` | `1` | Set to `0` to skip model downloads |
| `LMLA_USER_SERVICE_NAME` | `lmstudio-serve.service` | Name of the server service |
| `LM_STUDIO_VERSION` | `0.4.21-2` | Desktop app version |

`LMLA_BOOT_CONTEXT`, `LMLA_BOOT_GPU`, `LMLA_BOOT_PARALLEL`, `LMLA_ENABLE_LOCAL_SERVICE` and `LMLA_SERVER_START_EXTRA` also appear there, but the current boot script does not use them. Set context size and graphics card use in the model's profile.

## Environment variables

These can be set in your shell when you run the installer or a model command. With `sudo`, put them after it: `sudo LMLA_APP_INSTALL_DIR=/data/lm-studio bash install.sh`.

### Model choice

| Variable | Default | What it does |
| --- | --- | --- |
| `LMLA_MAIN_MODEL` | unset | Active main model |
| `LMLA_USE_QWEN4_35B_A3B`, `LMLA_USE_VIBETHINKER` | unset | Make that model active; each profile can define its own `LMLA_USE_...` name |
| `LMLA_INSTALL_MODELS` | unset | Install exactly these profiles |
| `LMLA_ADD_MODELS` | unset | Add these profiles to the current selection |
| `LMLA_CONFIGURE_MODELS` | `0` | Set to `1` to open the model menu in a non-menu install |
| `LMLA_MODEL_SELECTION_JSON` | unset | Selection as JSON, for automation |
| `LMLA_DOWNLOAD_MODELS_SYNC` | `0` | Set to `1` to download before the installer returns |

Variables for adding your own model are in the [custom model section](models.md#add-a-custom-model-without-the-menu).

### Locations and downloads

| Variable | Default | What it does |
| --- | --- | --- |
| `LMLA_APP_INSTALL_DIR` | `/opt/lm-studio` | Desktop app folder; use the same value with `--detect` and `--uninstall` |
| `LMLA_APP_WRAPPER_PATH` | `/usr/local/bin/lm-studio` | Desktop app command |
| `LMLA_BIN_DIR` | `~/.lmstudio/bin` | Folder of the `lms` command |
| `LMLA_MODELS_DIR` | `~/.lmstudio/models` | Folder used by the background downloader |
| `LMLA_APPIMAGE_SHA256` | pinned on x86_64 | Desktop app checksum; required on ARM64 |
| `LMLA_DAEMON_INSTALLER_URL` | `https://lmstudio.ai/install.sh` | Source of the headless server installer |
| `LMLA_DAEMON_INSTALLER_SHA256` | pinned for the default URL | Required when you change the URL |
| `LMLA_DOWNLOAD_SERVICE_NAME` | `lmstudio-model-download.service` | Name of the download service |

### Tool paths for development

| Variable | Default | What it does |
| --- | --- | --- |
| `LMLA_CATALOG` | installed catalog | Catalog for the downloader |
| `LMLA_MODEL_CATALOG` | installed catalog | Catalog for the boot script |
| `LMLA_MODELS_CLI` | `~/.local/bin/lmstudio-models` | Catalog program |
| `LMLA_SDK_LOADER` | `~/.local/bin/lmstudio-sdk-loader.mjs` | Script that loads models through the SDK |
| `LMLA_SDK_PATH` | found automatically | LM Studio SDK file |
| `LMS_CLI` | `~/.lmstudio/bin/lms` | `lms` program for `lmstudio-model` |

The installer sets `LMLA_INTERACTIVE`, `LMLA_MODELS_CONFIGURED`, `LMLA_LIB_DIR` and `LMLA_CONFIG_DIR` itself. The pinned values `LMLA_DAEMON_VERSION`, `LMLA_DAEMON_INSTALLER_PIN_SHA256` and `LMLA_APPIMAGE_X64_SHA256` cannot be changed from the environment.

If a variable is already set in your shell files, `/etc/environment`, the user service environment or `90-lmstudio.conf`, the installer prints a notice.

## Files and services

| Path | Purpose |
| --- | --- |
| `~/.config/lmstudio-local-agents/configs/lmstudio/model-profiles.json` | Your model catalog |
| `~/.config/lm-studio/serve.env` | Server settings written by the installer |
| `~/.config/lm-studio/selected-model` | Last chosen model |
| `~/.config/systemd/user/lmstudio-serve.service` | Server service |
| `~/.config/systemd/user/lmstudio-model-download.service` | Download service |
| `~/.local/share/environment.d/90-lmstudio.conf` | `LMLA_MAIN_MODEL` for login sessions |
| `~/.local/bin/` | `lmstudio-model`, `lmstudio-models`, `lmstudio-boot.sh`, `lmstudio-boot`, `lmstudio-sdk-loader.mjs` and model commands |

## Installer commands

| Command | Behavior |
| --- | --- |
| `bash install.sh` | Open the menu in a terminal; otherwise use the default selection |
| `bash install.sh --help` | Show accepted options (`-h` also works) |
| `bash install.sh --list-components` | Print component IDs, labels and defaults |
| `bash install.sh --list-startup-components` | Print desktop app startup data for the Mt_stack menu |
| `bash install.sh --default` | Apply the components that are on by default |
| `bash install.sh --all` | Apply every component |
| `bash install.sh --select ID,...` | Apply exactly these; `--select ""` sets up only the core |
| `bash install.sh --reconfigure ID,...` | Apply these components again |
| `bash install.sh --uninstall ID,...` | Remove these components; `--uninstall ""` does nothing |
| `bash install.sh --detect` | Print `ID<TAB>installed` or `ID<TAB>absent` |
| `bash install.sh --export-selection` | Print the selection as JSON without applying it |
| `bash install.sh --config NAME` | Load `installation_configs/NAME` or a JSON path |
| `bash install.sh --auth` | Allow actions that need authentication |
| `bash install.sh --configure-component models` | Open the model menu |
| `bash install.sh --list-configurable-components` | List components with settings screens |
| `bash install.sh --list-select-configure-components` | List components configured on selection |
| `bash install.sh --list-component-config-values` | List editable settings and current values |

`--config=NAME`, `--select=ID,...`, `--reconfigure=ID,...`, `--uninstall=ID,...` and `--configure-component=ID` are equivalent forms. Unknown or duplicate IDs are rejected before anything changes.

In the menu, use the arrow keys to move, Space to select, Enter to apply and `q` or Escape to cancel. `r` marks an installed component for reapplying and `u` marks it for removal. Cancelling changes nothing, but settings screens may save their own choices when you accept them. In the Mt_stack menu, `S` on the app row starts the LM Studio window at login; this is off because the server does not need it.

Completed actions are recorded under `${XDG_STATE_HOME:-~/.local/state}/isc/receipts/`.

### Stop or disable the server

```bash
systemctl --user disable --now lmstudio-serve.service
```

Running the installer again turns it back on.

### Remove the whole project

Stop and remove the services first, because the helper commands are kept while the server service still exists:

```bash
systemctl --user disable --now lmstudio-serve.service
systemctl --user stop lmstudio-model-download.service
rm -f ~/.config/systemd/user/lmstudio-serve.service ~/.config/systemd/user/lmstudio-model-download.service
rm -f ~/.config/lm-studio/serve.env
systemctl --user daemon-reload
bash install.sh --uninstall models
sudo bash install.sh --uninstall lm_studio_app
```

An error about a service that is not loaded is harmless. Ubuntu packages stay installed because other programs may use them.

LM Studio itself, its settings and your downloaded models remain in `~/.lmstudio`. Delete that folder only if you no longer want any of them; this cannot be undone.

## Installer log

The installer writes details to `.log/installer_components.log` inside the project folder. These variables change that:

| Variable | Default | What it does |
| --- | --- | --- |
| `ISC_LOG_DIR` | `.log` in the project folder | Folder for the log |
| `ISC_LOG_NAME` | `installer_components.log` | Log file name |
| `ISC_LOG_LEVEL` | `debug` | Least important messages to keep: `verbose`, `debug`, `info`, `warn` or `error` |

## Download safety

The desktop app and the headless server installer are checked against pinned SHA-256 values before they run. The headless server is pinned to version `0.1.6-1`. The desktop app is unpacked and checked in a temporary folder first, so a failed download cannot leave a broken `/opt/lm-studio`. The installer refuses to delete an app folder that it did not create.

Each install also checks that `~/.lmstudio/bin/lms` runs, and repairs it with the official installer if it does not.
