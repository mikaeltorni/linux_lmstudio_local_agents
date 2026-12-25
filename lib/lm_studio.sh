#!/usr/bin/env bash
# lm_studio.sh — LM Studio install + local-agent serving for the standalone
# linux_lmstudio_local_agents repository.
#
# Component entry points (see installer/components.sh):
#   - install_lm_studio_app(): download/extract the LM Studio AppImage + CLI (root).
#   - install_models(): install model tools/assets, download selected models, and
#     generate per-model switch commands.
#   - configure_serving(): write serve.env, the boot script, and the
#     lmstudio-serve.service user service, then enable/start it.
#
# Sourced by scripts/install_standalone.sh after the shared helpers (msg,
# run_as_target, apt_install, need_cmd, note_sudo_required, systemd helpers,
# TARGET_USER, TARGET_HOME).

LMLA_LIB_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
LMLA_DIR="$(cd "$LMLA_LIB_DIR/.." && pwd)"
LMLA_CONFIG_DIR="$LMLA_DIR/configs/lmstudio"

# Model selection, download and switch commands live in their own module; resolve
# symlinks because consumers may link only this entry file.
# shellcheck source=lib/lm_studio_models.sh
source "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/lm_studio_models.sh"

# --- Security pins (plain constants, fail closed) ---------------------------
# These are assigned unconditionally when this library is sourced, so an empty
# or hostile environment variable can never weaken or disable verification.
# sha256 of https://lmstudio.ai/install.sh, the official LM Studio daemon
# installer that install_lmstudio_daemon downloads and executes.
LMLA_DAEMON_INSTALLER_PIN_SHA256="43594cd6f56830e8e7d90cb5b179244e4e14f5d9020fed860998ea9a23286c64"
# sha256 of the pinned rustup-init 1.29.3 bootstrap binaries per architecture.
RUSTUP_INIT_X86_64_SHA256="b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55"
RUSTUP_INIT_AARCH64_SHA256="9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282"
# sha256 of the pinned LM Studio x64 AppImage for LM_STUDIO_VERSION.
LMLA_APPIMAGE_X64_SHA256="1014376d89d668c3814cd20e2b146a076146760ded1ef07b968fb61c58ded355"
# Daemon (llmster) release the pinned installer must itself pin (APP_VERSION).
LMLA_DAEMON_VERSION="0.1.6-1"

# Installed-asset locations on the target user's machine.
lmla_target_config_dir() { printf '%s\n' "$TARGET_HOME/.config/lmstudio-local-agents/configs/lmstudio"; }
lmla_target_catalog() { printf '%s\n' "$(lmla_target_config_dir)/model-profiles.json"; }
lmla_bin_dir() { printf '%s\n' "$TARGET_HOME/.local/bin"; }

# lmla_env_var_notice - print a notice when an owned LMLA_* variable is already
# defined in the user's system (current environment, shell rc files,
# /etc/environment, or the systemd user environment), since the installer
# writes/reads these values into serve.env, environment.d, and the user unit.
# Parameters: $1 - variable name. Returns: 0 always.
lmla_env_var_notice() {
  local var="$1" where="" value=""
  if [ -n "${!var+x}" ]; then
    where="current environment"; value="${!var}"
  else
    local rc_file
    for rc_file in "$TARGET_HOME/.bashrc" "$TARGET_HOME/.profile" "$TARGET_HOME/.zshrc" /etc/environment; do
      if [ -f "$rc_file" ] && grep -qsE "^[[:space:]]*(export[[:space:]]+)?${var}=" "$rc_file"; then
        where="$rc_file"
        value="$(grep -sE "^[[:space:]]*(export[[:space:]]+)?${var}=" "$rc_file" | tail -n1 | cut -d= -f2-)"
        value="${value//\"/}"; value="${value//\'/}"
        break
      fi
    done
    if [ -z "$where" ] && command -v systemctl >/dev/null 2>&1; then
      value="$(systemctl --user show-environment 2>/dev/null | sed -n "s/^${var}=//p" | tail -n1)"
      if [ -n "$value" ]; then
        where="systemctl --user show-environment"
      fi
    fi
    if [ -z "$where" ] && [ -f "$TARGET_HOME/.local/share/environment.d/90-lmstudio.conf" ]; then
      value="$(grep -sE "^${var}=" "$TARGET_HOME/.local/share/environment.d/90-lmstudio.conf" | tail -n1 | cut -d= -f2-)"
      if grep -qsE "^${var}=" "$TARGET_HOME/.local/share/environment.d/90-lmstudio.conf"; then
        where="$TARGET_HOME/.local/share/environment.d/90-lmstudio.conf"
      fi
    fi
  fi
  if [ -n "$where" ]; then
    msg "Notice: $var already exists in $where ($var=$value) - the installer will keep/overwrite it as documented"
  fi
  return 0
}

