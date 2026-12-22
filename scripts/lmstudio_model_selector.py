#!/usr/bin/env python3
"""Switch the active GPU-resident LM Studio model and persist the choice.

Installed as ``lmstudio-model``. Used by per-model switch wrappers and directly
by users to move the single switchable "main" slot between models. Keep-on models
are loaded separately by the boot script and are not unloaded here.
"""

from __future__ import annotations

import argparse
import json
import os
import time
from pathlib import Path
import subprocess
import sys

from lmla_logging_utils import get_logger, log_call

LOGGER = get_logger("lmstudio_model_selector", "lmstudio_model_selector.log")


def load_profiles(path: Path) -> list[dict]:
    """Load model profiles from the catalog."""
    with path.open(encoding="utf-8") as handle:
        return json.load(handle)["profiles"]


def selected_profile(profiles: list[dict], requested: str | None, state_file: Path) -> dict:
    """Resolve the requested, persisted, or boot-default model profile."""
    selected = requested or ""
    if requested is None and state_file.is_file():
        selected = state_file.read_text(encoding="utf-8").strip()
    if requested is None and not selected:
        fallback = next((profile for profile in profiles if profile.get("boot_preload")), None)
        if fallback is None:
            raise ValueError("no model profile is selected and no boot default is configured")
        selected = fallback["id"]
    for profile in profiles:
        if selected in (profile["id"], profile.get("command"), profile["model_key"]):
            return profile
    raise ValueError(f"Unknown LM Studio model profile: {selected}")


