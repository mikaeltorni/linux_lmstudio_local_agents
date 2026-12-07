#!/usr/bin/env bash
# component_loader.sh - Resolve and activate the shared installer component
# framework from a single source of truth.
#
# This repository (linux_installation_scripts_functions) owns the reusable
# installer selection framework: component_menu.sh (the pure-Bash TUI) and
# component_runtime.sh (the per-repository --list-components/--select/--default
# contract). Consuming repositories do NOT vendor copies of those files; instead
# each repository's install.sh sources this loader and calls
# isc_activate_components, which locates the framework next to a sibling
# checkout of this repository or downloads it on demand. Editing the framework
# here updates every standalone installer automatically.
#
# Resolution order for the library directory:
#   1. $ISC_COMPONENT_LIB_DIR        (explicit override)
#   2. $ISC_FUNCTIONS_DIR            (explicit path to this repo)
#   3. $ISC_LOADER_DIR               (the directory this loader was sourced from)
#   4. $SCRIPT_DIR/../linux_installation_scripts_functions   (sibling checkout)
#   5. $HOME/projects/linux_installation_scripts_functions   (default checkout)
#   6. download into $XDG_CACHE_HOME/installation_scripts/components
#
# Usage (from a consuming install.sh):
#   source "<sibling-or-curled>/component_loader.sh"
#   isc_activate_components            # sources the runtime (and menu on demand)
#   source "$SCRIPT_DIR/installer/components.sh"
#   component_main "$@"

if [[ -n "${ISC_LOADER_SOURCED:-}" ]]; then
  return 0 2>/dev/null || true
fi
ISC_LOADER_SOURCED=1

# ISC_LOADER_DIR - the directory this loader was sourced from, when it is a real
# on-disk checkout. Consumers source this file by absolute path after locating it
# themselves, so its own location is the most reliable pointer back to the rest
# of the framework: it needs no environment hint and survives checkouts outside
# ~/projects as well as root/sudo runs where $HOME changes. It is empty when the
# loader was piped in (curl | bash), where BASH_SOURCE is not a real directory.
ISC_LOADER_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd 2>/dev/null)" || ISC_LOADER_DIR=""
if [[ -n "$ISC_LOADER_DIR" && ! -f "$ISC_LOADER_DIR/component_loader.sh" ]]; then
  ISC_LOADER_DIR=""
fi
export ISC_LOADER_DIR

# Ensure the centralized logging helpers exist. Source component_logging.sh from
# next to this loader when present, otherwise define silent no-op stubs so every
# isc_log* call below is always safe (logging must never abort an installer).
if ! declare -F isc_log >/dev/null 2>&1; then
  if [[ -n "$ISC_LOADER_DIR" && -f "$ISC_LOADER_DIR/component_logging.sh" ]]; then
    # shellcheck source=/dev/null
    source "$ISC_LOADER_DIR/component_logging.sh"
  fi
fi
if ! declare -F isc_log >/dev/null 2>&1; then
  isc_log()         { :; }
  isc_log_verbose() { :; }
  isc_log_debug()   { :; }
  isc_log_info()    { :; }
  isc_log_warn()    { :; }
  isc_log_error()   { :; }
fi

# Repository identity and download location. ISC_FUNCTIONS_REF is pinned to the
# reviewed framework commit recorded as this package's manifest.json
# source_revision (resolved to its full commit SHA), so framework downloads can
# no longer follow a mutable branch; override it only for development, or
# ISC_FUNCTIONS_RAW for a private mirror. Every file fetched over the network is
# sha256-verified against manifest.json before it is sourced, and verification
# fails closed when no pin is available.
ISC_FUNCTIONS_REPO="${ISC_FUNCTIONS_REPO:-linux_installation_scripts_functions}"
ISC_FUNCTIONS_REF="${ISC_FUNCTIONS_REF:-fc8b05173636feb83878a05d123fa2c62c24a330}"
ISC_FUNCTIONS_RAW="${ISC_FUNCTIONS_RAW:-https://raw.githubusercontent.com/mikaeltorni/${ISC_FUNCTIONS_REPO}/${ISC_FUNCTIONS_REF}}"

