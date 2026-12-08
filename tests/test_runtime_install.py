#!/usr/bin/env python3
"""Regression tests for installing the LM Studio app and headless daemon."""

import hashlib
import json
import os
import re
import stat
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
LIBRARY = ROOT / "lib" / "lm_studio.sh"


def test_detect_finds_installed_cli_without_a_path_export(tmp_path):
    """Detect installed models through the target user's CLI from a fresh shell.

    Parameters: tmp_path - isolated target home and account lookup command.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    home = tmp_path / "home"
    cli = home / ".lmstudio/bin/lms"
    cli.parent.mkdir(parents=True)
    cli.write_text(
        '#!/bin/sh\ntest "$1 $2" = "ls --json" || exit 2\n'
        'printf "%s\\n" "$LMS_LIST_JSON"\nexit "$LMS_LIST_STATUS"\n'
    )
    cli.chmod(0o755)
    getent = tmp_path / "getent"
    getent.write_text('#!/bin/sh\nprintf "%s:x:1000:1000::%s:/bin/bash\\n" "$2" "$TARGET_TEST_HOME"\n')
    getent.chmod(0o755)
    environment = {
        "HOME": str(tmp_path / "invoker"),
        "TARGET_TEST_HOME": str(home),
        "USER": subprocess.check_output(["id", "-un"], text=True).strip(),
        "PATH": f"{tmp_path}:/usr/bin:/bin",
    }
    local_model = {"modelKey": "example/model", "path": "example/model/example.gguf"}
    cases = (
        (json.dumps([local_model]), "0", "installed"),
        ("[]", "0", "absent"),
        ("not JSON", "0", "absent"),
        (json.dumps({"data": [local_model]}), "0", "absent"),
        (json.dumps([{"modelKey": ""}, None]), "0", "absent"),
        (json.dumps([local_model]), "2", "absent"),
    )
    for listing, exit_status, expected in cases:
        result = subprocess.run(
            ["bash", str(ROOT / "install.sh"), "--detect"],
            env=dict(environment, LMS_LIST_JSON=listing, LMS_LIST_STATUS=exit_status),
            capture_output=True,
            text=True,
            timeout=10,
            check=False,
        )
        assert result.returncode == 0, result.stderr
        assert f"models\t{expected}" in result.stdout.splitlines(), (listing, exit_status, result.stdout)
    print(None)


def run_bash(script: str, home: Path) -> subprocess.CompletedProcess[str]:
    """Run an isolated Bash installer probe."""
    return subprocess.run(
        ["bash", "-c", script],
        cwd=home,
        env={"HOME": str(home), "PATH": os.environ["PATH"]},
        text=True,
        capture_output=True,
        check=False,
    )


def test_core_repairs_headless_daemon_before_configuring_serving(tmp_path):
    """The unconditional core must install a working lms before its service."""
    marker = tmp_path / "calls"
    result = run_bash(
        f"""
set -euo pipefail
source {str(LIBRARY)!r}
install_lm_studio_app() {{ echo app >> {str(marker)!r}; }}
install_lmstudio_daemon() {{ echo daemon >> {str(marker)!r}; }}
configure_serving() {{ echo serve >> {str(marker)!r}; }}
msg() {{ :; }}
install_lmstudio_core
""",
        tmp_path,
    )

    assert result.returncode == 0, result.stderr
    assert marker.read_text(encoding="utf-8").splitlines() == [
        "app",
        "daemon",
        "serve",
    ]


def test_broken_lms_is_reinstalled_with_official_daemon_installer(tmp_path):
    """An executable that crashes must not make daemon installation look healthy."""
    lms = tmp_path / ".lmstudio" / "bin" / "lms"
    lms.parent.mkdir(parents=True)
    lms.write_text("#!/bin/sh\nexit 139\n", encoding="utf-8")
    lms.chmod(0o755)

    fake_installer = tmp_path / "official-install.sh"
    fake_installer.write_text(
        """#!/bin/sh
set -eu
APP_VERSION="0.1.4-1"
mkdir -p "$HOME/.lmstudio/bin"
printf '#!/bin/sh\nexit 0\n' > "$HOME/.lmstudio/bin/lms"
chmod 0755 "$HOME/.lmstudio/bin/lms"
""",
        encoding="utf-8",
    )
    fake_installer.chmod(0o755)
    fake_installer_hash = hashlib.sha256(fake_installer.read_bytes()).hexdigest()

    result = run_bash(
        f"""
