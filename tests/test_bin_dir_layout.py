#!/usr/bin/env python3
"""Structural tests for the LM Studio CLI filesystem layout.

LMLA_BIN_DIR is the single source of truth for where the `lms` CLI lives.
The boot script and external consumers (e.g. agent_command_center's
lmstudio-log-runner) must resolve it from defaults.sh instead of hardcoding
"~/.lmstudio/bin", so a non-default install location only has to change here.
"""

from __future__ import annotations

from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
DEFAULTS = ROOT / "configs" / "lmstudio" / "defaults.sh"
INSTALLER = ROOT / "scripts" / "install_standalone.sh"


def test_defaults_define_overridable_bin_dir():
    """defaults.sh exports an overridable LMLA_BIN_DIR with the conventional default."""
    source = DEFAULTS.read_text(encoding="utf-8")
    assert 'LMLA_BIN_DIR="${LMLA_BIN_DIR:-$HOME/.lmstudio/bin}"' in source


def test_defaults_define_daemon_max_attempts():
    """defaults.sh and the generated serve.env carry the daemon retry budget."""
    assert 'LMLA_DAEMON_MAX_ATTEMPTS="12"' in DEFAULTS.read_text(encoding="utf-8")
    lib = (ROOT / "lib" / "lm_studio.sh").read_text(encoding="utf-8")
    assert 'LMLA_DAEMON_MAX_ATTEMPTS="${LMLA_DAEMON_MAX_ATTEMPTS:-12}"' in lib


def test_defaults_select_qwen_optimized_cuda_runtime():
    """The boot service selects the benchmarked CUDA runtime used for Qwen3."""
    source = DEFAULTS.read_text(encoding="utf-8")
    assert (
        'LMLA_LLM_RUNTIME_ALIAS="llama.cpp-linux-x86_64-nvidia-cuda12-avx2@2.29.1"'
        in source
    )


def test_model_tools_are_installed_with_the_sdk_loader():
    """The switch command and SDK loader are installed side by side."""
    source = (ROOT / "lib" / "lm_studio.sh").read_text(encoding="utf-8")
    assert 'install -D -m 0755 "$LMLA_DIR/target/release/lmstudio-model" "$bin_dir/lmstudio-model"' in source
    assert 'install -D -m 0755 "$LMLA_DIR/scripts/lmstudio_sdk_loader.mjs" "$bin_dir/lmstudio-sdk-loader.mjs"' in source
    assert 'upgrade-catalog --catalog "$catalog_dst" --shipped-catalog "$LMLA_CONFIG_DIR/model-profiles.json"' in source


def test_standalone_installer_defines_shared_helper_session_env():
    """The shared run_as_target helper needs DISPLAY_VAL under set -u."""
    source = INSTALLER.read_text(encoding="utf-8")
    assert 'RUNTIME_DIR="/run/user/${TARGET_UID}"' in source
    assert 'USER_BUS="unix:path=${RUNTIME_DIR}/bus"' in source
    assert 'DISPLAY_VAL="${DISPLAY:-:0}"' in source