# _isc_manifest_path - echo the manifest.json that pins the sha256 of every
# framework support file shipped in this package.
#
# Parameters: none.
# Returns: 0 and the first available manifest path on stdout; 1 when no manifest
#   exists (callers must then fail closed, never trust unverified content).
#   ISC_MANIFEST, when set, is authoritative: a missing file there fails closed
#   instead of silently falling back, and an empty value is ignored so it can
#   never disable verification.
_isc_manifest_path() {
  printf 'parameters=none\n' >&2
  local candidate
  if [[ -n "${ISC_MANIFEST:-}" ]]; then
    if [[ -f "$ISC_MANIFEST" ]]; then
      printf '%s' "$ISC_MANIFEST"
      printf '0\n' >&2
      return 0
    fi
    isc_log_error "ISC_MANIFEST=$ISC_MANIFEST does not exist — refusing to trust unverified framework files"
    printf '1\n' >&2
    return 1
  fi
  for candidate in \
      "${ISC_LOADER_DIR:-}/manifest.json" \
      "${ISC_FUNCTIONS_DIR:-}/manifest.json" \
      "${ISC_COMPONENT_LIB_DIR:-}/manifest.json" \
      "${SCRIPT_DIR:-}/.installer-support/manifest.json"; do
    [[ -n "$candidate" && -f "$candidate" ]] || continue
    printf '%s' "$candidate"
    printf '0\n' >&2
    return 0
  done
  isc_log_error "no manifest.json found next to the loader — refusing to trust unverified framework files"
  printf '1\n' >&2
  return 1
}

# isc_sha256_file - print the lowercase sha256 hex digest of file $1.
#
# Parameters: $1 - path of the file to hash.
# Returns: 0 and the 64-hex digest on stdout; 1 when the file is unreadable or no
#   hashing tool is available (fail closed).
isc_sha256_file() {
  printf 'file=%s\n' "$1" >&2
  local file="$1" digest=""
  if [[ -f "$file" ]] && command -v sha256sum >/dev/null 2>&1; then
    digest="$(sha256sum -- "$file" 2>/dev/null | awk '{print $1}')"
  elif [[ -f "$file" ]] && command -v python3 >/dev/null 2>&1; then
    digest="$(python3 -c 'import hashlib,sys
print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' "$file" 2>/dev/null)"
  fi
  if [[ ! "$digest" =~ ^[0-9a-f]{64}$ ]]; then
    printf '1\n' >&2
    return 1
  fi
  printf '%s' "$digest"
  printf '0\n' >&2
  return 0
}

# isc_manifest_pin - print the manifest.json sha256 pin recorded for support file $1.
#
# Parameters: $1 - support file name; $2 - optional manifest path (default:
#   _isc_manifest_path).
# Returns: 0 and the 64-hex pin on stdout; 1 when no pin exists (fail closed — a
#   missing or empty pin never disables verification).
isc_manifest_pin() {
  printf 'file=%s manifest=%s\n' "$1" "${2:-}" >&2
  local name="$1" manifest="${2:-}" pin=""
  if [[ -z "$manifest" ]]; then
    manifest="$(_isc_manifest_path)" || { printf '1\n' >&2; return 1; }
  fi
  if [[ -f "$manifest" ]]; then
    if command -v python3 >/dev/null 2>&1; then
      pin="$(python3 -c 'import json,sys
data = json.load(open(sys.argv[1]))
pin = data.get("files", {}).get(sys.argv[2], "")
print(pin if isinstance(pin, str) else "")' "$manifest" "$name" 2>/dev/null)"
    elif command -v jq >/dev/null 2>&1; then
      pin="$(jq -r --arg name "$name" '.files[$name] // ""' "$manifest" 2>/dev/null)"
    else
      pin="$(sed -n 's/.*"'"$name"'"[[:space:]]*:[[:space:]]*"\([0-9a-fA-F]\{64\}\)".*/\1/p' "$manifest" 2>/dev/null | head -n 1)"
    fi
  fi
  if [[ ! "$pin" =~ ^[0-9a-fA-F]{64}$ ]]; then
    isc_log_error "manifest.json has no sha256 pin for $name — refusing to trust unverified content"
    printf '1\n' >&2
    return 1
  fi
  printf '%s' "$pin"
  printf '0\n' >&2
  return 0
}

# isc_verify_sha256 - verify file $1 against the manifest pin recorded for name $2.
#
# Parameters: $1 - file to verify; $2 - support file name in manifest.json; $3 -
#   optional manifest path.
# Returns: 0 when the digest matches the pin; 1 on any failure (fail closed).
isc_verify_sha256() {
  printf 'file=%s name=%s manifest=%s\n' "$1" "$2" "${3:-}" >&2
  local file="$1" name="$2" manifest="${3:-}" expected actual
  expected="$(isc_manifest_pin "$name" "$manifest")" || { printf '1\n' >&2; return 1; }
  actual="$(isc_sha256_file "$file")" || { printf '1\n' >&2; return 1; }
  if [[ "$actual" != "${expected,,}" ]]; then
    isc_log_error "sha256 mismatch for $name: manifest pins $expected but $file hashes to $actual — refusing to use it"
    printf '1\n' >&2
    return 1
  fi
  printf '0\n' >&2
  return 0
}

