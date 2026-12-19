#!/usr/bin/env python3
"""Model registry and selection/resolution logic for LM Studio local agents.

Pure, side-effect-free helpers (all filesystem and ``lms`` I/O lives in the
installer and the model selector) that turn the registry in
``configs/lmstudio/model-profiles.json`` plus a set of install-time choices into a
concrete plan:

  * which models to install (download),
  * which stay loaded at all times ("keep-on"),
  * which model is the switchable "main" slot,
  * and which environment variable switches the active model to each profile.

At runtime the same logic resolves the active main model from the environment, so
the per-model switch variables and the top-level ``main_env_var`` behave
identically in tests and on the machine.

Usage (CLI, consumed by the boot script):
  lmstudio_models.py active-main --catalog model-profiles.json   # prints model_key
  lmstudio_models.py keep-on     --catalog model-profiles.json   # prints model_keys
  lmstudio_models.py default-plan --catalog model-profiles.json  # prints JSON plan
"""

from __future__ import annotations

import argparse
import copy
import json
import os
import re
import sys
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import urlparse

#: Environment values treated as "on" for switch variables.
TRUTHY = {"1", "true", "yes", "y", "on"}

#: Fallback top-level switch variable when the registry omits ``main_env_var``.
DEFAULT_MAIN_ENV_VAR = "LMSTUDIO_MAIN_MODEL"


def is_truthy(value: object) -> bool:
    """Return whether an environment value should be treated as enabled.

    Args:
        value: Raw environment value (or ``None``).

    Returns:
        bool: True when the normalized value is one of :data:`TRUTHY`.
    """
    return str(value if value is not None else "").strip().lower() in TRUTHY


def load_registry(path: str | Path) -> dict:
    """Load and minimally validate the model registry JSON.

    Args:
        path: Path to ``model-profiles.json``.

    Returns:
        dict: The parsed registry.

    Raises:
        ValueError: When the file has no ``profiles`` list.
    """
    with Path(path).open(encoding="utf-8") as handle:
        data = json.load(handle)
    if not isinstance(data.get("profiles"), list):
        raise ValueError("model registry must contain a 'profiles' list")
    return data


def profiles(registry: dict) -> list[dict]:
    """Return the registry's profile list."""
    return list(registry.get("profiles", []))


def upgrade_catalog(installed: dict, shipped: dict) -> dict:
    """Upgrade shipped profiles while preserving user model-selection choices.

    Profiles may declare ``install_policy_schema`` and
    ``startup_policy_schema`` when their shipped installation, active-main, or
    startup defaults change. Older catalogs adopt those defaults once; choices
    made at or after each policy schema continue to survive later upgrades.

    Args:
        installed: The user's current, possibly customized catalog.
        shipped: The repository catalog containing the newest built-in profiles.

    Returns:
        dict: An upgraded catalog. Unknown/custom profiles are retained, while
        built-in model artifacts and serving flags come from ``shipped``.
    """
    installed_schema = int(installed.get("schema_version") or 0)
    if installed_schema >= int(shipped.get("schema_version") or 0):
        return copy.deepcopy(installed)

    result = copy.deepcopy(shipped)
    installed_by_id = {profile.get("id"): profile for profile in profiles(installed)}
    choice_fields = (
        "switch_env_var", "default_install", "default_keep_on", "default_main",
        "default_startup", "group",
    )
    for profile in result["profiles"]:
        previous = installed_by_id.get(profile.get("id"))
        if previous is None:
            continue
        install_policy_schema = int(profile.get("install_policy_schema") or 0)
        startup_policy_schema = int(profile.get("startup_policy_schema") or 0)
        for field in choice_fields:
            if field in {"default_install", "default_keep_on", "default_main"} and installed_schema < install_policy_schema:
                continue
            if field == "default_startup" and installed_schema < startup_policy_schema:
                continue
            if field in previous:
                profile[field] = previous[field]

    shipped_ids = {profile.get("id") for profile in profiles(shipped)}
    result["profiles"].extend(
        copy.deepcopy(profile)
        for profile in profiles(installed)
        if profile.get("id") not in shipped_ids
    )
    return result


def main_env_var(registry: dict) -> str:
    """Return the top-level switch variable name (with a safe default)."""
    return registry.get("main_env_var") or DEFAULT_MAIN_ENV_VAR


def find_profile(registry: dict, identifier: str) -> dict | None:
    """Resolve a profile by id, command, or model_key.

    Args:
        registry: The loaded registry.
        identifier: An id, command alias, or model key.

    Returns:
        dict | None: The matching profile, or ``None``.
    """
    for profile in profiles(registry):
        if identifier and identifier in (profile.get("id"), profile.get("command"), profile.get("model_key")):
            return profile
    return None


