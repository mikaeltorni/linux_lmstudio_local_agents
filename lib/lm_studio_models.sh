#!/usr/bin/env bash
# lm_studio_models.sh - select, download and expose the local models.
# Sourced by lm_studio.sh, which supplies the shared lmla_* paths and helpers.

# lmla_selection_from_ids — build a selection payload from a comma/space list of
# model ids (the LMLA_INSTALL_MODELS consumer path, e.g. linux_programming_setup
# requesting only vibethinker). Autostart follows each model's shipped
# default_keep_on/default_main flags so a consumer subset boots like the default.
lmla_snippets() {
  if [ ! -x "$LMLA_DIR/target/release/lmstudio-snippets" ]; then
    lmla_build_models_cli || return 1
  fi
  printf '%s\n' "$LMLA_DIR/target/release/lmstudio-snippets"
}

lmla_selection_from_ids() {
  "$(lmla_snippets)" selection-from-ids "$LMLA_CONFIG_DIR/model-profiles.json" "$1"
}

# lmla_additive_selection_from_ids — build a selection payload by adding model
# ids to the user's existing catalog without dropping already selected or custom
# models. This is the consumer path for repositories that own default local
# models (ACC's Qwen4-35B-A3B and programming setup's vibethinker).
lmla_additive_selection_from_ids() {
  local existing_catalog="$1" requested_ids="$2"
  local requested_main="${3:-}"
  local base_catalog="$LMLA_CONFIG_DIR/model-profiles.json"
  "$(lmla_snippets)" additive-selection "$base_catalog" "$existing_catalog" "$requested_ids" "$requested_main"
}

# lmla_custom_selection_from_env — build an additive selection for a custom
# consumer model. Values are process arguments, so names and URLs are never
# evaluated as shell code. Fail closed: a custom model downloaded from a direct
# http(s) URL must carry a sha256 pin (LMLA_CUSTOM_MODEL_SHA256); Hugging
# Face repo URLs (LMLA_CUSTOM_MODEL_SOURCE, served through `lms get`) keep
# their existing behavior.
lmla_custom_selection_from_env() {
  local custom_url="${LMLA_CUSTOM_MODEL_URL:-}"
  local custom_sha256="${LMLA_CUSTOM_MODEL_SHA256:-}"
  case "$custom_url" in
    http://*|https://*)
      if [ -z "$custom_sha256" ]; then
        msg "Refusing custom model from $custom_url: LMLA_CUSTOM_MODEL_SHA256 is empty (custom http(s) downloads require a sha256 pin)"
        printf '1\n' >&2
        return 1
      fi
      ;;
  esac
  local -a args=(
    custom-selection
    --catalog "$(lmla_target_catalog)"
    --name "${LMLA_CUSTOM_MODEL_NAME:-}"
    --model-key "${LMLA_CUSTOM_MODEL_KEY:-}"
    --download-url "${LMLA_CUSTOM_MODEL_URL:-}"
    --source "${LMLA_CUSTOM_MODEL_SOURCE:-}"
    --sha256 "${LMLA_CUSTOM_MODEL_SHA256:-}"
    --role "${LMLA_CUSTOM_MODEL_ROLE:-main}"
  )
  if [[ ${LMLA_CUSTOM_MODEL_SWITCH_ENV_VAR+x} ]]; then
    args+=(--switch-env-var "$LMLA_CUSTOM_MODEL_SWITCH_ENV_VAR")
  fi
  "$(lmla_models_cli)" "${args[@]}"
}

# lmla_run_install_menu — run the interactive per-model selection menu on the
# controlling terminal and print the resulting selection JSON to stdout.
lmla_run_install_menu() {
  local out menu_catalog
  out="$(mktemp)"
  menu_catalog="$(lmla_target_catalog)"
  [ -f "$menu_catalog" ] || menu_catalog="$LMLA_CONFIG_DIR/model-profiles.json"
  "$LMLA_DIR/target/release/lmstudio-install-menu" \
    --catalog "$menu_catalog" --out "$out" \
    <>/dev/tty >/dev/tty 2>&1 || true
  cat "$out"
  rm -f "$out"
}

# configure_models — open the repository-owned model detail screen and persist
# its selection without downloading anything. Invoked by RIGHT from both the
# standalone and aggregate component menus. LMLA_MODEL_SELECTION_JSON provides
# a deterministic non-TTY path for tests and automation.
configure_models() {
  local selection="${LMLA_MODEL_SELECTION_JSON:-}"
  lmla_install_assets
  if [ -z "$selection" ]; then
    if [ ! -t 0 ] || [ ! -t 1 ]; then
      log "error" "model detail configuration requires a TTY or LMLA_MODEL_SELECTION_JSON"
      return 2
    fi
    selection="$(lmla_run_install_menu)"
  fi
  [ -n "$selection" ] || return 1
  lmla_write_selected_catalog_from "$selection" "$(lmla_target_catalog)"
  LMLA_MODELS_CONFIGURED=1
  export LMLA_MODELS_CONFIGURED
  log "info" "Saved LM Studio model detail selection without starting downloads"
}