# lmla_env_notices - report every owned LMLA_* knob already present in the
# user's system before the installer writes serve.env / environment.d.
# Parameters: none. Returns: 0 always.
lmla_env_notices() {
  local var
  for var in LMLA_APP_INSTALL_DIR LMLA_APP_WRAPPER_PATH LMLA_APPIMAGE_SHA256 \
    LMLA_APPIMAGE_X64_SHA256 LMLA_DAEMON_INSTALLER_URL LMLA_DAEMON_INSTALLER_SHA256 \
    LMLA_DAEMON_INSTALLER_PIN_SHA256 LMLA_DAEMON_VERSION LMLA_BIN_DIR \
    LMLA_MODELS_DIR LMLA_DOWNLOAD_MODELS LMLA_DOWNLOAD_MODELS_SYNC \
    LMLA_DOWNLOAD_SERVICE_NAME LMLA_DAEMON_SETTLE_SECONDS LMLA_DAEMON_MAX_ATTEMPTS \
    LMLA_ENABLE_LOCAL_SERVICE LMLA_USER_SERVICE_NAME LMLA_CUDA_VISIBLE_DEVICES \
    LMLA_LLM_RUNTIME_ALIAS LMLA_SERVER_START_EXTRA LMLA_BOOT_CONTEXT LMLA_BOOT_GPU \
    LMLA_BOOT_PARALLEL LMLA_MAIN_MODEL LMLA_MODEL_CATALOG LMLA_INSTALL_MODELS \
    LMLA_ADD_MODELS LMLA_ADD_CUSTOM_MODEL LMLA_CUSTOM_MODEL_NAME LMLA_CUSTOM_MODEL_KEY \
    LMLA_CUSTOM_MODEL_URL LMLA_CUSTOM_MODEL_SHA256 LMLA_CUSTOM_MODEL_SOURCE \
    LMLA_CUSTOM_MODEL_ROLE LMLA_CUSTOM_MODEL_SWITCH_ENV_VAR LMLA_SDK_LOADER \
    LMLA_SDK_PATH LMLA_MODELS_CLI LMLA_CATALOG \
    LMLA_MODEL_SELECTION_JSON LMLA_INTERACTIVE; do
    lmla_env_var_notice "$var"
  done
  return 0
}

# Build lmstudio-models in the source checkout.
# run_as_target rewrites HOME, which hides an existing rustup toolchain, so the
# invoker's cargo is preferred. Rust is bootstrapped into TARGET_HOME only when
# cargo is not already on PATH.
# Parameters: none; reads the installer's source path and Cargo environment.
# Returns: zero for an available model CLI or successful build, otherwise the failure status.
lmla_build_models_cli() {
  printf 'parameters=none\n' >&2
  local status=0
  if [ -n "${LMLA_MODELS_CLI:-}" ] && [ -x "$LMLA_MODELS_CLI" ]; then
    printf '0\n' >&2
    return 0
  fi
  if command -v cargo >/dev/null 2>&1; then
    env CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" \
      cargo build --manifest-path "$LMLA_DIR/Cargo.toml" --locked --release || status=$?
    printf '%s\n' "$status" >&2
    return "$status"
  fi
  local build_path bootstrap
  build_path="$TARGET_HOME/.cargo/bin:$PATH"
  if ! run_as_target env PATH="$build_path" CARGO_HOME="$TARGET_HOME/.cargo" \
      RUSTUP_HOME="$TARGET_HOME/.rustup" sh -c 'command -v cargo >/dev/null'; then
    # Pinned rustup-init bootstrap (fail closed): the binary is downloaded to a
    # file first, its sha256 is verified against the pinned per-arch constant,
    # and only then is it executed — never fetched and piped into a shell.
    local rustup_arch="x86_64-unknown-linux-gnu" rustup_sha256="$RUSTUP_INIT_X86_64_SHA256"
    if [ "$(dpkg --print-architecture 2>/dev/null || true)" = "arm64" ]; then
      rustup_arch="aarch64-unknown-linux-gnu"
      rustup_sha256="$RUSTUP_INIT_AARCH64_SHA256"
    fi
    if ! [[ "$rustup_sha256" =~ ^[A-Fa-f0-9]{64}$ ]]; then
      msg "No pinned rustup-init sha256 for $rustup_arch; refusing to bootstrap rust unverified"
      printf '1\n' >&2
      return 1
    fi
    bootstrap=$(mktemp)
    curl --proto '=https' --tlsv1.2 -fsSL \
      "https://static.rust-lang.org/rustup/archive/1.29.3/${rustup_arch}/rustup-init" \
      -o "$bootstrap"
    chmod 755 "$bootstrap"
    if ! printf '%s  %s\n' "$rustup_sha256" "$bootstrap" | sha256sum --check --status; then
      msg "rustup-init sha256 mismatch; refusing to execute the unverified bootstrap"
      rm -f "$bootstrap"
      printf '1\n' >&2
      return 1
    fi
    if ! run_as_target env CARGO_HOME="$TARGET_HOME/.cargo" RUSTUP_HOME="$TARGET_HOME/.rustup" \
        "$bootstrap" -y --profile minimal --no-modify-path; then
      rm -f "$bootstrap"
      printf '1\n' >&2
      return 1
    fi
    rm -f "$bootstrap"
  fi
  run_as_target env PATH="$build_path" CARGO_HOME="$TARGET_HOME/.cargo" \
    RUSTUP_HOME="$TARGET_HOME/.rustup" \
    cargo build --manifest-path "$LMLA_DIR/Cargo.toml" --locked --release || status=$?
  printf '%s\n' "$status" >&2
  return "$status"
}