set -euo pipefail
TARGET_HOME={str(tmp_path)!r}
TARGET_USER=$(id -un)
FAKE_INSTALLER={str(fake_installer)!r}
FAKE_INSTALLER_HASH={fake_installer_hash!r}
# An overridden installer URL must carry its own matching sha256 pin.
export LMSTUDIO_DAEMON_INSTALLER_URL="https://example.test/install.sh"
export LMSTUDIO_DAEMON_INSTALLER_SHA256="$FAKE_INSTALLER_HASH"
source {str(LIBRARY)!r}
msg() {{ :; }}
need_cmd() {{ command -v "$1" >/dev/null 2>&1; }}
run_as_target() {{ "$@"; }}
curl() {{
  local output=""
  while (( $# )); do
    if [[ "$1" == "-o" ]]; then output="$2"; shift 2; else shift; fi
  done
  cp "$FAKE_INSTALLER" "$output"
}}
install_lmstudio_daemon
""",
        tmp_path,
    )

    assert result.returncode == 0, result.stderr
    assert subprocess.run([str(lms), "--help"], check=False).returncode == 0


def test_app_install_is_isolatable_and_validates_extraction_before_success():
    """App extraction must happen in its temp dir and publish only valid files."""
    source = LIBRARY.read_text(encoding="utf-8")

    assert 'LMSTUDIO_APP_INSTALL_DIR:-/opt/lm-studio' in source
    assert 'LMSTUDIO_APP_WRAPPER_PATH:-/usr/local/bin/lm-studio' in source
    assert '(cd "$tmpdir"' in source
    assert 'test -x "$staging/lm-studio"' in source
    assert 'test -x "$staging/AppRun"' in source


def test_app_install_extracts_in_tempdir_and_publishes_valid_tree(tmp_path):
    """Publish an extracted AppImage with a directory the desktop user can traverse.

    Parameters: tmp_path - isolated installed and staged application trees.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    fake_appimage = tmp_path / "fake.AppImage"
    fake_appimage.write_text(
        """#!/bin/sh
set -eu
test "$1" = --appimage-extract
mkdir -m 0700 squashfs-root
printf '#!/bin/sh\nexit 0\n' > squashfs-root/lm-studio
chmod 0755 squashfs-root/lm-studio
mkdir -m 0700 squashfs-root/resources
printf 'nested public resource' > squashfs-root/resources/app.asar
chmod 0600 squashfs-root/resources/app.asar
""",
        encoding="utf-8",
    )
    fake_appimage.chmod(0o755)
    install_dir = tmp_path / "opt" / "lm-studio"
    install_dir.mkdir(parents=True)
    (install_dir / "stale").write_text("old", encoding="utf-8")
    wrapper = tmp_path / "bin" / "lm-studio"

    script = f"""
set -euo pipefail
TARGET_HOME={str(tmp_path)!r}
TARGET_USER=$(id -un)
FAKE_APPIMAGE={str(fake_appimage)!r}
LMSTUDIO_APP_INSTALL_DIR={str(install_dir)!r}
LMSTUDIO_APP_WRAPPER_PATH={str(wrapper)!r}
source {str(LIBRARY)!r}
# Point the plain x64 pin constant at the fake AppImage fixture (the re-run
# below unlinks the fixture and takes the already-installed early return).
if [ -f "$FAKE_APPIMAGE" ]; then
  LMSTUDIO_APPIMAGE_X64_SHA256="$(sha256sum "$FAKE_APPIMAGE")"
  LMSTUDIO_APPIMAGE_X64_SHA256="${{LMSTUDIO_APPIMAGE_X64_SHA256%% *}}"
fi
msg() {{ :; }}
apt_install() {{ :; }}
note_sudo_required() {{ return 1; }}
id() {{ if [[ "${{1:-}}" == -u ]]; then echo 0; else command id "$@"; fi; }}
dpkg() {{ echo amd64; }}
curl() {{
  local output=""
  while (( $# )); do
    if [[ "$1" == "-o" ]]; then output="$2"; shift 2; else shift; fi
  done
  cp "$FAKE_APPIMAGE" "$output"
}}
install_lm_studio_app
"""
    result = run_bash(script, tmp_path)

    assert result.returncode == 0, result.stderr
    assert (install_dir / "lm-studio").is_file()
    assert stat.S_IMODE(install_dir.stat().st_mode) == 0o755
    assert not (install_dir / "stale").exists()
    assert (install_dir / ".lmstudio-local-agents-version").read_text().strip() == (
        "0.4.21-2"
    )
    assert wrapper.is_file()
    assert not (tmp_path / "squashfs-root").exists()
    resources = install_dir / "resources"
    app = resources / "app.asar"
    assert stat.S_IMODE(resources.stat().st_mode) == 0o755
    assert stat.S_IMODE(app.stat().st_mode) == 0o644

    resources.chmod(0o700)
    app.chmod(0o600)
    fake_appimage.unlink()
    result = run_bash(script, tmp_path)
    assert result.returncode == 0, result.stderr
    assert stat.S_IMODE(resources.stat().st_mode) == 0o755
    assert stat.S_IMODE(app.stat().st_mode) == 0o644
    assert app.read_text() == "nested public resource"
    print(None)


def test_daemon_creates_its_private_workspace_as_target_user(tmp_path):
    """Require the same desktop user to create and execute the vendor installer.

    Parameters: tmp_path - isolated user home and simulated installer identity.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    installer_body = b'#!/bin/sh\nAPP_VERSION="0.1.4-1"\n: > "$HOME/installed"\n'
    installer_hash = hashlib.sha256(installer_body).hexdigest()
    result = run_bash(
        f"""
set -euo pipefail
TARGET_HOME={str(tmp_path)!r}
export LMSTUDIO_DAEMON_INSTALLER_URL="https://example.test/install.sh"
export LMSTUDIO_DAEMON_INSTALLER_SHA256={installer_hash!r}
source {str(LIBRARY)!r}
msg() {{ :; }}
need_cmd() {{ :; }}
lmla_lms_works() {{ test -f "$TARGET_HOME/installed"; }}
mktemp() {{ printf 'Installer created workspace before delegating\\n' >&2; return 41; }}
run_as_target() {{
  case " $* " in
    *" mktemp "*) command "$@" ;;
    *" curl "*)
      local destination="${{@: -1}}"
      printf '#!/bin/sh\\nAPP_VERSION=\\"0.1.4-1\\"\\n: > "$HOME/installed"\\n' > "$destination"
      ;;
    *) command "$@" ;;
  esac
}}
install_lmstudio_daemon
""",
        tmp_path,
    )
    assert result.returncode == 0, result.stderr
    assert (tmp_path / "installed").is_file()
    print(None)


def test_core_reports_failed_daemon_without_configuring_serving(tmp_path):
    """Propagate an installer failure even when the core is in a guard.

    Parameters: tmp_path - isolated installer markers.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    result = run_bash(
        f"""
set -euo pipefail
source {str(LIBRARY)!r}
msg() {{ :; }}
install_lm_studio_app() {{ return 0; }}
install_lmstudio_daemon() {{ return 41; }}
configure_serving() {{ touch "$HOME/served"; }}
if install_lmstudio_core; then exit 0; else exit "$?"; fi
""",
        tmp_path,
    )
    assert result.returncode == 41, result.stderr
    assert not (tmp_path / "served").exists()
    print(None)


