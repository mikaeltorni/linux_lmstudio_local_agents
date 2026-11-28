#!/usr/bin/env python3
"""Contract tests for the repository core (ISC_CORE).

The LM Studio app/CLI, the shared runtime assets, and the lmstudio-serve user
service are not optional features. An ISC_COMPONENTS row is always
deselectable ("on" means pre-selected, not mandatory), so expressing the core
as a component let `--select ''` — or a user who deselects every row in the
master menu — produce an install with no LM Studio and no serving at all.
These tests pin the core to the framework's ISC_CORE hook, which runs first and
unconditionally.
"""

import os
import subprocess
from pathlib import Path

ROOT_DIR = Path(__file__).resolve().parent.parent


def test_standalone_configuration_uses_user_cargo_cache(tmp_path):
    """Check the cache path when Cargo is already installed outside the home.

    Parameters: tmp_path - isolated home, simulated system toolchain and build record.
    Returns: None after both cache-path cases pass.
    """
    print(f"tmp_path={tmp_path}")
    home = tmp_path / "home"
    cargo = tmp_path / "system" / "bin" / "cargo"
    record = tmp_path / "build-environment"
    home.mkdir()
    cargo.parent.mkdir(parents=True)
    cargo.write_text(
        '#!/bin/sh\nprintf "%s\\n" "$CARGO_HOME" "$RUSTUP_HOME" > "$CARGO_PROBE"\nexit 73\n'
    )
    cargo.chmod(0o755)
    environment = dict(os.environ, HOME=str(home), PATH=f"{cargo.parent}:/usr/bin:/bin",
                       CARGO_PROBE=str(record), LMLA_MODEL_SELECTION_JSON='{"selected_ids":[],"autostart_ids":[]}')
    for variable in ("CARGO_HOME", "RUSTUP_HOME", "LMLA_MODELS_CLI"):
        environment.pop(variable, None)
    overrides = {"CARGO_HOME": str(tmp_path / "explicit-cargo"), "RUSTUP_HOME": str(tmp_path / "explicit-rustup")}
    for configured, expected in (({}, [str(home / ".cargo"), str(home / ".rustup")]),
                                 (overrides, list(overrides.values()))):
        result = subprocess.run(
            ["bash", str(ROOT_DIR / "install.sh"), "--configure-component", "models"],
            env={**environment, **configured}, text=True, capture_output=True, check=False,
        )
        assert result.returncode != 0, result.stderr
        assert record.read_text().splitlines() == expected, configured
    print(None)

# Drives the real shared component runtime with every install function stubbed,
# so the test records which entry points a given selection would invoke without
# touching the machine.
PROBE = r"""
set -euo pipefail
SCRIPT_DIR="$1"; MARKER="$2"; shift 2
TARGET_USER="$(id -un)"
TARGET_HOME="$HOME"
RUNTIME_DIR="$TARGET_HOME/runtime"
USER_BUS="unix:path=$RUNTIME_DIR/bus"
DISPLAY_VAL=""
log() { :; }
source "$ISC_FUNCTIONS_DIR/component_loader.sh"
isc_load_helpers
isc_activate_components
source "$SCRIPT_DIR/installer/components.sh"
install_lmstudio_core() { echo core >> "$MARKER"; }
install_models() { echo models >> "$MARKER"; }
install_lm_studio_app() { echo app >> "$MARKER"; }
configure_serving() { echo serve >> "$MARKER"; }
detect_models() { return 1; }
detect_lm_studio_app() { return 1; }
configure_models() { :; }
report_sudo_required() { :; }
component_main "$@"
"""


def run_probe(tmp_path: Path, *args: str) -> list[str]:
    """Run the public component runtime with isolated installation stubs.

    Parameters: tmp_path - temporary state directory; args - public selection flags.
    Returns: installed stub names in execution order.
    """
    print(f'tmp_path={tmp_path} args={args}')
    marker = tmp_path / 'marker.txt'
    marker.write_text('')
    functions_dir = ROOT_DIR / '.installer-support'
    completed = subprocess.run(
        ['bash', '-c', PROBE, 'probe', str(ROOT_DIR), str(marker), *args],
        cwd=ROOT_DIR, text=True, capture_output=True,
        env={'PATH':'/usr/bin:/bin', 'HOME':str(tmp_path),
             'ISC_FUNCTIONS_DIR':str(functions_dir)},
    )
    assert completed.returncode == 0, (completed.stdout, completed.stderr)
    result = marker.read_text().split()
    print(result)
    return result



def test_core_installs_even_when_nothing_is_selected(tmp_path):
    """A blank selection must still install the core, not produce a no-op run."""
    assert run_probe(tmp_path, "--select", "") == ["core"]


def test_core_runs_before_any_component(tmp_path):
    """Check core ordering and receipt creation for a selected component.

    Parameters: tmp_path - isolated target home.
    Returns: None after the recorded order and receipt are verified.
    """
    print(f"tmp_path={tmp_path}")
    ran = run_probe(tmp_path, "--default")

    assert ran[0] == "core", ran
    assert "app" in ran, ran
    receipt = tmp_path / ".local/state/isc/receipts/linux_lmstudio_local_agents/lm_studio_app"
    assert receipt.is_file()
    print(None)


def test_serving_is_not_a_deselectable_component():
    """Serving belongs to the core; a 'serve' row would be deselectable again."""
    result = subprocess.run(
        ["bash", str(ROOT_DIR / "install.sh"), "--list-components"],
        cwd=ROOT_DIR, text=True, capture_output=True, check=False,
    )

    assert result.returncode == 0, result.stderr
    ids = [line.split("\t", 1)[0] for line in result.stdout.splitlines()]
    assert "serve" not in ids, result.stdout
    assert "models" in ids


def test_manifest_declares_the_core_hook():
    """ISC_CORE must be wired, and never faked with the preflight hook."""
    manifest = (ROOT_DIR / "installer" / "components.sh").read_text()

    assert 'ISC_CORE="install_lmstudio_core"' in manifest
    # The word may appear in the explanatory comment; only an assignment is a bug.
    assert "ISC_PREFLIGHT=" not in manifest
