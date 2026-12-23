# LM Studio server installer: development guide

Developer notes for [Linux LM Studio Local Agents](../README.md). See also the [settings reference](configuration.md) and the [model guide](models.md).

## Code layout

| Path | Responsibility |
| --- | --- |
| `install.sh`, `scripts/install_standalone.sh` | Installer entry points |
| `installer/components.sh` | Component list and required core |
| `lib/lm_studio.sh` | App, headless server and service installation |
| `lib/lm_studio_models.sh` | Model selection and downloads |
| `configs/lmstudio/` | Defaults, boot script and shipped catalog |
| `src/bin/lmstudio-model.rs` | Switches the main model |
| `src/main.rs` | Catalog program, installed as `lmstudio-models` |
| `src/menu.rs`, `src/bin/lmstudio-install-menu.rs` | Model menu |
| `src/bin/lmstudio-snippets.rs` | Installer helper |
| `scripts/lmstudio_sdk_loader.mjs` | Loads models through the LM Studio SDK |
| `scripts/lmstudio_models.py`, `scripts/lmstudio_custom_profiles.py`, `scripts/lmstudio_model_selector.py`, `scripts/lmstudio_install_menu.py` | Python versions kept as a tested reference for the Rust tools |

`lmstudio-snippets` accepts `selection-from-ids`, `additive-selection`, `switch-commands`, `stale-commands` and `resolve-load-key`. `lmstudio-install-menu --catalog PATH` reads a catalog and writes the selection as JSON.

## Model catalog fields

| Field | Meaning |
| --- | --- |
| `switch_env_var` | Variable that makes this the main model |
| `default_install` | Selected in a non-interactive install |
| `default_keep_on` | Stays loaded next to the main model |
| `default_main` | Main model when nothing else is chosen |
| `default_startup` | Loaded at startup |

The catalog's own `lms_load_option_reference` section explains the loading options.

## Run the tests

```bash
cargo test
python3 -m pytest tests
```

## Shared installer files

`.installer-support/` is a licensed copy of the shared component menu from `linux_installation_scripts_functions`. `manifest.json` records its origin and SHA-256 hashes, and its `LICENSE.md` keeps the MIT grant. Regenerate these files from their source instead of editing them. They need no private repository or credentials.

`ISC_COMPONENT_LIB_DIR` and `ISC_FUNCTIONS_DIR` point the installer at a development copy of that library.