def test_default_app_version_tracks_current_stable_linux_release():
    """The clean installer should use the current stable Linux AppImage."""
    source = LIBRARY.read_text(encoding="utf-8")

    assert 'LM_STUDIO_VERSION:-0.4.21-2' in source


def test_defaults_sh_version_matches_appimage_pin():
    """configs/lmstudio/defaults.sh must not drift from the AppImage version pin.

    Parameters: none.
    Returns: None.
    """
    defaults = (ROOT / "configs" / "lmstudio" / "defaults.sh").read_text(encoding="utf-8")
    match = re.search(r'^LM_STUDIO_VERSION="([^"]+)"', defaults, re.MULTILINE)
    assert match, "LM_STUDIO_VERSION missing from configs/lmstudio/defaults.sh"
    pin = re.search(r"LM_STUDIO_VERSION:-([^}\"]+)", LIBRARY.read_text(encoding="utf-8"))
    assert pin, "LM_STUDIO_VERSION fallback pin missing from lib/lm_studio.sh"
    assert match.group(1) == pin.group(1), (
        f"configs/lmstudio/defaults.sh LM_STUDIO_VERSION={match.group(1)} "
        f"drifted from the lib/lm_studio.sh AppImage pin {pin.group(1)}"
    )
    print(None)


def test_app_install_provides_node_for_advanced_model_loading():
    """Clean full installs include Node for the official LM Studio SDK loader."""
    source = LIBRARY.read_text(encoding="utf-8")
    assert "apt_install curl unzip wget xdg-utils nodejs" in source