@dataclass(frozen=True)
class ModelPlan:
    """A resolved set of install-time model choices.

    Attributes:
        install_ids: Profile ids selected for installation, in registry order.
        keep_on_ids: Subset of ``install_ids`` kept loaded at all times.
        main_id: The default active "main" model id (must be installed).
        switch_env_vars: Mapping of installed model id to its switch variable.
        main_env_var: The top-level variable that names the active main model.
    """

    install_ids: tuple[str, ...]
    keep_on_ids: tuple[str, ...]
    main_id: str
    switch_env_vars: dict[str, str]
    main_env_var: str

    def keep_on_model_keys(self, registry: dict) -> list[str]:
        """Return the model keys for the keep-on models, in registry order."""
        return [find_profile(registry, pid)["model_key"] for pid in self.keep_on_ids]

    def as_dict(self) -> dict:
        """Return a JSON-serializable view of the plan."""
        return {
            "install_ids": list(self.install_ids),
            "keep_on_ids": list(self.keep_on_ids),
            "main_id": self.main_id,
            "switch_env_vars": dict(self.switch_env_vars),
            "main_env_var": self.main_env_var,
        }


def _ordered_ids(registry: dict, ids: set[str]) -> tuple[str, ...]:
    """Return the requested ids in registry order (stable, de-duplicated)."""
    return tuple(p["id"] for p in profiles(registry) if p["id"] in ids)


def build_plan(
    registry: dict,
    *,
    install_ids: list[str],
    keep_on_ids: list[str],
    main_id: str,
    switch_env_vars: dict[str, str] | None = None,
) -> ModelPlan:
    """Build and validate a model plan from explicit choices.

    Args:
        registry: The loaded registry.
        install_ids: Profile ids to install.
        keep_on_ids: Profile ids to keep loaded (must be a subset of installs).
        main_id: The default active main model id (must be installed).
        switch_env_vars: Optional id->variable overrides; missing entries fall
            back to each profile's ``switch_env_var``.

    Returns:
        ModelPlan: The validated plan.

    Raises:
        ValueError: On unknown ids, keep-on/main not installed, or empty install.
    """
    install_set = set(install_ids)
    if not install_set:
        raise ValueError("at least one model must be selected for installation")
    for pid in install_set:
        if find_profile(registry, pid) is None or find_profile(registry, pid)["id"] != pid:
            raise ValueError(f"unknown model id: {pid}")
    keep_on_set = set(keep_on_ids)
    extra_keep = keep_on_set - install_set
    if extra_keep:
        raise ValueError(f"keep-on models not in install set: {sorted(extra_keep)}")
    if main_id not in install_set:
        raise ValueError(f"main model '{main_id}' is not in the install set")

    resolved_switch: dict[str, str] = {}
    for pid in _ordered_ids(registry, install_set):
        override = (switch_env_vars or {}).get(pid)
        resolved_switch[pid] = override or find_profile(registry, pid).get("switch_env_var") or ""

    return ModelPlan(
        install_ids=_ordered_ids(registry, install_set),
        keep_on_ids=_ordered_ids(registry, keep_on_set),
        main_id=main_id,
        switch_env_vars=resolved_switch,
        main_env_var=main_env_var(registry),
    )


def autostarts_by_default(profile: dict) -> bool:
    """Whether a profile is boot-loaded into VRAM by default.

    An explicit ``default_startup`` flag wins so a model can ship
    installed-but-idle while remaining switchable via its ``switch_env_var``.
    Profiles without the key keep the historical behaviour — keep-on and main
    models autostart.
    """
    if "default_startup" in profile:
        return bool(profile.get("default_startup"))
    return bool(profile.get("default_keep_on") or profile.get("default_main"))


def default_plan(registry: dict) -> ModelPlan:
    """Build the default (non-interactive) plan from the registry's flags.

    Installs every ``default_install`` profile, keeps on every
    ``default_keep_on`` profile, and uses the single ``default_main`` profile as
    the active main model.

    Args:
        registry: The loaded registry.

    Returns:
        ModelPlan: The default plan.

    Raises:
        ValueError: When zero or multiple profiles are marked ``default_main``.
    """
    install_ids = [p["id"] for p in profiles(registry) if p.get("default_install")]
    keep_on_ids = [p["id"] for p in profiles(registry) if p.get("default_install") and p.get("default_keep_on")]
    mains = [p["id"] for p in profiles(registry) if p.get("default_install") and p.get("default_main")]
    # A catalog with nothing installed (the "core only" selection) has an empty
    # plan: no models to download, keep on, or boot-load.
    if not install_ids:
        return ModelPlan((), (), "", {}, main_env_var(registry))
    if len(mains) != 1:
        raise ValueError(f"exactly one installed profile must set default_main, found {mains}")
    return build_plan(
        registry,
        install_ids=install_ids,
        keep_on_ids=keep_on_ids,
        main_id=mains[0],
    )


