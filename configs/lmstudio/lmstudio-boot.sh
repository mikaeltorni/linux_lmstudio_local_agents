#!/usr/bin/env bash
# Read the LM Studio settings files, then start the server with lmstudio-boot.
# This stays in Bash because the settings files are shell code that must be sourced.
set -euo pipefail

for settings in \
  "$HOME/.config/lmstudio-local-agents/configs/lmstudio/defaults.sh" \
  "$HOME/.config/linux-programming-setup/lmstudio/autocomplete.env" \
  "$HOME/.config/lm-studio/serve.env"; do
  # shellcheck source=/dev/null
  if [ -f "$settings" ]; then . "$settings"; fi
done
LMLA_BIN_DIR="${LMLA_BIN_DIR:-$HOME/.lmstudio/bin}"
export PATH="${LMLA_BIN_DIR}:${HOME}/.local/bin:/usr/bin:/bin"
export LMLA_BIN_DIR LMLA_MAIN_MODEL LMLA_MODEL_CATALOG LMLA_SDK_LOADER NODE_BIN \
  LMLA_DAEMON_SETTLE_SECONDS LMLA_DAEMON_MAX_ATTEMPTS \
  LMLA_CUDA_VISIBLE_DEVICES LMLA_LLM_RUNTIME_ALIAS
exec "$(dirname "${BASH_SOURCE[0]}")/lmstudio-boot"