def run_lms(lms: Path, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
    """Run an LM Studio CLI command."""
    return subprocess.run(
        [str(lms), *args],
        check=check,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )


def profile_identifier(profile: dict) -> str:
    """Return the stable API identifier for a profile."""
    return profile.get("identifier") or profile["model_key"]


def uses_advanced_loader(profile: dict) -> bool:
    """Return whether a profile needs load controls absent from ``lms load``."""
    return any(
        profile.get(field) not in (None, "")
        for field in (
            "k_cache_quantization_type",
            "v_cache_quantization_type",
            "context_checkpoints",
            "eval_batch_size",
            "physical_batch_size",
        )
    )


def sdk_loader_args(profile: dict, load_key: str) -> list[str]:
    """Build the official SDK helper command for one advanced model profile."""
    installed_loader = Path(__file__).resolve().with_name("lmstudio-sdk-loader.mjs")
    source_loader = Path(__file__).resolve().with_name("lmstudio_sdk_loader.mjs")
    default_loader = installed_loader if installed_loader.exists() else source_loader
    loader = Path(os.environ.get("LMLA_SDK_LOADER", default_loader))
    args = [
        os.environ.get("NODE_BIN", "node"),
        str(loader),
        "--model", load_key,
        "--identifier", profile_identifier(profile),
        "--context-length", str(profile["context_length"]),
        "--gpu", str(profile["gpu"]),
        "--parallel", str(profile["parallel"]),
        "--ttl", str(profile.get("ttl", 0)),
    ]
    optional = (
        ("k_cache_quantization_type", "--k-cache"),
        ("v_cache_quantization_type", "--v-cache"),
        ("context_checkpoints", "--context-checkpoints"),
        ("eval_batch_size", "--eval-batch-size"),
        ("physical_batch_size", "--physical-batch-size"),
    )
    for field, option in optional:
        if profile.get(field) not in (None, ""):
            args.extend([option, str(profile[field])])
    if profile.get("flash_attention", True):
        args.append("--flash-attention")
    if profile.get("offload_kv_cache_to_gpu", True):
        args.append("--offload-kv-cache")
    if profile.get("speculative_draft_mtp"):
        args.append("--mtp")
    return args


def model_matches_profile(item: dict, profile: dict) -> bool:
    """Return whether an LM Studio catalog item matches a profile."""
    model_path = profile.get("model_path") or ""
    model_key = profile["model_key"]
    identifiers = {
        item.get("modelKey") or "",
        item.get("path") or "",
        item.get("indexedModelIdentifier") or "",
    }
    if model_key in identifiers or model_path in identifiers:
        return True
    if model_path:
        model_name = Path(model_path).name
        return any(value.endswith(model_name) for value in identifiers if value)
    return False


def loaded_model_matches_profile(item: dict, profile: dict) -> bool:
    """Return whether a loaded instance has the requested identifier and artifact.

    LM Studio permits different quantizations to share one public API
    identifier. Matching the identifier alone would therefore leave an old
    quant loaded after the catalog changes its ``load_key``. Require the
    configured artifact path/key as well whenever that metadata is available.

    Args:
        item: One object returned by ``lms ps --json``.
        profile: The requested catalog profile.
    """
    loaded_identifier = item.get("identifier") or ""
    if loaded_identifier and loaded_identifier != profile_identifier(profile):
        return False
    configured_load_key = profile.get("load_key") or ""
    if configured_load_key and item.get("modelKey") == configured_load_key:
        return True
    return model_matches_profile(item, profile)


def resolve_load_key(profile: dict, lms: Path) -> str:
    """Resolve a profile to the local LM Studio model key used by `lms load`."""
    configured_key = profile.get("load_key") or profile["model_key"]
    listed = run_lms(lms, "ls", "--json", check=False)
    if listed.returncode == 0:
        try:
            items = json.loads(listed.stdout)
            exact = [item for item in items if item.get("modelKey") == configured_key]
            if exact:
                return exact[0].get("modelKey") or configured_key
            for item in items:
                if model_matches_profile(item, profile):
                    return item.get("modelKey") or configured_key
        except json.JSONDecodeError:
            LOGGER.warning("Could not parse `lms ls --json`; using configured model key.")
    elif listed.stderr.strip():
        LOGGER.warning("`lms ls --json` failed: %s", listed.stderr.strip())
    return configured_key


@log_call(LOGGER)
def is_model_loaded(profile: dict, lms: Path) -> bool:
    """Return whether LM Studio already serves the profile's exact model."""
    ps_check = run_lms(lms, "ps", "--json", check=False)
    if ps_check.returncode != 0:
        return False
    try:
        loaded_items = json.loads(ps_check.stdout)
    except json.JSONDecodeError:
        return False
    return any(loaded_model_matches_profile(item, profile) for item in loaded_items)


@log_call(LOGGER)
def wait_until_unloaded(keys: tuple[str, ...], lms: Path) -> None:
    """Poll ``lms ps`` until none of the keys is loaded, for at most ten tries."""
    for _ in range(10):
        ps_check = run_lms(lms, "ps", "--json", check=False)
        if ps_check.returncode != 0:
            return
        try:
            loaded_ids = {
                item.get("identifier") or item.get("modelKey")
                for item in json.loads(ps_check.stdout)
            }
            if loaded_ids.isdisjoint(keys):
                return
        except json.JSONDecodeError:
            pass
        time.sleep(0.5)


@log_call(LOGGER)
def lms_load_args(profile: dict, load_key: str) -> list[str]:
    """Return the ``lms load`` arguments for one profile."""
    args = [
        "load",
        "-c",
        str(profile["context_length"]),
        "--gpu",
        str(profile["gpu"]),
        "--parallel",
        str(profile["parallel"]),
        "--identifier",
        profile_identifier(profile),
    ]
    if profile.get("ttl"):
        args.extend(["--ttl", str(profile["ttl"])])
    if profile.get("speculative_draft_mtp"):
        args.append("--speculative-draft-mtp")
    args.extend([load_key, "-y"])
    return args


@log_call(LOGGER)
def load_model(profile: dict, lms: Path) -> subprocess.CompletedProcess[str]:
    """Load one profile and return the CLI result."""
    load_key = resolve_load_key(profile, lms)
    target_identifier = profile_identifier(profile)
    LOGGER.info("Loading LM Studio model: %s", target_identifier)
    # Skipping an already loaded model saves time and avoids "already exists"
    # errors when the initial state check failed.
    if is_model_loaded(profile, lms):
        LOGGER.info("Model already loaded: %s", target_identifier)
        return subprocess.CompletedProcess(args=(), returncode=0, stdout="", stderr="")
    # Evict any existing instance first. The boot script already does this per
    # model, but the runtime switch path needs it too: LM Studio rejects
    # ``lms load`` when the requested identifier is already present, so an
    # explicit unload avoids spurious "already exists" failures.
    keys = (target_identifier, profile["model_key"])
    for unload_key in keys:
        if run_lms(lms, "unload", unload_key, check=False).returncode == 0:
            wait_until_unloaded(keys, lms)
    if uses_advanced_loader(profile):
        LOGGER.info("Using LM Studio SDK loader for advanced cache settings: %s", target_identifier)
        return subprocess.run(
            sdk_loader_args(profile, load_key),
            check=False,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
    return run_lms(lms, *lms_load_args(profile, load_key), check=False)


def switchable_profiles(profiles: list[dict]) -> list[dict]:
    """Return profiles eligible for the switchable main slot (not keep-on)."""
    return [profile for profile in profiles if not profile.get("default_keep_on")]


def switch_model(profile: dict, profiles: list[dict], lms: Path) -> None:
    """Unload the other switchable models and load the selected profile.

    Keep-on profiles (``default_keep_on``) are left loaded so editor autocomplete
    and other always-on models stay available while the main slot changes.
    """
    LOGGER.info("Starting LM Studio server if needed.")
    server_result = run_lms(lms, "server", "start", check=False)
    if server_result.returncode and server_result.stderr.strip():
        LOGGER.warning("`lms server start` returned non-zero: %s", server_result.stderr.strip())
    loaded = run_lms(lms, "ps", "--json", check=False)
    previous = None
    loaded_items = []
    candidates = switchable_profiles(profiles)
    if loaded.returncode == 0:
        try:
            loaded_items = json.loads(loaded.stdout)
            previous = next(
                (
                    candidate for candidate in candidates
                    if any(loaded_model_matches_profile(item, candidate) for item in loaded_items)
                ),
                None,
            )
        except json.JSONDecodeError:
            LOGGER.warning("Could not parse `lms ps --json`; previous model restore will be unavailable.")
    elif loaded.stderr.strip():
        LOGGER.warning("`lms ps --json` failed: %s", loaded.stderr.strip())

    for candidate in candidates:
        if candidate["id"] == profile["id"]:
            continue
        unload_keys = {candidate["model_key"], profile_identifier(candidate)}
        unload_keys.add(resolve_load_key(candidate, lms))
        for unload_key in unload_keys:
            result = run_lms(lms, "unload", unload_key, check=False)
            if result.returncode and result.stderr.strip():
                LOGGER.warning("Failed to unload %s: %s", unload_key, result.stderr.strip())

    desired_identifier = profile_identifier(profile)
    is_currently_loaded = any(
        loaded_model_matches_profile(item, profile) for item in loaded_items
    ) if loaded.returncode == 0 else False
    if is_currently_loaded:
        LOGGER.info("Already active: %s", desired_identifier)
        LOGGER.info("Active LM Studio model: %s", desired_identifier)
        return

    result = load_model(profile, lms)
    if result.returncode:
        sys.stderr.write(result.stderr or result.stdout)
        if previous and previous["id"] != profile["id"]:
            LOGGER.warning("Restoring previous model: %s", profile_identifier(previous))
            restore_result = load_model(previous, lms)
            if restore_result.returncode:
                LOGGER.error("Failed to restore previous model: %s", profile_identifier(previous))
        raise RuntimeError(f"Failed to load LM Studio model: {profile_identifier(profile)}")
    LOGGER.info("Active LM Studio model: %s", profile_identifier(profile))


def default_catalog() -> Path:
    """Return the installed model catalog path."""
    return Path.home() / ".config/lmstudio-local-agents/configs/lmstudio/model-profiles.json"


def main() -> int:
    """Run the command-line entry point."""
    parser = argparse.ArgumentParser()
    parser.add_argument("profile", nargs="?", help="profile id or command")
    parser.add_argument("--restore", action="store_true", help="restore the persisted profile")
    parser.add_argument("--catalog", type=Path)
    parser.add_argument("--state-file", type=Path)
    args = parser.parse_args()

    home = Path.home()
    catalog = args.catalog or default_catalog()
    state_file = args.state_file or home / ".config/lm-studio/selected-model"
    lms = Path(os.environ.get("LMS_CLI", home / ".lmstudio/bin/lms"))
    profiles = load_profiles(catalog)
    if args.restore and args.profile:
        parser.error("--restore cannot be combined with a profile")
    if not args.restore and not args.profile:
        parser.error("a profile or --restore is required")
    profile = selected_profile(profiles, None if args.restore else args.profile, state_file)

    switch_model(profile, profiles, lms)
    state_file.parent.mkdir(parents=True, exist_ok=True)
    state_file.write_text(profile["id"] + "\n", encoding="utf-8")
    print(profile["model_key"])
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, ValueError, RuntimeError) as exc:
        LOGGER.error("lmstudio-model: %s", exc)
        raise SystemExit(1)