def resolve_active_main(registry: dict, plan: ModelPlan, env: dict[str, str] | None = None) -> dict:
    """Resolve the active main model from the environment.

    Precedence:
      1. the first installed model (registry order) whose ``switch_env_var`` is
         truthy in ``env``;
      2. otherwise the model named by ``main_env_var`` when it is installed;
      3. otherwise ``plan.main_id``.

    Args:
        registry: The loaded registry.
        plan: A resolved plan.
        env: Environment mapping; defaults to ``os.environ``.

    Returns:
        dict: The active main profile.
    """
    environ = os.environ if env is None else env
    for pid in plan.install_ids:
        var = plan.switch_env_vars.get(pid)
        if var and is_truthy(environ.get(var)):
            return find_profile(registry, pid)
    named = (environ.get(plan.main_env_var) or "").strip()
    if named:
        candidate = find_profile(registry, named)
        if candidate and candidate["id"] in plan.install_ids:
            return candidate
    return find_profile(registry, plan.main_id)


#: Fields a boot loader needs to run ``lms load`` for one model, in order.
BOOT_LOAD_FIELDS = (
    "model_key", "load_key", "model_path", "context_length", "gpu", "parallel", "ttl", "identifier",
    "speculative_draft_mtp", "k_cache_quantization_type",
    "v_cache_quantization_type", "context_checkpoints", "eval_batch_size",
    "physical_batch_size", "flash_attention", "offload_kv_cache_to_gpu",
)
# Preserve intentionally empty advanced fields when Bash reads the records.
BOOT_LOAD_FIELD_SEPARATOR = "\x1f"


def boot_load_value(value: object) -> str:
    """Serialize one boot field without Python's shell-hostile title-case bools."""
    if isinstance(value, bool):
        return "true" if value else "false"
    return str(value)


def boot_load_specs(registry: dict, plan: ModelPlan, env: dict[str, str] | None = None) -> list[dict]:
    """Return the models the boot service should load, in load order.

    Keep-on models come first (always loaded), then the resolved active main
    model unless it is already a keep-on model. Each spec carries the ``lms
    load`` flags from the profile.

    Args:
        registry: The loaded registry.
        plan: A resolved plan.
        env: Environment mapping; defaults to ``os.environ``.

    Returns:
        list[dict]: One dict per model with the :data:`BOOT_LOAD_FIELDS` keys.
    """
    if not plan.install_ids:
        return []
    environ = os.environ if env is None else env
    installed = [p for p in profiles(registry) if p["id"] in plan.install_ids]
    active_profiles = [p for p in installed if autostarts_by_default(p)]
    for selected in installed:
        var = plan.switch_env_vars.get(selected["id"])
        if not var or not is_truthy(environ.get(var)):
            continue
        group = int(selected.get("group") or 0)
        if group:
            active_profiles = [p for p in active_profiles if int(p.get("group") or 0) != group]
        if selected not in active_profiles:
            active_profiles.append(selected)

    order: list[dict] = []
    seen: set[str] = set()

    def add(profile: dict) -> None:
        if profile["id"] in seen:
            return
        seen.add(profile["id"])
        order.append({
            "model_key": profile["model_key"],
            "load_key": profile.get("load_key") or profile["model_key"],
            "model_path": profile.get("model_path", ""),
            "context_length": profile["context_length"],
            "gpu": profile["gpu"],
            "parallel": profile["parallel"],
            "ttl": profile.get("ttl", 0),
            "identifier": profile.get("identifier") or profile["model_key"],
            "speculative_draft_mtp": bool(profile.get("speculative_draft_mtp", False)),
            "k_cache_quantization_type": profile.get("k_cache_quantization_type", ""),
            "v_cache_quantization_type": profile.get("v_cache_quantization_type", ""),
            "context_checkpoints": profile.get("context_checkpoints", ""),
            "eval_batch_size": profile.get("eval_batch_size", ""),
            "physical_batch_size": profile.get("physical_batch_size", ""),
            "flash_attention": bool(profile.get("flash_attention", True)),
            "offload_kv_cache_to_gpu": bool(profile.get("offload_kv_cache_to_gpu", True)),
        })

    for profile in active_profiles:
        add(profile)
    return order


def _parse_selection(raw: str | None) -> list[str]:
    """Split a comma/space separated model-id selection string."""
    return [token for token in (raw or "").replace(",", " ").split() if token]