# lmla_write_selected_catalog — render a customized catalog from the shipped
# registry + a selection payload (JSON on $1) and install it as the user's
# catalog, so downloads, boot-load, and switch commands all follow the choices.
lmla_write_selected_catalog_from() {
  local selection="$1" base_catalog="$2" catalog_dst read_catalog tmp_catalog=""
  catalog_dst="$(lmla_target_catalog)"
  read_catalog="$base_catalog"
  if [ "$base_catalog" = "$catalog_dst" ]; then
    tmp_catalog="$(mktemp)"
    cp "$base_catalog" "$tmp_catalog"
    read_catalog="$tmp_catalog"
  fi
  run_as_target mkdir -p "$(dirname "$catalog_dst")"
  printf '%s' "$selection" \
    | "$(lmla_models_cli)" apply-selection \
        --catalog "$read_catalog" \
    | run_as_target tee "$catalog_dst" >/dev/null
  if [ -n "$tmp_catalog" ]; then
    rm -f "$tmp_catalog"
  fi
}

# lmla_write_selected_catalog — render a customized catalog from the shipped
# registry + selection payload.
lmla_write_selected_catalog() {
  lmla_write_selected_catalog_from "$1" "$LMLA_CONFIG_DIR/model-profiles.json"
}

# lmla_download_models - download the selected models before returning.
# LMLA_DOWNLOAD_MODELS=0 skips it. Pinned files are verified before use, and an
# unpinned http(s) file (a custom model without LMLA_CUSTOM_MODEL_SHA256) is refused.
# Parameters: none.
# Returns: zero when every selected model is present, otherwise nonzero.
lmla_download_models() {
  printf 'parameters=none\n' >&2
  local status=0
  if [ "${LMLA_DOWNLOAD_MODELS:-1}" = "1" ]; then
    run_as_target env HOME="$TARGET_HOME" LMLA_CATALOG="$(lmla_target_catalog)" \
      LMLA_MODELS_DIR="$TARGET_HOME/.lmstudio/models" LMLA_INSTALL_MODELS="${LMLA_INSTALL_MODELS:-}" \
      "$LMLA_DIR/target/release/lmstudio-download-models" --strict || status=$?
  else
    msg "Skipping model downloads (LMLA_DOWNLOAD_MODELS=0)"
  fi
  printf '%s\n' "$status" >&2
  return "$status"
}

# lmla_install_model_download_service — install the resumable background download
# command and a systemd --user oneshot unit that runs it on every login. Selected
# models can be many gigabytes; downloading them inline blocks the master
# installer (and every repository sequenced after it) for the entire transfer,
# so a clean install never reaches the later components. Running the download as
# a detached, login-resumed service lets the installer return immediately while
# the model finishes in the background and survives reboots until present.
lmla_install_model_download_service() {
  local bin_dir unit_dir service
  bin_dir="$(lmla_bin_dir)"
  unit_dir="$TARGET_HOME/.config/systemd/user"
  service="${LMLA_DOWNLOAD_SERVICE_NAME:-lmstudio-model-download.service}"
  run_as_target install -D -m 0755 "$LMLA_DIR/target/release/lmstudio-download-models" \
    "$bin_dir/lmstudio-download-models"
  run_as_target mkdir -p "$unit_dir"
  run_as_target tee "$unit_dir/$service" >/dev/null <<EOF
[Unit]
Description=Resumable background download of selected LM Studio models
After=default.target
[Service]
Type=oneshot
ExecStart=$bin_dir/lmstudio-download-models
[Install]
WantedBy=default.target
EOF
  reload_systemd_daemon || log "warn" "systemctl daemon-reload failed, continuing."
  enable_systemd_service "$service" || log "warn" "enabling $service failed, continuing."
}

# lmla_remove_model_download_service - stop background downloads and remove their command.
# Without this, a removed models component would keep downloading at every login.
# Parameters: none. Returns: zero.
lmla_remove_model_download_service() {
  printf 'parameters=none\n' >&2
  local service="${LMLA_DOWNLOAD_SERVICE_NAME:-lmstudio-model-download.service}"
  run_as_target systemctl --user disable --now "$service" 2>/dev/null || true
  run_as_target rm -f "$TARGET_HOME/.config/systemd/user/$service" "$(lmla_bin_dir)/lmstudio-download-models"
  run_as_target systemctl --user daemon-reload 2>/dev/null || true
  printf '0\n' >&2
}

# Reload the updated catalog in a background download pass. Partial files
# let a restarted job resume an interrupted transfer.
# Parameters: none.
# Returns: zero after requesting the download and reporting its status.
lmla_start_background_model_download() {
  printf 'parameters=none\n' >&2
  local service="${LMLA_DOWNLOAD_SERVICE_NAME:-lmstudio-model-download.service}"
  lmla_install_model_download_service
  run_as_target systemctl --user restart --no-block "$service" 2>/dev/null \
    || log "warn" "could not restart $service now; it will run on the next login."
  msg "Selected models download in the background (resumes on each login until complete)."
  printf '0\n' >&2
  return 0
}