# _isc_download_verified - download $ISC_FUNCTIONS_RAW/$1 into $2 after
# sha256-verifying it against manifest.json.
#
# Parameters: $1 - remote file name; $2 - local destination path.
# Returns: 0 after a verified file is moved into place; nonzero (fail closed) when
#   the download or the verification fails.
_isc_download_verified() {
  printf 'remote=%s dest=%s\n' "$1" "$2" >&2
  local name="$1" dest="$2" tmp="$2.partial"
  rm -f "$tmp"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$ISC_FUNCTIONS_RAW/$name" -o "$tmp" \
      || { rm -f "$tmp"; isc_log_error "curl failed for $name"; printf '1\n' >&2; return 1; }
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$tmp" "$ISC_FUNCTIONS_RAW/$name" \
      || { rm -f "$tmp"; isc_log_error "wget failed for $name"; printf '1\n' >&2; return 1; }
  else
    isc_log_error "neither curl nor wget available to download $name"
    printf '1\n' >&2
    return 1
  fi
  if ! isc_verify_sha256 "$tmp" "$name"; then
    rm -f "$tmp"
    isc_log_error "downloaded $name failed manifest sha256 verification — refusing to use it"
    printf '1\n' >&2
    return 1
  fi
  mv -f "$tmp" "$dest" || { rm -f "$tmp"; printf '1\n' >&2; return 1; }
  printf '0\n' >&2
  return 0
}

# isc_component_lib_dir - echo a directory that contains both component_menu.sh
# and component_runtime.sh, downloading them into a cache directory when no
# local checkout is available.
#
# Parameters: none. Returns: directory on success; nonzero on failure.
isc_component_lib_dir() {
  printf 'parameters=none\n' >&2
  local d cache f
  for d in \
      "${ISC_COMPONENT_LIB_DIR:-}" \
      "${ISC_FUNCTIONS_DIR:-}" \
      "${ISC_LOADER_DIR:-}" \
      "${SCRIPT_DIR:-}/../${ISC_FUNCTIONS_REPO}" \
      "${HOME}/projects/${ISC_FUNCTIONS_REPO}"; do
    [[ -n "$d" && -f "$d/component_runtime.sh" && -f "$d/component_menu.sh" ]] || continue
    isc_log_debug "resolved component library from local checkout: $d"
    ( cd "$d" && pwd )
    printf '0\n' >&2
    return 0
  done

  cache="${XDG_CACHE_HOME:-$HOME/.cache}/installation_scripts/components"
  mkdir -p "$cache" 2>/dev/null || { isc_log_error "cannot create cache dir: $cache"; printf '1\n' >&2; return 1; }
  # Logging, installer helpers, and repeatable_fields.py are downloaded opportunistically
  # (they are not part of the existence gate above) so older checkouts without
  # them still resolve.
  for f in component_logging.sh installer_helpers.sh safe_system_action.sh tmux_background_output.py repeatable_fields.py installation_config.py installation_config.sh component_menu.sh component_runtime.sh; do
    # Every support file that reaches the cache — reused from an earlier run,
    # copied from the local package, or freshly downloaded — must match its
    # manifest.json sha256 pin before anything sources it. Verification fails
    # closed: a missing manifest, a missing/empty pin, or a digest mismatch
    # never falls back to trusting the file unverified.
    if [[ -f "$cache/$f" && "${ISC_FUNCTIONS_REFRESH:-0}" != "1" ]] && isc_verify_sha256 "$cache/$f" "$f"; then
      continue
    fi
    if [[ "${ISC_FUNCTIONS_REFRESH:-0}" != "1" && -n "${ISC_LOADER_DIR:-}" && -f "$ISC_LOADER_DIR/$f" ]] \
       && isc_verify_sha256 "$ISC_LOADER_DIR/$f" "$f"; then
      cp -f "$ISC_LOADER_DIR/$f" "$cache/$f" 2>/dev/null \
        || { isc_log_error "cannot copy $f into cache $cache"; printf '1\n' >&2; return 1; }
      continue
    fi
    isc_log_debug "downloading $f from $ISC_FUNCTIONS_RAW"
    _isc_download_verified "$f" "$cache/$f" \
      || { isc_log_error "verified download failed for $f"; printf '1\n' >&2; return 1; }
  done
  isc_log_debug "resolved component library from download cache: $cache"
  printf '%s' "$cache"
  printf '0\n' >&2
}

