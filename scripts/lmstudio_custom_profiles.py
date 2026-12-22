"""Build and validate catalog profiles for user-added custom models.

Pure helpers behind :mod:`lmstudio_models`, which re-exports the public names.
"""

from __future__ import annotations

import re
import sys
from urllib.parse import urlparse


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
        str: ``LMLA_USE_<UPPER>`` with non-alphanumerics turned into ``_``.
    """
    suffix = re.sub(r"[^A-Z0-9]+", "_", str(model_id).upper()).strip("_")
    return f"LMLA_USE_{suffix}"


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
            "(set LMLA_CUSTOM_MODEL_SHA256); refusing to download unverified"
        )
    print(None, file=sys.stderr)