def installable_ids(registry: dict, selected: list[str] | None = None) -> list[str]:
    """Return the model ids to install, in registry order.

    Args:
        registry: The loaded registry.
        selected: Explicit subset of ids; when falsy, every ``default_install``
            profile is used.

    Returns:
        list[str]: Ordered model ids.

    Raises:
        ValueError: When the selection names an unknown id.
    """
    known = {profile["id"] for profile in profiles(registry)}
    if selected:
        unknown = set(selected) - known
        if unknown:
            raise ValueError(f"unknown model ids: {sorted(unknown)}")
        wanted = set(selected)
        return [profile["id"] for profile in profiles(registry) if profile["id"] in wanted]
    return [profile["id"] for profile in profiles(registry) if profile.get("default_install")]


#: Fields the downloader needs per model, in order.
DOWNLOAD_FIELDS = ("id", "download_url", "download_source", "model_path", "sha256")
# A non-whitespace separator is required because Bash collapses adjacent tab
# delimiters and would shift fields when download_source is intentionally empty.
DOWNLOAD_FIELD_SEPARATOR = "\x1f"


def download_specs(registry: dict, selected: list[str] | None = None) -> list[dict]:
    """Return direct-URL or LM Studio catalog download specs."""
    specs = []
    for pid in installable_ids(registry, selected):
        profile = find_profile(registry, pid)
        if profile.get("download_url") or profile.get("download_source"):
            specs.append({field: profile.get(field, "") for field in DOWNLOAD_FIELDS})
    return specs


def slugify_id(value: str) -> str:
    """Return a filesystem/command-safe lowercase slug for a custom model id.

    Args:
        value: Free-text model name typed by the user.

    Returns:
        str: Lowercased value with runs of non-alphanumeric characters collapsed
        to single dashes and leading/trailing dashes stripped.
    """
    slug = re.sub(r"[^a-z0-9]+", "-", str(value).strip().lower()).strip("-")
    return slug


def switch_env_var_for(model_id: str) -> str:
    """Return the per-model switch variable name for a model id.

    Args:
        model_id: A profile id (typically a slug from :func:`slugify_id`).

    Returns:
        str: ``LMSTUDIO_USE_<UPPER>`` with non-alphanumerics turned into ``_``.
    """
    suffix = re.sub(r"[^A-Z0-9]+", "_", str(model_id).upper()).strip("_")
    return f"LMSTUDIO_USE_{suffix}"


def custom_profile_from_source(source: str) -> dict:
    """Build a custom profile from one Hugging Face URL or ``owner/model@quant``.

    A direct ``.gguf`` URL remains a resumable curl download. Hugging Face
    repository URLs require an explicit ``@quant`` suffix and are converted to
    the exact catalog form documented by ``lms get``.
    """
    raw = str(source or "").strip()
    if not raw:
        raise ValueError("enter a Hugging Face URL or owner/model@quant")
    parsed = urlparse(raw)
    if parsed.scheme in {"http", "https"}:
        if parsed.path.lower().endswith(".gguf"):
            name = parsed.path.rsplit("/", 1)[-1].rsplit(".", 1)[0]
            return normalize_custom_profile({"name": name, "download_url": raw})
        if parsed.netloc.lower() not in {"huggingface.co", "www.huggingface.co"}:
            raise ValueError("repository URLs must be from huggingface.co")
        parts = [part for part in parsed.path.split("/") if part]
        if len(parts) < 2:
            raise ValueError("Hugging Face URL must contain owner/model")
        owner, model_quant = parts[0], parts[1]
        if "@" in model_quant:
            model, quant = model_quant.rsplit("@", 1)
            catalog_source = f"{owner}/{model}@{quant}"
        else:
            model = model_quant
            catalog_source = raw
    else:
        catalog_source = raw
        if not re.fullmatch(r"[^/\s]+/[^@/\s]+@[^@/\s]+", catalog_source):
            raise ValueError("use owner/model@quant (for example acme/model-GGUF@Q4_K_M)")
        model = catalog_source.split("/", 1)[1].rsplit("@", 1)[0]
    model_key = f"{owner}/{model}" if parsed.scheme in {"http", "https"} and "@" not in model_quant else catalog_source
    profile = normalize_custom_profile({"name": model, "model_key": model_key})
    profile["download_source"] = catalog_source
    return profile


#: Per-model serving defaults applied to a user-added custom model.
CUSTOM_PROFILE_DEFAULTS = {
    "gpu": "max",
    "context_length": 131072,
    "parallel": 1,
    "speculative_draft_mtp": False,
    "ttl": 0,
    "identifier": "",
    "sha256": "",
    "yes": True,
}