lmla_models_cli() {
  if [ -n "${LMLA_MODELS_CLI:-}" ]; then
    printf '%s\n' "$LMLA_MODELS_CLI"
    return
  fi
  if [ ! -x "$LMLA_DIR/target/release/lmstudio-models" ]; then
    lmla_build_models_cli || return 1
  fi
  printf '%s\n' "$LMLA_DIR/target/release/lmstudio-models"
}

# lmla_appimage_url_arch - AppImage download architecture for this host.
# Parameters: none.
# Returns: prints x64, or aarch64 on arm64 hosts.
lmla_appimage_url_arch() {
  local arch="x64"
  [ "$(dpkg --print-architecture)" = "arm64" ] && arch="aarch64"
  printf '%s\n' "$arch"
}

# lmla_appimage_sha256_for_arch - pinned sha256 for the given AppImage architecture.
# Fail closed: x64 uses the plain pin constant; other architectures must supply
# their own valid 64-hex pin via LMLA_APPIMAGE_SHA256 (empty prints nothing).
# Parameters: arch - architecture from lmla_appimage_url_arch.
# Returns: prints the pinned sha256 for the architecture, or an empty line.
lmla_appimage_sha256_for_arch() {
  local arch="$1"
  local pin=""
  if [ "$arch" = "x64" ]; then
    pin="$LMLA_APPIMAGE_X64_SHA256"
  else
    pin="${LMLA_APPIMAGE_SHA256:-}"
  fi
  printf '%s\n' "$pin"
}

# lmla_download_verified_appimage - download the AppImage and verify the pinned
# sha256 before it is executed or extracted (fail closed).
# Parameters: url - download URL; sha256 - pinned hash; dest - output file path.
# Returns: zero when the downloaded file matches the pin, nonzero otherwise.
lmla_download_verified_appimage() {
  printf 'parameters=url=%s sha256=%s dest=%s\n' "$1" "$2" "$3" >&2
  local url="$1" sha256="$2" dest="$3"
  msg "Downloading LM Studio from $url..."
  curl -fL "$url" -o "$dest"
  if ! printf '%s  %s\n' "$sha256" "$dest" | sha256sum --check --status; then
    msg "LM Studio AppImage sha256 mismatch for $url; refusing to install the unverified download"
    printf '1\n' >&2
    return 1
  fi
  chmod +x "$dest"
  printf '0\n' >&2
  return 0
}

# lmla_extract_appimage - extract a verified AppImage into its temp directory.
# Parameters: appimage - executable AppImage path; tmpdir - extraction directory.
# Returns: prints the squashfs-root path on success; nonzero with no output otherwise.
lmla_extract_appimage() {
  printf 'parameters=appimage=%s tmpdir=%s\n' "$1" "$2" >&2
  local appimage="$1" tmpdir="$2"
  if ! (cd "$tmpdir" && "$appimage" --appimage-extract >/dev/null 2>&1); then
    msg "LM Studio AppImage extraction failed" >&2
    printf '1\n' >&2
    return 1
  fi
  local extracted="$tmpdir/squashfs-root"
  if [ ! -d "$extracted" ]; then
    msg "LM Studio AppImage extraction produced no squashfs-root" >&2
    printf '1\n' >&2
    return 1
  fi
  printf '%s\n' "$extracted"
}

# lmla_stage_appimage_tree - copy the extracted tree into a world-readable
# staging directory carrying the version marker.
# Parameters: extracted - squashfs-root path; staging - staging directory; version - version string.
# Returns: zero when the staged tree has an executable entry point, nonzero otherwise.
lmla_stage_appimage_tree() {
  printf 'parameters=extracted=%s staging=%s version=%s\n' "$1" "$2" "$3" >&2
  local extracted="$1" staging="$2" version="$3"
  mkdir -p "$staging"
  if ! cp -a "$extracted/." "$staging/" || ! chmod -R a+rX -- "$staging"; then
    printf '1\n' >&2
    return 1
  fi
  if ! test -x "$staging/lm-studio" && ! test -x "$staging/AppRun"; then
    msg "LM Studio extraction is missing an executable entry point" >&2
    printf '1\n' >&2
    return 1
  fi
  printf '%s\n' "$version" > "$staging/.lmstudio-local-agents-version"
  printf '0\n' >&2
  return 0
}