# lmla_install_switch_commands — generate a small command per model that switches
# the active main model to it (e.g. `qwen4-35b-a3b` or `vibethinker`).
lmla_install_switch_commands() {
  local catalog bin_dir
  catalog="$(lmla_target_catalog)"
  bin_dir="$(lmla_bin_dir)"
  while IFS=$'\t' read -r command_name profile_id; do
    [ -n "$command_name" ] || continue
    run_as_target tee "$bin_dir/$command_name" >/dev/null <<EOF
#!/usr/bin/env bash
# Switch the active LM Studio main model to $profile_id.
exec "$bin_dir/lmstudio-model" "$profile_id" "\$@"
EOF
    run_as_target chmod 0755 "$bin_dir/$command_name"
  done < <("$(lmla_snippets)" switch-commands "$catalog")

  while IFS=$'\t' read -r command_name profile_id; do
    [ -n "$command_name" ] || continue
    case "$command_name" in
      */*|.|..) continue ;;
    esac
    expected=$(printf '%s\n' '#!/usr/bin/env bash' "# Switch the active LM Studio main model to ${profile_id}." "exec \"${bin_dir}/lmstudio-model\" \"${profile_id}\" \"\$@\"")
    if run_as_target cmp -s "$bin_dir/$command_name" <(printf '%s\n' "$expected"); then
      run_as_target rm -f "$bin_dir/$command_name"
    fi
  done < <("$(lmla_snippets)" stale-commands "$catalog")
}

# install_models — component entry: assets, per-model selection, downloads, and
# switch commands. The selection comes from (in order): an explicit
# LMLA_INSTALL_MODELS id list (consumer path), the interactive menu on a real
# terminal, or — when neither applies — the shipped defaults already in the
# catalog. The chosen selection is written into the user's catalog so downloads,
# boot-load, and switch commands all follow it.
install_models() {
  msg "Installing LM Studio models and tools"
  local catalog_existed=0
  [ -f "$(lmla_target_catalog)" ] && catalog_existed=1
  lmla_install_assets
  if [ "$catalog_existed" = "0" ] \
    && { [ -n "${LMLA_ADD_MODELS:-}" ] || [ "${LMLA_ADD_CUSTOM_MODEL:-0}" = "1" ]; }; then
    lmla_write_selected_catalog '{"selected_ids":[],"autostart_ids":[]}'
  fi
  local selection=""
  if [ -n "${LMLA_INSTALL_MODELS:-}" ]; then
    selection="$(lmla_selection_from_ids "$LMLA_INSTALL_MODELS")"
  elif [ "${LMLA_ADD_CUSTOM_MODEL:-0}" = "1" ]; then
    selection="$(lmla_custom_selection_from_env)"
  elif [ -n "${LMLA_ADD_MODELS:-}" ]; then
    selection="$(lmla_additive_selection_from_ids "$(lmla_target_catalog)" "$LMLA_ADD_MODELS" "${LMLA_MAIN_MODEL:-}")"
  elif [ "${LMLA_MODELS_CONFIGURED:-0}" != "1" ] \
    && { [ "${LMLA_INTERACTIVE:-0}" = "1" ] || [ "${LMLA_CONFIGURE_MODELS:-0}" = "1" ]; } \
    && [ -t 0 ] && [ -t 1 ]; then
    selection="$(lmla_run_install_menu)"
  fi
  if [ -n "$selection" ]; then
    if { [ -n "${LMLA_ADD_MODELS:-}" ] || [ "${LMLA_ADD_CUSTOM_MODEL:-0}" = "1" ]; } \
      && [ -z "${LMLA_INSTALL_MODELS:-}" ] && [ -f "$(lmla_target_catalog)" ]; then
      lmla_write_selected_catalog_from "$selection" "$(lmla_target_catalog)"
    elif [ "${LMLA_CONFIGURE_MODELS:-0}" = "1" ] && [ -f "$(lmla_target_catalog)" ]; then
      lmla_write_selected_catalog_from "$selection" "$(lmla_target_catalog)"
    else
      lmla_write_selected_catalog "$selection"
    fi
  fi
  # Downloads run in the background by default so a multi-GB model never blocks
  # the master installer (and the repositories sequenced after it). Set
  # LMLA_DOWNLOAD_MODELS_SYNC=1 to download inline instead (tests, or a
  # standalone run that wants to block until the weights are present).
  if [ "${LMLA_DOWNLOAD_MODELS:-1}" = "1" ] \
    && [ "${LMLA_DOWNLOAD_MODELS_SYNC:-0}" != "1" ]; then
    lmla_start_background_model_download
  else
    lmla_download_models
  fi
  lmla_install_switch_commands
}