def indexed_hugging_face_path(url) -> str | None:
    """Map a parsed Hugging Face GGUF URL to LM Studio's repository layout.

    Parameters: url - parsed and validated model download URL.
    Returns: the indexed relative model path, or None for other layouts.
    """
    print(f"url_host={url.hostname}, url_path_chars={len(url.path)}", file=sys.stderr)
    owners = {"huggingface.co", "www.huggingface.co"}
    parts = url.path.lstrip("/").split("/")
    result = None
    if url.hostname in owners and len(parts) >= 5 and parts[2] == "resolve":
        owner, repo = parts[:2]
        filename = parts[-1]
        segment = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*")
        if segment.fullmatch(owner) and segment.fullmatch(repo) and filename.lower().endswith(".gguf"):
            result = f"{owner}/{repo}/{filename}"
    print(result, file=sys.stderr)
    return result


def normalize_custom_profile(spec: dict) -> dict:
    """Fill in the download path, switch variable and serving defaults.

    Parameters: spec - partial model configuration including an id or name.
    Returns: a complete custom model profile selected for installation.
    """
    print(f"spec_fields={tuple(spec)}", file=sys.stderr)
    raw_id = spec.get("id") or spec.get("name") or ""
    model_id = slugify_id(raw_id)
    if not model_id:
        raise ValueError("a custom model needs a name")
    model_key = (spec.get("model_key") or "").strip() or model_id
    download_url = (spec.get("download_url") or "").strip()
    parsed_url = urlparse(download_url) if download_url else None
    if parsed_url is not None:
        if parsed_url.scheme not in {"http", "https"} or not parsed_url.netloc:
            raise ValueError("custom model download URL must be an HTTP(S) URL")
    sha256 = str(spec.get("sha256") or "").strip()
    if sha256 and not re.fullmatch(r"[A-Fa-f0-9]{64}", sha256):
        raise ValueError("custom model sha256 must contain exactly 64 hexadecimal characters")
    model_path = (spec.get("model_path") or "").strip()
    if not model_path:
        if parsed_url is not None:
            model_path = indexed_hugging_face_path(parsed_url)
        if not model_path and download_url:
            base = download_url.split("?", 1)[0].rstrip("/").rsplit("/", 1)[-1]
            model_path = f"{model_id}/{base}" if base else f"{model_id}.gguf"
        elif not model_path:
            model_path = f"{model_id}.gguf"

    if "switch_env_var" in spec:
        switch_env_var = str(spec.get("switch_env_var") or "").strip()
    else:
        switch_env_var = switch_env_var_for(model_id)
    if switch_env_var and not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", switch_env_var):
        raise ValueError(f"invalid switch environment variable: {switch_env_var}")

    profile = dict(CUSTOM_PROFILE_DEFAULTS)
    profile.update({
        "id": model_id,
        "command": spec.get("command") or slugify_id(raw_id).replace("-", ""),
        "description": (spec.get("description") or spec.get("name") or raw_id or model_id),
        "model_key": model_key,
        "download_url": download_url,
        "model_path": model_path,
        "switch_env_var": switch_env_var,
        "default_install": True,
        "default_keep_on": False,
        "default_main": False,
        "default_startup": False,
        "group": int(spec.get("group") or 0),
        "custom": True,
    })
    # Allow explicit serving-flag overrides from the spec.
    for key in ("gpu", "context_length", "parallel", "ttl", "identifier", "speculative_draft_mtp"):
        if spec.get(key) not in (None, ""):
            profile[key] = spec[key]
    if sha256:
        profile["sha256"] = sha256.lower()
    print(f"model_path={profile['model_path']}", file=sys.stderr)
    return profile


def require_custom_download_sha256(profile: dict) -> None:
    """Refuse a custom direct-URL download that carries no sha256 pin (fail closed).

    Parameters: profile - a normalized custom model profile.
    Returns: None.
    Raises: ValueError: when the profile downloads from an http(s) URL without a
        sha256. Profiles without a download URL (Hugging Face repo URLs served
        through ``lms get`` / download_source) keep their existing behavior.
    """
    print(f"profile_id={profile.get('id')}, download_url={profile.get('download_url')!r}", file=sys.stderr)
    url = (profile.get("download_url") or "").strip()
    if not url:
        print(None, file=sys.stderr)
        return
    parsed = urlparse(url)
    if parsed.scheme in {"http", "https"} and not (profile.get("sha256") or "").strip():
        raise ValueError(
            "custom model download URL requires a sha256 pin "
            "(set LMSTUDIO_CUSTOM_MODEL_SHA256); refusing to download unverified"
        )
    print(None, file=sys.stderr)