# lmla_publish_staging_dir - swap the staged tree into the live install directory,
# restoring the previous tree when the swap fails.
# Parameters: staging - staged tree; install_dir - live install directory; previous - rollback path.
# Returns: zero when the staged tree is live, nonzero otherwise.
lmla_publish_staging_dir() {
  printf 'parameters=staging=%s install_dir=%s previous=%s\n' "$1" "$2" "$3" >&2
  local staging="$1" install_dir="$2" previous="$3"
  if [ -e "$install_dir" ]; then
    mv "$install_dir" "$previous"
  fi
  if ! mv "$staging" "$install_dir"; then
    [ ! -e "$previous" ] || mv "$previous" "$install_dir"
    printf '1\n' >&2
    return 1
  fi
  rm -rf "$previous"
  printf '0\n' >&2
  return 0
}

# lmla_write_app_wrapper - write the wrapper script that execs the installed app entry.
# Parameters: install_dir - live install directory; wrapper_path - wrapper script path.
# Returns: prints the chosen app entry point.
lmla_write_app_wrapper() {
  local install_dir="$1" wrapper_path="$2"
  local app_entry="$install_dir/lm-studio"
  [ -x "$app_entry" ] || app_entry="$install_dir/AppRun"
  cat > "$wrapper_path" <<EOF
#!/bin/bash
exec "$app_entry" "\$@"
EOF
  chmod +x "$wrapper_path"
  printf '%s\n' "$app_entry"
}

# Install or repair desktop-user access to the shared LM Studio application tree.
# Parameters: none.
# Returns: zero on success or user-mode deferral, nonzero on installation failure.
install_lm_studio_app() {
  printf 'parameters=none\n' >&2
  local version="${LM_STUDIO_VERSION:-0.4.21-2}"
  local install_dir="${LMLA_APP_INSTALL_DIR:-/opt/lm-studio}"
  local wrapper_path="${LMLA_APP_WRAPPER_PATH:-/usr/local/bin/lm-studio}"
  local installed_version_file="$install_dir/.lmstudio-local-agents-version"
  if [ -f "$installed_version_file" ] \
    && [ "$(cat "$installed_version_file")" = "$version" ] \
    && { test -x "$install_dir/lm-studio" || test -x "$install_dir/AppRun"; }; then
    if [ "$(id -u)" -eq 0 ] && ! chmod -R a+rX -- "$install_dir"; then
      printf '1\n' >&2
      return 1
    fi
    printf '0\n' >&2
    return 0
  fi
  if [ "$(id -u)" -ne 0 ]; then
    note_sudo_required "install LM Studio to /opt/lm-studio and /usr/local/bin/lm-studio"
    printf '0\n' >&2
    return 0
  fi

  msg "Installing LM Studio (${version})"
  apt_install curl unzip wget xdg-utils nodejs
  local tmpdir
  tmpdir="$(mktemp -d)" || { printf '1\n' >&2; return 1; }
  local url_arch url appimage_sha256
  url_arch="$(lmla_appimage_url_arch)"
  url="https://installers.lmstudio.ai/linux/${url_arch}/${version}/LM-Studio-${version}-${url_arch}.AppImage"
  # Fail closed: the downloaded AppImage is verified against a pinned sha256
  # before it is executed or extracted. x64 uses the plain pin constant; other
  # architectures must supply their own valid 64-hex pin via
  # LMLA_APPIMAGE_SHA256 (an empty value refuses the install).
  appimage_sha256="$(lmla_appimage_sha256_for_arch "$url_arch")"
  if ! [[ "$appimage_sha256" =~ ^[A-Fa-f0-9]{64}$ ]]; then
    msg "No pinned sha256 for the LM Studio ${version} ${url_arch} AppImage; refusing to install an unverified download"
    rm -rf "$tmpdir"
    printf '1\n' >&2
    return 1
  fi
  if ! lmla_download_verified_appimage "$url" "$appimage_sha256" "$tmpdir/LMStudio.AppImage"; then
    rm -rf "$tmpdir"
    printf '1\n' >&2
    return 1
  fi
  local extracted
  if ! extracted="$(lmla_extract_appimage "$tmpdir/LMStudio.AppImage" "$tmpdir")"; then
    rm -rf "$tmpdir"
    printf '1\n' >&2
    return 1
  fi

  local staging="${install_dir}.new.$$"
  local previous="${install_dir}.previous.$$"
  rm -rf "$staging" "$previous"
  mkdir -p "$(dirname "$wrapper_path")"
  if ! lmla_stage_appimage_tree "$extracted" "$staging" "$version"; then
    rm -rf "$tmpdir" "$staging"
    printf '1\n' >&2
    return 1
  fi
  if ! lmla_publish_staging_dir "$staging" "$install_dir" "$previous"; then
    rm -rf "$tmpdir" "$staging"
    printf '1\n' >&2
    return 1
  fi
  lmla_write_app_wrapper "$install_dir" "$wrapper_path" >/dev/null
  rm -rf "$tmpdir"
  msg "LM Studio installed to $install_dir"
  printf '0\n' >&2
}