# isc_activate_components - resolve the framework and source component_runtime.sh
# so component_main and the menu become available. Exports ISC_COMPONENT_LIB_DIR
# so the runtime can locate component_menu.sh from the same place.
#
# Returns:
#   0 on success; non-zero (with an error message) when the framework could not
#   be loaded.
isc_activate_components() {
  local dir
  dir="$(isc_component_lib_dir)" || {
    isc_log_error "could not resolve installer component framework (${ISC_FUNCTIONS_REPO})"
    echo "ERROR: could not resolve installer component framework (${ISC_FUNCTIONS_REPO})." >&2
    echo "       Clone ${ISC_FUNCTIONS_REPO} next to this repo, set ISC_FUNCTIONS_DIR, or enable network access." >&2
    return 1
  }
  export ISC_COMPONENT_LIB_DIR="$dir"
  isc_log_info "activating component runtime from $dir"
  # shellcheck source=/dev/null
  source "$dir/component_runtime.sh"
}

# isc_load_helpers - resolve the framework and source installer_helpers.sh so the
# shared install-time helpers (run_as_target, msg, need_cmd, apt_install, …)
# become available. Consuming installers call this from install.sh before doing
# any target-user work, instead of defining their own copies. Idempotent.
#
# Returns:
#   0 on success; non-zero (with an error message) when the helpers could not be
#   loaded.
isc_load_helpers() {
  declare -F run_as_target >/dev/null 2>&1 && [[ -n "${ISC_HELPERS_SOURCED:-}" ]] && return 0
  local dir
  dir="$(isc_component_lib_dir)" || {
    isc_log_error "could not resolve installer helpers (${ISC_FUNCTIONS_REPO})"
    echo "ERROR: could not resolve installer helpers (${ISC_FUNCTIONS_REPO})." >&2
    echo "       Clone ${ISC_FUNCTIONS_REPO} next to this repo, set ISC_FUNCTIONS_DIR, or enable network access." >&2
    return 1
  }
  export ISC_COMPONENT_LIB_DIR="$dir"
  if [[ ! -f "$dir/installer_helpers.sh" ]]; then
    isc_log_error "installer_helpers.sh missing from resolved framework dir: $dir"
    echo "ERROR: installer_helpers.sh missing from ${ISC_FUNCTIONS_REPO}." >&2
    return 1
  fi
  isc_log_info "loading installer helpers from $dir"
  # shellcheck source=/dev/null
  source "$dir/installer_helpers.sh"
  [[ -f "$dir/safe_system_action.sh" ]] && chmod +x "$dir/safe_system_action.sh" 2>/dev/null || true
  # Also expose the shared interactive hotkey-capture helper when present, so
  # every consuming installer can offer configurable hotkeys without vendoring
  # the capture logic. Optional: older framework checkouts simply skip it.
  if [[ -f "$dir/hotkey_capture.sh" ]]; then
    # shellcheck source=/dev/null
    source "$dir/hotkey_capture.sh"
  fi
  # Shared display-monitor discovery (isc_list_monitors) used by installers that
  # persist per-application monitor placement. Optional for older checkouts.
  if [[ -f "$dir/monitor_layout.sh" ]]; then
    # shellcheck source=/dev/null
    source "$dir/monitor_layout.sh"
  fi
  # Python configurators resolve this path through ISC_REPEATABLE_FIELDS_PY.
  # It is optional for compatibility with older cached framework versions.
  [[ -f "$dir/repeatable_fields.py" ]] && \
    export ISC_REPEATABLE_FIELDS_PY="$dir/repeatable_fields.py"
}

# isc_load_menu - source only the TUI engine (component_menu.sh). The master
# installer uses this directly to drive the aggregate two-level menu without
# needing the per-repository runtime.
#
# Returns:
#   0 on success; non-zero when the framework could not be loaded.
isc_load_menu() {
  declare -F cm_aggregate_menu >/dev/null 2>&1 && return 0
  local dir
  dir="$(isc_component_lib_dir)" || {
    isc_log_error "could not resolve installer component framework for menu (${ISC_FUNCTIONS_REPO})"
    echo "ERROR: could not resolve installer component framework (${ISC_FUNCTIONS_REPO})." >&2
    return 1
  }
  export ISC_COMPONENT_LIB_DIR="$dir"
  isc_log_info "loading menu engine from $dir"
  # shellcheck source=/dev/null
  source "$dir/component_menu.sh"
}