def test_app_detection_uses_configured_path(tmp_path):
    """Detect an executable LM Studio application in the configured app tree.

    Parameters: tmp_path - fresh application directory and account fixture.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    install_dir = tmp_path / "custom LM Studio"
    install_dir.mkdir()
    script = f"""
export LMSTUDIO_APP_INSTALL_DIR={str(install_dir)!r}
export USER="$(id -un)"
unset SUDO_USER
getent() {{ printf '%s:x:%s:%s::%s:/bin/bash\\n' "$USER" "$(id -u)" "$(id -g)" "$HOME"; }}
export -f getent
bash {str(ROOT / "install.sh")!r} --detect
"""
    absent = run_bash(script, tmp_path)
    assert absent.returncode == 0, absent.stderr
    assert "lm_studio_app\tabsent" in absent.stdout
    for entry in ("lm-studio", "AppRun"):
        binary = install_dir / entry
        binary.write_text("#!/bin/sh\nexit 0\n")
        binary.chmod(0o755)
        detected = run_bash(script, tmp_path)
        assert detected.returncode == 0, (entry, detected.stderr)
        assert "lm_studio_app\tinstalled" in detected.stdout, (entry, detected.stdout)
        binary.unlink()
    print(None)


def test_app_uninstall_respects_configured_path_and_ownership(tmp_path):
    """Remove only the managed GUI tree and leave unrelated app and model files intact.

    Parameters: tmp_path - isolated app directories, model data and command fixtures.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    managed = tmp_path / "managed LM Studio"
    unowned = tmp_path / "unowned"
    link = tmp_path / "symlink"
    models = tmp_path / ".lmstudio/models"
    for directory in (managed, unowned, models):
        directory.mkdir(parents=True)
    binary = managed / "lm-studio"
    binary.write_text("#!/bin/sh\nexit 0\n")
    binary.chmod(0o755)
    (managed / ".lmstudio-local-agents-version").write_text("fixture\n")
    (unowned / "keep").write_text("keep app\n")
    (models / "keep.gguf").write_text("keep weights\n")
    link.symlink_to(managed, target_is_directory=True)
    script = f"""
export USER="$(id -un)"
unset SUDO_USER
export TEST_APP_FIXTURE={str(tmp_path)!r}
getent() {{ printf '%s:x:1000:1000::%s:/bin/bash\\n' "$USER" "$HOME"; }}
id() {{ if [ "$*" = -u ]; then printf '0\\n'; else command id "$@"; fi; }}
rm() {{
  case "${{@: -1}}" in
    "$TEST_APP_FIXTURE"/*) command rm "$@" ;;
    *) printf 'Unexpected removal target: %s\\n' "${{@: -1}}" >&2; return 98 ;;
  esac
}}
export -f getent id rm
bash {str(ROOT / "install.sh")!r} --uninstall lm_studio_app
"""
    for path, expected in ((link, True), (unowned, True), (managed, False), (managed, False)):
        result = run_bash(f"export LMSTUDIO_APP_INSTALL_DIR={str(path)!r}\n{script}", tmp_path)
        assert (result.returncode != 0) == expected, (path, result.stdout, result.stderr)
        if expected:
            assert "Refusing to remove" in result.stdout + result.stderr, result.stderr
            assert binary.is_file()
        else:
            assert not managed.exists()
        assert (unowned / "keep").read_text() == "keep app\n"
        assert (models / "keep.gguf").read_text() == "keep weights\n"
        assert link.is_symlink()
    print(None)