# lmla_lms_works — true only when the target user's headless CLI can execute.
lmla_lms_works() {
  local lms_cli="$TARGET_HOME/.lmstudio/bin/lms"
  [ -x "$lms_cli" ] || return 1
  run_as_target env HOME="$TARGET_HOME" timeout 15 "$lms_cli" --help >/dev/null 2>&1
}

# install_lmstudio_daemon — install or repair the official llmster + lms bundle.
# The official installer is downloaded to a file first so a network error can
# never be piped into a shell, and it is only executed after its sha256 matches
# the pinned constant (fail closed: a mismatch refuses the install). The pinned
# installer must itself pin the expected daemon APP_VERSION, which is passed
# through as LMLA_DAEMON_VERSION. PATH edits are disabled because this
# repository owns its own wrapper.
# Parameters: none.
# Returns: zero when the target user's CLI works, nonzero on failure.
install_lmstudio_daemon() (
  printf 'parameters=none\n' >&2
  if lmla_lms_works; then
    printf '0\n' >&2
    return 0
  fi

  msg "Installing LM Studio headless daemon and lms CLI"
  need_cmd curl || { printf '1\n' >&2; return 1; }
  local default_installer_url="https://lmstudio.ai/install.sh"
  local installer_url="${LMLA_DAEMON_INSTALLER_URL:-$default_installer_url}"
  # Fail closed: the default URL is pinned to LMLA_DAEMON_INSTALLER_PIN_SHA256.
  # An overridden LMLA_DAEMON_INSTALLER_URL must supply its own matching pin
  # via LMLA_DAEMON_INSTALLER_SHA256; a missing, empty or malformed pin is
  # rejected instead of running an unverified installer.
  local installer_sha256="$LMLA_DAEMON_INSTALLER_PIN_SHA256"
  if [ "$installer_url" != "$default_installer_url" ]; then
    installer_sha256="${LMLA_DAEMON_INSTALLER_SHA256:-}"
    if ! [[ "$installer_sha256" =~ ^[A-Fa-f0-9]{64}$ ]]; then
      msg "LMLA_DAEMON_INSTALLER_URL is overridden but LMLA_DAEMON_INSTALLER_SHA256 is not a valid sha256 pin; refusing to run an unverified installer"
      printf '1\n' >&2
      return 1
    fi
  fi
  local tmpdir installer
  tmpdir="$(run_as_target env TMPDIR="${TMPDIR:-/tmp}" mktemp -d)" || { printf '1\n' >&2; return 1; }
  trap 'run_as_target rm -rf -- "$tmpdir"' EXIT
  installer="$tmpdir/install-llmster.sh"
  if ! run_as_target curl -fsSL "$installer_url" -o "$installer"; then
    msg "Could not download the official LM Studio daemon installer"
    printf '1\n' >&2
    return 1
  fi
  if ! run_as_target bash -c 'printf "%s  %s\n" "$1" "$2" | sha256sum --check --status' \
      _ "$installer_sha256" "$installer"; then
    msg "LM Studio daemon installer sha256 mismatch for $installer_url; refusing to execute it"
    printf '1\n' >&2
    return 1
  fi
  if ! run_as_target grep -qF "APP_VERSION=\"$LMLA_DAEMON_VERSION\"" "$installer"; then
    msg "LM Studio daemon installer does not pin APP_VERSION=$LMLA_DAEMON_VERSION; refusing to execute it"
    printf '1\n' >&2
    return 1
  fi
  if ! run_as_target env \
    HOME="$TARGET_HOME" \
    TMPDIR="${TMPDIR:-/tmp}" \
    LMS_NO_MODIFY_PATH=1 \
    LMS_PRINT_QUIET=1 \
    LMLA_DAEMON_VERSION="$LMLA_DAEMON_VERSION" \
    sh "$installer" --no-modify-path --quiet; then
    msg "LM Studio headless daemon installation failed"
    printf '1\n' >&2
    return 1
  fi

  if ! lmla_lms_works; then
    msg "LM Studio installer completed without a working lms CLI"
    printf '1\n' >&2
    return 1
  fi
  printf '0\n' >&2
)