def custom_install_selection(registry: dict, spec: dict, *, role: str) -> dict:
    """Build an additive selection payload for one consumer-supplied model.

    Args:
        registry: The user's current catalog, whose installed models are kept.
        spec: Custom model fields accepted by normalize_custom_profile.
        role: main for a switchable coding model or keep-on for an always-loaded
            autocomplete model.

    Returns:
        dict: Selection payload accepted by apply_install_selection.

    Raises:
        ValueError: When role is unsupported or the custom profile is invalid.
    """
    if role not in {"main", "keep-on"}:
        raise ValueError(f"unsupported custom model role: {role}")
    custom = dict(spec) if spec.get("custom") else normalize_custom_profile(spec)
    require_custom_download_sha256(custom)
    selected = [
        profile["id"] for profile in profiles(registry)
        if profile.get("default_install") and profile["id"] != custom["id"]
    ]
    selected.append(custom["id"])
    autostart = [
        profile["id"] for profile in profiles(registry)
        if profile.get("default_install")
        and (profile.get("default_keep_on") or profile.get("default_main"))
        and profile["id"] != custom["id"]
    ]
    autostart.append(custom["id"])
    current_main = next(
        (
            profile["id"] for profile in profiles(registry)
            if profile.get("default_install") and profile.get("default_main")
        ),
        None,
    )
    return {
        "selected_ids": selected,
        "autostart_ids": autostart,
        "main_id": custom["id"] if role == "main" else current_main,
        "custom_profiles": [custom],
    }


def _merge_custom_profiles(base_profiles: list[dict], custom_profiles: list[dict] | None) -> set[str]:
    """Append normalized custom profiles to the profile list, replacing same-id rows. Parameters: base_profiles - mutable registry profile list; custom_profiles - raw or normalized custom specs. Returns: the set of all known profile ids after the merge.

    Raises:
        ValueError: When a raw custom spec fails normalize_custom_profile.
    """
    print(f"base_profile_count={len(base_profiles)}, custom_profiles={len(custom_profiles or [])}", file=sys.stderr)
    known = {p["id"] for p in base_profiles}
    for spec in custom_profiles or []:
        profile = spec if spec.get("custom") else normalize_custom_profile(spec)
        if profile["id"] in known:
            # Replace an existing profile of the same id (re-adding/editing).
            base_profiles[:] = [p for p in base_profiles if p["id"] != profile["id"]]
        base_profiles.append(profile)
        known.add(profile["id"])
    print(f"return={len(known)} known ids", file=sys.stderr)
    return known


def _validate_selection_ids(known: set[str], selected_ids: list[str], autostart_ids: list[str]) -> tuple[set[str], set[str]]:
    """Validate the selection against the known profile ids. Parameters: known - all profile ids in the merged registry; selected_ids - requested install ids; autostart_ids - requested boot ids. Returns: the (selected_set, autostart_set) pair.

    Raises:
        ValueError: When a selected id is unknown or an autostart id is not selected.
    """
    print(f"known={sorted(known)}, selected_ids={selected_ids}, autostart_ids={autostart_ids}", file=sys.stderr)
    selected = [pid for pid in selected_ids]
    unknown = [pid for pid in selected if pid not in known]
    if unknown:
        raise ValueError(f"unknown model ids: {sorted(set(unknown))}")
    selected_set = set(selected)
    autostart_set = set(autostart_ids)
    extra = autostart_set - selected_set
    if extra:
        raise ValueError(f"autostart models not selected for install: {sorted(extra)}")
    print(f"return=selected={len(selected_set)}, autostart={len(autostart_set)}", file=sys.stderr)
    return selected_set, autostart_set


def _resolve_main_id(
    base_profiles: list[dict],
    selected_set: set[str],
    autostart_ordered: list[str],
    order: list[str],
    main_id: str | None,
) -> str | None:
    """Resolve the default main model id for a non-empty selection. Parameters: base_profiles - merged profile list; selected_set - installed ids; autostart_ordered - autostart ids in registry order; order - all ids in registry order; main_id - optional explicit choice that must be selected. Returns: the resolved main id, or None for an empty selection.

    Precedence: the explicit ``main_id`` when selected, else the selected profile
    flagged ``default_main``, else the first autostarted model, else the first
    selected model.
    """
    print(f"selected_set={sorted(selected_set)}, main_id={main_id}", file=sys.stderr)
    resolved_main = None
    if selected_set:
        if main_id and main_id in selected_set:
            resolved_main = main_id
        if resolved_main is None:
            for p in base_profiles:
                if p["id"] in selected_set and p.get("default_main"):
                    resolved_main = p["id"]
                    break
        if resolved_main is None:
            resolved_main = autostart_ordered[0] if autostart_ordered else next(pid for pid in order if pid in selected_set)
    print(f"return={resolved_main}", file=sys.stderr)
    return resolved_main