def test_rustup_bootstrap_pins_rustup_init_sha256():
    """The rust bootstrap must not pipe sh.rustup.rs into a shell.

    Parameters: none.
    Returns: None.
    """
    print("parameters=none")
    source = LIBRARY.read_text(encoding="utf-8")
    assert "sh.rustup.rs" not in source
    assert (
        'RUSTUP_INIT_X86_64_SHA256="b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55"'
        in source
    )
    assert (
        'RUSTUP_INIT_AARCH64_SHA256="9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282"'
        in source
    )
    assert "static.rust-lang.org/rustup/archive/1.29.3" in source
    assert "sha256sum --check --status" in source
    print(None)


def test_rustup_bootstrap_runs_only_a_hash_verified_pinned_binary(tmp_path):
    """A cargo-less host must execute the pinned rustup-init only after its sha256 matches.

    Parameters: tmp_path - isolated target home plus fake rustup-init fixture.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    fake_bootstrap = tmp_path / "rustup-init"
    fake_bootstrap.write_text(
        "#!/bin/sh\n"
        'printf "%s\\n" "$@" > "$HOME/bootstrap-args"\n'
        'mkdir -p "$HOME/.cargo/bin"\n'
        'printf \'#!/bin/sh\\nexit 0\\n\' > "$HOME/.cargo/bin/cargo"\n'
        'chmod 0755 "$HOME/.cargo/bin/cargo"\n',
        encoding="utf-8",
    )
    fake_bootstrap.chmod(0o755)
    fake_hash = hashlib.sha256(fake_bootstrap.read_bytes()).hexdigest()

    def probe(pin: str) -> subprocess.CompletedProcess[str]:
        return run_bash(
            f"""