# lmla_install_assets — copy the defaults, boot script, and the model tools to
# the target user's config + ~/.local/bin (idempotent). The model registry is
# installed only when none exists yet, so a catalog customized by the models
# component (per-model install/autostart + user-added models) survives a re-run
# and is not clobbered when the serve component installs assets afterwards.
lmla_install_assets() {
  local config_dir bin_dir catalog_dst
  config_dir="$(lmla_target_config_dir)"
  bin_dir="$(lmla_bin_dir)"
  catalog_dst="$(lmla_target_catalog)"
  lmla_build_models_cli || return 1
  run_as_target mkdir -p "$config_dir" "$bin_dir"
  run_as_target install -D -m 0644 "$LMLA_CONFIG_DIR/defaults.sh" "$config_dir/defaults.sh"
  # Earlier releases installed these Python files; nothing reads them any more.
  run_as_target rm -f "$config_dir/defaults.py" "$bin_dir/lmla_logging_utils.py"
  if [ -f "$catalog_dst" ]; then
    local upgraded_catalog
    upgraded_catalog="$(mktemp)"
    rm -f "$upgraded_catalog"
    run_as_target "$(lmla_models_cli)" \
      upgrade-catalog --catalog "$catalog_dst" --shipped-catalog "$LMLA_CONFIG_DIR/model-profiles.json" \
      | run_as_target tee "$upgraded_catalog" >/dev/null
    run_as_target install -D -m 0644 "$upgraded_catalog" "$catalog_dst"
    run_as_target rm -f "$upgraded_catalog"
  else
    run_as_target install -D -m 0644 "$LMLA_CONFIG_DIR/model-profiles.json" "$catalog_dst"
  fi
  run_as_target install -D -m 0755 "$(lmla_models_cli)" "$bin_dir/lmstudio-models"
  run_as_target install -D -m 0755 "$(lmla_snippets)" "$bin_dir/lmstudio-snippets"
  run_as_target install -D -m 0755 "$LMLA_DIR/target/release/lmstudio-model" "$bin_dir/lmstudio-model"
  run_as_target install -D -m 0755 "$LMLA_DIR/target/release/lmstudio-install-menu" "$bin_dir/lmstudio-install-menu"
  run_as_target install -D -m 0755 "$LMLA_DIR/scripts/lmstudio_sdk_loader.mjs" "$bin_dir/lmstudio-sdk-loader.mjs"
  run_as_target install -D -m 0755 "$LMLA_CONFIG_DIR/lmstudio-boot.sh" "$bin_dir/lmstudio-boot.sh"
  run_as_target install -D -m 0755 "$LMLA_DIR/target/release/lmstudio-boot" "$bin_dir/lmstudio-boot"
}

# configure_serving — component entry: serve.env, boot script, user service.
configure_serving() {
  msg "Configuring LM Studio serving (serve.env + boot + user service)"
  lmla_env_notices
  local catalog_existed=0
  [ -f "$(lmla_target_catalog)" ] && catalog_existed=1
  lmla_install_assets
  if [ "$catalog_existed" = "0" ]; then
    # Core-only installation must not inherit the shipped model defaults. A
    # later consumer can then add exactly its own model without downloading all
    # other shipped profiles as accidental "existing selections".
    lmla_write_selected_catalog '{"selected_ids":[],"autostart_ids":[]}'
  fi
  local env_dir="$TARGET_HOME/.config/lm-studio"
  local service_name="${LMLA_USER_SERVICE_NAME:-lmstudio-serve.service}"
  local boot_script bin_dir
  bin_dir="$(lmla_bin_dir)"
  boot_script="$bin_dir/lmstudio-boot.sh"
  run_as_target mkdir -p "$env_dir"
  run_as_target tee "$env_dir/serve.env" >/dev/null <<EOF
# Generated by linux_lmstudio_local_agents — sourced by lmstudio-boot.sh.
# Export a per-model switch variable to change the active main model, e.g.
#   LMLA_USE_QWEN4_35B_A3B=1   # switch the main slot to Qwen4-35B-A3B
# or name a model directly with LMLA_MAIN_MODEL. Keep-on models (the VibeThinker
# model) loads regardless of these settings.
LMLA_DAEMON_SETTLE_SECONDS="${LMLA_DAEMON_SETTLE_SECONDS:-8}"
LMLA_DAEMON_MAX_ATTEMPTS="${LMLA_DAEMON_MAX_ATTEMPTS:-12}"
LMLA_CUDA_VISIBLE_DEVICES="${LMLA_CUDA_VISIBLE_DEVICES:-}"
LMLA_LLM_RUNTIME_ALIAS="${LMLA_LLM_RUNTIME_ALIAS:-}"
LMLA_SERVER_START_EXTRA="${LMLA_SERVER_START_EXTRA:-}"
EOF
  run_as_target mkdir -p "$TARGET_HOME/.config/systemd/user"
  run_as_target tee "$TARGET_HOME/.config/systemd/user/$service_name" >/dev/null <<EOF
[Unit]
Description=LM Studio local OpenAI-compatible server
After=default.target
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=$boot_script
ExecStop=-$TARGET_HOME/.lmstudio/bin/lms server stop
[Install]
WantedBy=default.target
EOF
  reload_systemd_daemon || log "warn" "systemctl daemon-reload failed, continuing."
  enable_systemd_service "$service_name" || log "warn" "enabling $service_name failed, continuing."
  run_as_target systemctl --user start "$service_name" || log "warn" "starting $service_name failed, continuing."
}