def _apply_selection_flags(
    base_profiles: list[dict],
    selected_set: set[str],
    autostart_set: set[str],
    resolved_main: str | None,
) -> None:
    """Rewrite each profile's default_* flags to encode the selection. Parameters: base_profiles - merged profile list; selected_set - installed ids; autostart_set - boot ids; resolved_main - the resolved main id. Returns: None.

    Autostarted models become keep-on models and the resolved main model is
    always loaded too, so a selected-but-not-autostarted model is installed and
    runtime-switchable yet not loaded at boot.
    """
    print(f"selected={len(selected_set)}, autostart={len(autostart_set)}, resolved_main={resolved_main}", file=sys.stderr)
    keep_on = {pid for pid in autostart_set if pid != resolved_main}
    for profile in base_profiles:
        pid = profile["id"]
        profile["default_install"] = pid in selected_set
        profile["default_keep_on"] = pid in keep_on
        profile["default_main"] = pid == resolved_main
        profile["default_startup"] = pid in autostart_set
    print("return=None", file=sys.stderr)


def apply_install_selection(
    registry: dict,
    *,
    selected_ids: list[str],
    autostart_ids: list[str],
    main_id: str | None = None,
    custom_profiles: list[dict] | None = None,
) -> dict:
    """Return a copy of the registry rewritten to encode an install selection. Parameters: registry - the base registry (shipped catalog); selected_ids - profile ids to install; autostart_ids - subset of ``selected_ids`` to load at boot; main_id - optional explicit default active model, derived from ``default_main``/first autostarted/first selected when omitted; custom_profiles - user-added profiles appended before applying the selection. Returns: a new registry dict whose ``default_install``/``default_keep_on``/``default_main`` flags reflect exactly the user's choices, so every downstream consumer (download list, boot-load, switch commands) follows the selection.

    Raises:
        ValueError: When the selection names an unknown id or autostarts a model
            that is not selected.
    """
    print(f"selected_ids={selected_ids}, autostart_ids={autostart_ids}, main_id={main_id}, custom_count={len(custom_profiles or [])}", file=sys.stderr)
    new_registry = copy.deepcopy(registry)
    base_profiles = new_registry.setdefault("profiles", [])
    known = _merge_custom_profiles(base_profiles, custom_profiles)
    selected_set, autostart_set = _validate_selection_ids(known, selected_ids, autostart_ids)

    order = [p["id"] for p in base_profiles]
    autostart_ordered = [pid for pid in order if pid in autostart_set]

    # An empty selection is the "core only" choice: no installs, no main, no
    # boot models. apply_install_selection stays total so a user who picks zero
    # models never crashes the installer.
    resolved_main = _resolve_main_id(base_profiles, selected_set, autostart_ordered, order, main_id)
    _apply_selection_flags(base_profiles, selected_set, autostart_set, resolved_main)
    print(f"return={len(base_profiles)} profiles", file=sys.stderr)
    return new_registry


def build_arg_parser() -> argparse.ArgumentParser:
    """Build the CLI argument parser. Parameters: none. Returns: the configured ArgumentParser covering every subcommand flag.

    The ``download-list`` command honors the ``LMSTUDIO_INSTALL_MODELS``
    environment variable (a comma/space separated list of model ids) so a
    consumer like linux_programming_setup can request only the vibethinker model.
    """
    print("parameters=none", file=sys.stderr)
    parser = argparse.ArgumentParser(description="LM Studio local-agent model resolution.")
    parser.add_argument(
        "command",
        choices=["active-main", "keep-on", "boot-load", "download-list", "default-plan", "apply-selection", "custom-selection", "profile-from-source", "upgrade-catalog"],
    )
    parser.add_argument("--catalog", type=Path, required=True)
    parser.add_argument("--shipped-catalog", type=Path, help="upgrade-catalog: newest built-in registry.")
    parser.add_argument(
        "--selection",
        type=Path,
        help="apply-selection: JSON file with selected_ids/autostart_ids/main_id/custom_profiles.",
    )
    parser.add_argument("--name", default="", help="custom-selection: display name/id.")
    parser.add_argument("--model-key", default="", help="custom-selection: lms model key.")
    parser.add_argument("--download-url", default="", help="custom-selection: GGUF URL.")
    parser.add_argument("--source", default="", help="Hugging Face URL or owner/model@quant.")
    parser.add_argument("--sha256", default="", help="custom-selection: sha256 pin; mandatory for direct http(s) download URLs.")
    parser.add_argument(
        "--switch-env-var",
        default=None,
        help="custom-selection: switch variable; pass an empty value for none.",
    )
    parser.add_argument(
        "--role", choices=["main", "keep-on"], default="main",
        help="custom-selection: runtime role.",
    )
    print("return=parser", file=sys.stderr)
    return parser