set -euo pipefail
PATH=/usr/bin:/bin
TARGET_HOME={str(tmp_path)!r}
TARGET_USER=$(id -un)
FAKE_BOOTSTRAP={str(fake_bootstrap)!r}
source {str(LIBRARY)!r}
RUSTUP_INIT_X86_64_SHA256={pin!r}
msg() {{ :; }}
dpkg() {{ echo amd64; }}
run_as_target() {{
  case " $* " in
    *"command -v cargo"*) return 1 ;;
    *) "$@" ;;
  esac
}}
curl() {{
  local output=""
  while (( $# )); do
    if [[ "$1" == "-o" ]]; then output="$2"; shift 2; else shift; fi
  done
  cp "$FAKE_BOOTSTRAP" "$output"
}}
lmla_build_models_cli
""",
            tmp_path,
        )

    ok = probe(fake_hash)
    assert ok.returncode == 0, ok.stderr
    assert (tmp_path / "bootstrap-args").read_text(encoding="utf-8").splitlines() == [
        "-y",
        "--profile",
        "minimal",
        "--no-modify-path",
    ]

    (tmp_path / "bootstrap-args").unlink()
    refused = probe("0" * 64)
    assert refused.returncode == 1, refused.stderr
    assert not (tmp_path / "bootstrap-args").exists()
    print(None)


def test_appimage_sha256_is_pinned_as_a_plain_constant():
    """The x64 AppImage pin must be a source-time constant, not env-derived.

    Parameters: none.
    Returns: None.
    """
    print("parameters=none")
    source = LIBRARY.read_text(encoding="utf-8")
    assert (
        'LMSTUDIO_APPIMAGE_X64_SHA256="1014376d89d668c3814cd20e2b146a076146760ded1ef07b968fb61c58ded355"'
        in source
    )
    assert 'LMSTUDIO_APPIMAGE_X64_SHA256="${' not in source
    print(None)


def test_app_install_refuses_appimage_on_sha256_mismatch(tmp_path):
    """A tampered AppImage must never be extracted or published.

    Parameters: tmp_path - isolated install dir and fake AppImage fixture.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    fake_appimage = tmp_path / "fake.AppImage"
    fake_appimage.write_text("tampered payload", encoding="utf-8")
    fake_appimage.chmod(0o755)
    install_dir = tmp_path / "opt" / "lm-studio"
    install_dir.mkdir(parents=True)
    wrapper = tmp_path / "bin" / "lm-studio"
    script = f"""
set -euo pipefail
TARGET_HOME={str(tmp_path)!r}
TARGET_USER=$(id -un)
FAKE_APPIMAGE={str(fake_appimage)!r}
LMSTUDIO_APP_INSTALL_DIR={str(install_dir)!r}
LMSTUDIO_APP_WRAPPER_PATH={str(wrapper)!r}
source {str(LIBRARY)!r}
# A pin that does not match the downloaded file must refuse the install.
LMSTUDIO_APPIMAGE_X64_SHA256="{'a' * 64}"
msg() {{ printf '%s\n' "$*" >&2; }}
apt_install() {{ :; }}
note_sudo_required() {{ return 1; }}
id() {{ if [[ "${{1:-}}" == -u ]]; then echo 0; else command id "$@"; fi; }}
dpkg() {{ echo amd64; }}
curl() {{
  local output=""
  while (( $# )); do
    if [[ "$1" == "-o" ]]; then output="$2"; shift 2; else shift; fi
  done
  cp "$FAKE_APPIMAGE" "$output"
}}
if install_lm_studio_app; then exit 0; else exit "$?"; fi
"""
    result = run_bash(script, tmp_path)
    assert result.returncode == 1, (result.stdout, result.stderr)
    assert "sha256 mismatch" in result.stdout + result.stderr
    assert not (install_dir / "lm-studio").exists()
    assert not wrapper.exists()
    assert not (tmp_path / "squashfs-root").exists()
    print(None)


def test_app_install_refuses_unpinned_non_x64_appimage(tmp_path):
    """Without a valid pin for the architecture the install must fail closed.

    Parameters: tmp_path - isolated install dir.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    install_dir = tmp_path / "opt" / "lm-studio"
    install_dir.mkdir(parents=True)
    wrapper = tmp_path / "bin" / "lm-studio"
    script = f"""
set -euo pipefail
TARGET_HOME={str(tmp_path)!r}
TARGET_USER=$(id -un)
LMSTUDIO_APP_INSTALL_DIR={str(install_dir)!r}
LMSTUDIO_APP_WRAPPER_PATH={str(wrapper)!r}
source {str(LIBRARY)!r}
unset LMSTUDIO_APPIMAGE_SHA256
msg() {{ printf '%s\n' "$*" >&2; }}
apt_install() {{ :; }}
note_sudo_required() {{ return 1; }}
id() {{ if [[ "${{1:-}}" == -u ]]; then echo 0; else command id "$@"; fi; }}
dpkg() {{ echo arm64; }}
curl() {{ echo "curl must not run without a pin" >&2; return 1; }}
if install_lm_studio_app; then exit 0; else exit "$?"; fi
"""
    result = run_bash(script, tmp_path)
    assert result.returncode == 1, (result.stdout, result.stderr)
    assert "No pinned sha256" in result.stdout + result.stderr
    assert not (install_dir / "lm-studio").exists()
    print(None)


def test_daemon_installer_pins_are_plain_constants():
    """The daemon installer sha256 and daemon version must be source-time pins.

    Parameters: none.
    Returns: None.
    """
    print("parameters=none")
    source = LIBRARY.read_text(encoding="utf-8")
    assert (
        'LMSTUDIO_DAEMON_INSTALLER_PIN_SHA256="f246c6bba95bff7e916efdbfcf99c39742d5b6110b6b92ea9dca9c04af0abf3d"'
        in source
    )
    assert 'LMSTUDIO_DAEMON_INSTALLER_PIN_SHA256="${' not in source
    assert 'LMSTUDIO_DAEMON_VERSION="0.1.4-1"' in source
    assert 'LMSTUDIO_DAEMON_VERSION="${' not in source
    assert "https://lmstudio.ai/install.sh" in source
    print(None)


def _daemon_probe(tmp_path, fake_installer_body: bytes, *, url: str, pin: str):
    """Run install_lmstudio_daemon against a fake installer and return the probe.

    Parameters: tmp_path - isolated target home; fake_installer_body - bytes the
        fake curl serves; url - LMSTUDIO_DAEMON_INSTALLER_URL; pin - the
        LMSTUDIO_DAEMON_INSTALLER_SHA256 value, or "UNSET" to leave it unset.
    Returns: the completed bash probe.
    """
    fake_installer = tmp_path / "fake-install.sh"
    fake_installer.write_bytes(fake_installer_body)
    fake_hash = hashlib.sha256(fake_installer_body).hexdigest()
    pin_value = fake_hash if pin == "MATCH" else pin
    script = f"""
set -euo pipefail
TARGET_HOME={str(tmp_path)!r}
TARGET_USER=$(id -un)
FAKE_INSTALLER={str(fake_installer)!r}
FAKE_HASH={fake_hash!r}
PIN={pin_value!r}
export LMSTUDIO_DAEMON_INSTALLER_URL={url!r}
if [ "$PIN" = "UNSET" ]; then unset LMSTUDIO_DAEMON_INSTALLER_SHA256; else export LMSTUDIO_DAEMON_INSTALLER_SHA256="$PIN"; fi
source {str(LIBRARY)!r}
msg() {{ printf '%s\\n' "$*" >&2; }}
need_cmd() {{ command -v "$1" >/dev/null 2>&1; }}
run_as_target() {{ "$@"; }}
lmla_lms_works() {{ test -f "$TARGET_HOME/lms-works"; }}
curl() {{
  local output=""
  while (( $# )); do
    if [[ "$1" == "-o" ]]; then output="$2"; shift 2; else shift; fi
  done
  cp "$FAKE_INSTALLER" "$output"
}}
if install_lmstudio_daemon; then exit 0; else exit "$?"; fi
"""
    return run_bash(script, tmp_path)


FAKE_DAEMON_INSTALLER = (
    b'#!/bin/sh\n'
    b'APP_VERSION="0.1.4-1"\n'
    b'printf "%s" "$LMSTUDIO_DAEMON_VERSION" > "$HOME/daemon-version"\n'
    b': > "$HOME/lms-works"\n'
)


def test_daemon_installer_refuses_on_sha256_mismatch(tmp_path):
    """The default installer URL keeps its pin; a wrong hash must refuse execution.

    Parameters: tmp_path - isolated target home and fake installer fixture.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    result = _daemon_probe(tmp_path, FAKE_DAEMON_INSTALLER, url="https://lmstudio.ai/install.sh", pin="b" * 64)
    assert result.returncode == 1, (result.stdout, result.stderr)
    assert "sha256 mismatch" in result.stdout + result.stderr
    assert not (tmp_path / "lms-works").exists()
    print(None)


def test_daemon_installer_override_url_requires_a_matching_override_hash(tmp_path):
    """An overridden installer URL without a valid override pin must be rejected.

    Parameters: tmp_path - isolated target home and fake installer fixture.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    for pin in ("UNSET", "", "not-a-hash"):
        result = _daemon_probe(
            tmp_path, FAKE_DAEMON_INSTALLER, url="https://mirror.test/install.sh", pin=pin
        )
        assert result.returncode == 1, (pin, result.stdout, result.stderr)
        assert "LMSTUDIO_DAEMON_INSTALLER_SHA256" in result.stdout + result.stderr
        assert not (tmp_path / "lms-works").exists()
    # With the matching override pin the installer runs and the pinned daemon
    # version is passed through to it.
    ok = _daemon_probe(
        tmp_path, FAKE_DAEMON_INSTALLER, url="https://mirror.test/install.sh", pin="MATCH"
    )
    assert ok.returncode == 0, (ok.stdout, ok.stderr)
    assert (tmp_path / "daemon-version").read_text(encoding="utf-8") == "0.1.4-1"
    print(None)


def test_daemon_installer_refuses_when_app_version_pin_is_missing(tmp_path):
    """A hash-valid installer that does not pin the expected daemon version is refused.

    Parameters: tmp_path - isolated target home and fake installer fixture.
    Returns: None.
    """
    print(f"tmp_path={tmp_path}")
    unpinned = b'#!/bin/sh\nAPP_VERSION="9.9.9-9"\n: > "$HOME/lms-works"\n'
    result = _daemon_probe(
        tmp_path, unpinned, url="https://mirror.test/install.sh", pin="MATCH"
    )
    assert result.returncode == 1, (result.stdout, result.stderr)
    assert "APP_VERSION=0.1.4-1" in result.stdout + result.stderr
    assert not (tmp_path / "lms-works").exists()
    print(None)