# install_lmstudio_core — ISC_CORE entry: install everything this repository
# needs to be useful at all, regardless of the component selection.
#
# The LM Studio app, headless daemon/CLI, shared runtime assets (boot script,
# lmstudio-model switch commands, logging helper, model catalog) and the
# lmstudio-serve user service are not optional features: without them no
# component, and no downstream agent consumer, can reach a local model. Running
# them here instead of from ISC_COMPONENTS is what makes
# `bash install.sh --select ''` (or deselecting every row) still produce a
# working install.
#
# Idempotent, as ISC_CORE requires — every install, re-run, and reconfigure
# invokes it: the app early-returns when the requested version is already
# present, the daemon installer repairs a missing or crashing lms executable,
# and configure_serving rewrites serve.env/the unit in place while preserving
# an existing model catalog.
#
# Parameters: none.
# Returns: 0 on success. A non-zero return is fatal — component_main returns 2
# and installs no components rather than layering them on a broken core.
install_lmstudio_core() {
  printf 'parameters=none\n' >&2
  msg "Installing LM Studio core (app + CLI, shared assets, serve user service)"
  local status=0
  install_lm_studio_app && install_lmstudio_daemon && configure_serving || status=$?
  printf '%s\n' "$status" >&2
  return "$status"
}

###############################################################################
# Detection and uninstall (component lifecycle)
###############################################################################

# detect_lm_studio_app - true when the LM Studio app is installed under /opt.
# Detect the published executable at the same location as the app installer.
# Parameters: none. Returns: zero when an executable is available, otherwise one.
detect_lm_studio_app() {
  printf 'parameters=none\n' >&2
  local install_dir="${LMLA_APP_INSTALL_DIR:-/opt/lm-studio}" status=1
  if [ -x "$install_dir/lm-studio" ] || [ -x "$install_dir/AppRun" ]; then
    status=0
  fi
  printf '%s\n' "$status" >&2
  return "$status"
}