def _cmd_upgrade_catalog(args: argparse.Namespace, registry: dict, parser: argparse.ArgumentParser) -> int:
    """Run the upgrade-catalog command. Parameters: args - parsed CLI namespace; registry - the installed catalog; parser - the CLI parser for error reporting. Returns: exit code 0.
    """
    print(f"shipped_catalog={args.shipped_catalog}", file=sys.stderr)
    if args.shipped_catalog is None:
        parser.error("upgrade-catalog requires --shipped-catalog")
    print(json.dumps(upgrade_catalog(registry, load_registry(args.shipped_catalog)), indent=2))
    print("return=0", file=sys.stderr)
    return 0


def _cmd_profile_from_source(args: argparse.Namespace) -> int:
    """Run the profile-from-source command. Parameters: args - parsed CLI namespace. Returns: exit code 0.
    """
    print(f"source={args.source}", file=sys.stderr)
    print(json.dumps(custom_profile_from_source(args.source), indent=2))
    print("return=0", file=sys.stderr)
    return 0


def _cmd_custom_selection(args: argparse.Namespace, registry: dict) -> int:
    """Run the custom-selection command. Parameters: args - parsed CLI namespace; registry - the user's current catalog. Returns: exit code 0.
    """
    print(f"name={args.name}, model_key={args.model_key}, role={args.role}", file=sys.stderr)
    spec = custom_profile_from_source(args.source) if args.source else {
        "name": args.name, "model_key": args.model_key,
        "download_url": args.download_url, "sha256": args.sha256,
    }
    if args.switch_env_var is not None:
        spec["switch_env_var"] = args.switch_env_var
    print(json.dumps(custom_install_selection(registry, spec, role=args.role), indent=2))
    print("return=0", file=sys.stderr)
    return 0


def _cmd_apply_selection(args: argparse.Namespace, registry: dict) -> int:
    """Run the apply-selection command, reading the payload from --selection or stdin. Parameters: args - parsed CLI namespace; registry - the base registry. Returns: exit code 0.
    """
    print(f"selection={args.selection}", file=sys.stderr)
    raw = (args.selection.read_text(encoding="utf-8") if args.selection
           else sys.stdin.read())
    choice = json.loads(raw or "{}")
    customized = apply_install_selection(
        registry,
        selected_ids=choice.get("selected_ids", []),
        autostart_ids=choice.get("autostart_ids", []),
        main_id=choice.get("main_id"),
        custom_profiles=choice.get("custom_profiles", []),
    )
    print(json.dumps(customized, indent=2))
    print("return=0", file=sys.stderr)
    return 0


def _run_plan_command(args: argparse.Namespace, registry: dict) -> int:
    """Run one of the default-plan-based commands. Parameters: args - parsed CLI namespace; registry - the loaded registry. Returns: exit code 0.

    Handles active-main, keep-on, boot-load, download-list, and default-plan.
    """
    print(f"command={args.command}", file=sys.stderr)
    plan = default_plan(registry)
    if args.command == "active-main":
        if plan.install_ids:
            print(resolve_active_main(registry, plan)["model_key"])
    elif args.command == "keep-on":
        for key in plan.keep_on_model_keys(registry):
            print(key)
    elif args.command == "boot-load":
        for spec in boot_load_specs(registry, plan):
            print(BOOT_LOAD_FIELD_SEPARATOR.join(boot_load_value(spec[field]) for field in BOOT_LOAD_FIELDS))
    elif args.command == "download-list":
        selected = _parse_selection(os.environ.get("LMSTUDIO_INSTALL_MODELS"))
        for spec in download_specs(registry, selected):
            print(DOWNLOAD_FIELD_SEPARATOR.join(str(spec[field]) for field in DOWNLOAD_FIELDS))
    else:
        print(json.dumps(plan.as_dict(), indent=2, sort_keys=True))
    print("return=0", file=sys.stderr)
    return 0


def main(argv: list[str] | None = None) -> int:
    """CLI entry point used by the boot script, the downloader, and inspection. Parameters: argv - argument list without the program name, or None for sys.argv. Returns: the process exit code (0 on success).
    """
    print(f"argv={argv}", file=sys.stderr)
    parser = build_arg_parser()
    args = parser.parse_args(argv)

    registry = load_registry(args.catalog)
    if args.command == "upgrade-catalog":
        result = _cmd_upgrade_catalog(args, registry, parser)
    elif args.command == "profile-from-source":
        result = _cmd_profile_from_source(args)
    elif args.command == "custom-selection":
        result = _cmd_custom_selection(args, registry)
    elif args.command == "apply-selection":
        result = _cmd_apply_selection(args, registry)
    else:
        result = _run_plan_command(args, registry)
    print(f"return={result}", file=sys.stderr)
    return result


if __name__ == "__main__":
    raise SystemExit(main())