# Inspect the local model catalog returned by the target user's LM Studio CLI.
# Parameters: none.
# Returns: zero if the catalog contains an installed model, otherwise nonzero.
detect_models() {
  printf 'parameters=none\n' >&2
  local cli="$TARGET_HOME/.lmstudio/bin/lms" status=0 listing
  if [ ! -x "$cli" ]; then
    cli="$(command -v lms)" || { printf '1\n' >&2; return 1; }
  fi
  listing="$(run_as_target timeout 15 "$cli" ls --json 2>/dev/null)" || status=$?
  if ((status == 0)); then
    [[ "$listing" =~ ^[[:space:]]*\[ ]] &&
      grep -Eq '"modelKey"[[:space:]]*:[[:space:]]*"[^"]*[^"[:space:]]' <<<"$listing" || status=$?
  fi
  printf '%s\n' "$status" >&2
  return "$status"
}

# detect_serve - true when the lmstudio-serve user service unit is installed.
# Retained as a manual/diagnostic helper: serving moved into ISC_CORE, so it is
# no longer referenced from the component manifest.
detect_serve() {
  local service_name="${LMLA_USER_SERVICE_NAME:-lmstudio-serve.service}"
  [ -f "$TARGET_HOME/.config/systemd/user/$service_name" ]
}

# Remove the installer-owned LM Studio GUI tree.
# Parameters: none; LMLA_APP_INSTALL_DIR identifies the installed app directory.
# Returns: zero on removal, absence or sudo deferral; nonzero when unsafe or unsuccessful.
uninstall_lm_studio_app() {
  printf 'parameters=none\n' >&2
  local install_dir="${LMLA_APP_INSTALL_DIR:-/opt/lm-studio}" status=0
  local marker="$install_dir/.lmstudio-local-agents-version"
  if [ ! -e "$install_dir" ] && [ ! -L "$install_dir" ]; then
    printf '0\n' >&2
    return 0
  fi
  if [ -L "${install_dir%/}" ] || [ ! -f "$marker" ] || [ -L "$marker" ]; then
    log error "Refusing to remove an unmanaged LM Studio app directory: $install_dir"
    printf '1\n' >&2
    return 1
  fi
  if ! is_root; then
    note_sudo_required "remove LM Studio app directory $install_dir"
    printf '0\n' >&2
    return 0
  fi
  msg "Removing LM Studio app from $install_dir"
  rm -rf -- "$install_dir" || status=$?
  printf '%s\n' "$status" >&2
  return "$status"
}

# lmla_shared_assets_in_use - report whether a component other than `models`
# still depends on the assets written by lmla_install_assets (defaults.sh, the
# boot script, the logging helper, and the lmstudio-model[s] commands).
#
# The boot script is the serve unit's ExecStart and it invokes lmstudio-models,
# so removing those files while `serve` or `lm_studio_app` is installed silently
# breaks serving. Falls back to filesystem evidence when the component runtime's
# private detector is not sourced (standalone/library use).
#
# Returns:
#   0 when another component still needs the shared assets, 1 otherwise.
lmla_shared_assets_in_use() {
  # Serving is part of ISC_CORE, so it never carries a component receipt: the
  # installed unit file is the authoritative signal that the boot script (and
  # the lmstudio-models helper it calls) is still in use. Check it first and
  # unconditionally, otherwise uninstalling the lm_studio_app row would strip
  # the assets that core serving depends on.
  local service_name="${LMLA_USER_SERVICE_NAME:-lmstudio-serve.service}"
  [ -f "$TARGET_HOME/.config/systemd/user/$service_name" ] && return 0
  # Receipts still cover the lm_studio_app row, plus the legacy `serve`
  # component receipt left behind by installs that predate the core move.
  local id
  if declare -F _isc_is_installed >/dev/null 2>&1; then
    for id in serve lm_studio_app; do
      if _isc_is_installed "$id"; then
        return 0
      fi
    done
  fi
  return 1
}

# uninstall_models - remove the installed model registry, defaults, and the
# lmstudio-* helper commands. Downloaded model weights under ~/.lmstudio are left
# in place (they can be large and are managed by LM Studio itself).
# Enhanced uninstall that clears main model tracking so lms ls shows empty results
#
# Shared assets are kept whenever another installed component still needs them,
# so deselecting the optional `models` feature never disables serving.
uninstall_models() {
  local config_dir bin_dir env_file catalog_file

  # Get paths from environment or defaults
  config_dir="${LMLA_CONFIG_DIR:-$TARGET_HOME/.config/lmstudio-local-agents}"
  bin_dir="$(lmla_bin_dir)"
  catalog_file="$config_dir/configs/lmstudio/model-profiles.json"

  msg "Removing LM Studio model registry and helper commands (weights left in ~/.lmstudio)"

  lmla_remove_model_download_service

  # Remove the helper scripts that enable lms ls functionality, but only when no
  # other installed component still runs them (serve's ExecStart is the boot
  # script, which in turn calls lmstudio-models).
  if lmla_shared_assets_in_use; then
    msg "Keeping shared LM Studio helpers: another installed component still uses them"
  else
    run_as_target rm -f \
      "$bin_dir/lmstudio-models" "$bin_dir/lmstudio-model" \
      "$bin_dir/lmstudio-boot.sh" "$bin_dir/lmstudio-boot" "$bin_dir/lmla_logging_utils.py" \
      "$bin_dir/lmstudio-sdk-loader.mjs" \
      "$bin_dir/lmstudio-snippets" "$bin_dir/lmstudio-install-menu"
  fi

  # Clear model registry so queries return empty
  if [ -d "$config_dir/configs/lmstudio" ]; then
    run_as_target rm -rf "$config_dir/configs/lmstudio/model-profiles.json"
  fi
  
  # Remove main model env variable so no active slot is defined
  lmla_env_var_notice LMLA_MAIN_MODEL
  run_as_target touch "$TARGET_HOME/.local/share/environment.d/90-lmstudio.conf" 2>/dev/null || true  
  echo "LMLA_MAIN_MODEL=" | run_as_target tee -a "$TARGET_HOME/.local/share/environment.d/90-lmstudio.conf" >/dev/null 2>&1 || true
  
  # Clear active main model from current session if possible
  unset LMLA_MAIN_MODEL 2>/dev/null || true
}

# uninstall_serve - stop/disable and remove the serve user service and its env.
# Retained as the manual reversal path for the core serving setup: serving moved
# into ISC_CORE, so the component menu no longer exposes a [u] action for it.
# Re-running the installer reinstalls the unit.
uninstall_serve() {
  local service_name="${LMLA_USER_SERVICE_NAME:-lmstudio-serve.service}"
  msg "Removing LM Studio serve user service"
  run_as_target systemctl --user disable --now "$service_name" 2>/dev/null || true
  run_as_target rm -f "$TARGET_HOME/.config/systemd/user/$service_name"
  run_as_target rm -f "$TARGET_HOME/.config/lm-studio/serve.env"
  run_as_target systemctl --user daemon-reload 2>/dev/null || true
}
