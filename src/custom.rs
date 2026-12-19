//! Custom (user-added) model profiles: source parsing, normalization, and
//! selection payloads.
//!
//! Validation is fail-closed: direct http(s) downloads require a sha256 pin.

use crate::registry::{
    as_int, indexed_hugging_face_path, json_bool, profiles, slugify_id, switch_env_var_for,
};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use url::Url;

/// Derive the raw and slugified model id from a custom spec.
///
/// # Arguments
/// * `spec` - custom model configuration.
///
/// # Returns
/// The `(raw_id, model_id)` pair, or an error when no usable name exists.
fn custom_model_id(spec: &Value) -> Result<(String, String), String> {
    let raw_id = spec.get("id").and_then(Value::as_str).filter(|value| !value.is_empty())
        .or_else(|| spec.get("name").and_then(Value::as_str))
        .unwrap_or("");
    let model_id = slugify_id(raw_id);
    if model_id.is_empty() {
        return Err("a custom model needs a name".into());
    }
    Ok((raw_id.to_string(), model_id))
}

/// Parse and validate the optional download URL of a custom spec.
///
/// # Arguments
/// * `download_url` - the raw download URL text (may be empty).
///
/// # Returns
/// The parsed URL for http(s) URLs with a host, `None` for an empty URL, or an
/// error for anything else.
fn parsed_download_url(download_url: &str) -> Result<Option<Url>, String> {
    if download_url.is_empty() {
        return Ok(None);
    }
    match Url::parse(download_url) {
        Ok(url) if matches!(url.scheme(), "http" | "https") && url.host().is_some() => Ok(Some(url)),
        _ => Err("custom model download URL must be an HTTP(S) URL".into()),
    }
}

/// Extract and validate the optional sha256 pin of a custom spec.
///
/// # Arguments
/// * `spec` - custom model configuration.
///
/// # Returns
/// The trimmed sha256 (empty when absent), or an error when malformed.
fn custom_sha256(spec: &Value) -> Result<String, String> {
    let sha256 = match spec.get("sha256") {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(other) if !other.is_null() => other.to_string(),
        _ => String::new(),
    };
    if !sha256.is_empty() && !Regex::new(r"^[A-Fa-f0-9]{64}$").expect("sha").is_match(&sha256) {
        return Err("custom model sha256 must contain exactly 64 hexadecimal characters".into());
    }
    Ok(sha256)
}

/// Resolve the model_path for a custom profile.
///
/// # Arguments
/// * `spec` - custom model configuration.
/// * `parsed_download` - validated download URL, when present.
/// * `download_url` - raw download URL text.
/// * `model_id` - slugified model id.
///
/// # Returns
/// The explicit model_path, an indexed Hugging Face path, a URL-derived path,
/// or `<model_id>.gguf`.
fn resolve_model_path(spec: &Value, parsed_download: Option<&Url>, download_url: &str, model_id: &str) -> String {
    let mut model_path = spec.get("model_path").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if model_path.is_empty() {
        if let Some(hugging_face_path) = parsed_download.and_then(indexed_hugging_face_path) {
            model_path = hugging_face_path;
        } else if !download_url.is_empty() {
            let base = download_url.split('?').next().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("");
            model_path = if base.is_empty() { format!("{model_id}.gguf") } else { format!("{model_id}/{base}") };
        } else {
            model_path = format!("{model_id}.gguf");
        }
    }
    model_path
}

/// Resolve and validate the switch environment variable of a custom profile.
///
/// # Arguments
/// * `spec` - custom model configuration.
/// * `model_id` - slugified model id (used for the derived default).
///
/// # Returns
/// The switch variable (empty disables switching), or an error when malformed.
fn resolve_switch_env_var(spec: &Value, model_id: &str) -> Result<String, String> {
    let switch_env_var = if spec.get("switch_env_var").is_some() {
        spec.get("switch_env_var").and_then(Value::as_str).unwrap_or("").trim().to_string()
    } else {
        switch_env_var_for(model_id)
    };
    if !switch_env_var.is_empty()
        && !Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").expect("env name").is_match(&switch_env_var)
    {
        return Err(format!("invalid switch environment variable: {switch_env_var}"));
    }
    Ok(switch_env_var)
}

/// Resolve the command name of a custom profile.
///
/// # Arguments
/// * `spec` - custom model configuration.
/// * `raw_id` - the raw (unslugified) name.
///
/// # Returns
/// The explicit command, or the slug with hyphens removed.
fn custom_command(spec: &Value, raw_id: &str) -> String {
    spec.get("command").and_then(Value::as_str).filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| slugify_id(raw_id).replace('-', ""))
}

/// Resolve the display description of a custom profile.
///
/// # Arguments
/// * `spec` - custom model configuration.
/// * `raw_id` - the raw (unslugified) name.
/// * `model_id` - slugified model id.
///
/// # Returns
/// The explicit description, else the name, else the id.
fn custom_description(spec: &Value, raw_id: &str, model_id: &str) -> String {
    spec.get("description").and_then(Value::as_str).filter(|value| !value.is_empty())
        .or_else(|| spec.get("name").and_then(Value::as_str).filter(|value| !value.is_empty()))
        .unwrap_or(if raw_id.is_empty() { model_id } else { raw_id })
        .to_string()
}

/// Build the normalized profile skeleton with defaults and tuning overrides.
///
/// # Arguments
/// * `spec` - custom model configuration.
/// * `model_id` - slugified model id.
/// * `command` - resolved command name.
/// * `description` - resolved description.
/// * `model_key` - resolved model key.
/// * `download_url` - raw download URL text.
/// * `model_path` - resolved model path.
/// * `switch_env_var` - resolved switch variable.
///
/// # Returns
/// The normalized profile with LM Studio tuning defaults applied.
fn base_custom_profile(
    spec: &Value,
    model_id: &str,
    command: &str,
    description: &str,
    model_key: &str,
    download_url: &str,
    model_path: &str,
    switch_env_var: &str,
) -> Value {
    let mut profile = json!({
        "gpu": "max",
        "context_length": 131072,
        "parallel": 1,
        "speculative_draft_mtp": false,
        "ttl": 0,
        "identifier": "",
        "sha256": "",
        "yes": true,
        "id": model_id,
        "command": command,
        "description": description,
        "model_key": model_key,
        "download_url": download_url,
        "model_path": model_path,
        "switch_env_var": switch_env_var,
        "default_install": true,
        "default_keep_on": false,
        "default_main": false,
        "default_startup": false,
        "group": as_int(spec.get("group")),
        "custom": true,
    });
    for key in ["gpu", "context_length", "parallel", "ttl", "identifier", "speculative_draft_mtp"] {
        if let Some(value) = spec.get(key) {
            if !value.is_null() && value.as_str() != Some("") {
                profile[key] = value.clone();
            }
        }
    }
    profile
}

/// Parse a Hugging Face URL or `owner/model@quant` source into a custom profile.
///
/// # Arguments
/// * `source` - raw source text (URL, `.gguf` URL, or `owner/model@quant`).
///
/// # Returns
/// The normalized custom profile, or an error describing the expected form.
pub(crate) fn custom_profile_from_source(source: &str) -> Result<Value, String> {
    let raw = source.trim();
    if raw.is_empty() {
        return Err("enter a Hugging Face URL or owner/model@quant".into());
    }
    let parsed = Url::parse(raw).ok();
    let scheme = parsed.as_ref().map(|url| url.scheme()).unwrap_or("");
    if matches!(scheme, "http" | "https") {
        let url = parsed.as_ref().unwrap();
        if url.path().to_ascii_lowercase().ends_with(".gguf") {
            let name = url
                .path()
                .rsplit('/')
                .next()
                .unwrap_or("")
                .rsplit_once('.')
                .map(|(stem, _)| stem)
                .unwrap_or("");
            return normalize_custom_profile(&json!({"name": name, "download_url": raw}));
        }
        if !matches!(url.host_str().unwrap_or("").to_ascii_lowercase().as_str(), "huggingface.co" | "www.huggingface.co") {
            return Err("repository URLs must be from huggingface.co".into());
        }
        let parts: Vec<&str> = url.path().split('/').filter(|part| !part.is_empty()).collect();
        if parts.len() < 2 {
            return Err("Hugging Face URL must contain owner/model".into());
        }
        let owner = parts[0];
        let model_quant = parts[1];
        let (model, catalog_source) = if let Some((model, quant)) = model_quant.rsplit_once('@') {
            (model.to_string(), format!("{owner}/{model}@{quant}"))
        } else {
            (model_quant.to_string(), raw.to_string())
        };
        let model_key = if !model_quant.contains('@') {
            format!("{owner}/{model}")
        } else {
            catalog_source.clone()
        };
        let mut profile = normalize_custom_profile(&json!({"name": model, "model_key": model_key}))?;
        profile["download_source"] = Value::String(catalog_source);
        return Ok(profile);
    }
    let catalog_source = raw.to_string();
    let direct = Regex::new(r"^[^/\s]+/[^@/\s]+@[^@/\s]+$").expect("catalog pattern");
    if !direct.is_match(&catalog_source) {
        return Err("use owner/model@quant (for example acme/model-GGUF@Q4_K_M)".into());
    }
    let model = catalog_source
        .split_once('/')
        .map(|(_, rest)| rest.rsplit_once('@').map(|(name, _)| name).unwrap_or(rest))
        .unwrap_or("");
    let mut profile = normalize_custom_profile(&json!({"name": model, "model_key": catalog_source}))?;
    profile["download_source"] = Value::String(catalog_source);
    Ok(profile)
}

/// Normalize an explicit or source-derived custom model profile.
///
/// # Arguments
/// * `spec` - custom model configuration including its optional source URL.
///
/// # Returns
/// The normalized profile or validation error.
pub(crate) fn normalize_custom_profile(spec: &Value) -> Result<Value, String> {
    eprintln!("spec_fields={:?}", spec.as_object().map(|object| object.keys().collect::<Vec<_>>()));
    let (raw_id, model_id) = custom_model_id(spec)?;
    let model_key = spec.get("model_key").and_then(Value::as_str).unwrap_or("").trim();
    let model_key = if model_key.is_empty() { model_id.clone() } else { model_key.to_string() };
    let download_url = spec.get("download_url").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let parsed_download = parsed_download_url(&download_url)?;
    let sha256 = custom_sha256(spec)?;
    let model_path = resolve_model_path(spec, parsed_download.as_ref(), &download_url, &model_id);
    let switch_env_var = resolve_switch_env_var(spec, &model_id)?;
    let command = custom_command(spec, &raw_id);
    let description = custom_description(spec, &raw_id, &model_id);
    let mut profile = base_custom_profile(
        spec,
        &model_id,
        &command,
        &description,
        &model_key,
        &download_url,
        &model_path,
        &switch_env_var,
    );
    if !sha256.is_empty() {
        profile["sha256"] = Value::String(sha256.to_ascii_lowercase());
    }
    eprintln!("model_path={:?}", profile.get("model_path"));
    Ok(profile)
}

/// Refuse a custom direct-URL download that carries no sha256 pin (fail closed).
///
/// # Arguments
/// * `profile` - the normalized custom model profile.
///
/// # Returns
/// Ok(()) or a validation error when an http(s) download URL has no sha256.
/// Profiles without a download URL (Hugging Face repo URLs served through
/// `lms get`) keep their existing behavior.
fn require_custom_download_sha256(profile: &Value) -> Result<(), String> {
    let url = profile.get("download_url").and_then(Value::as_str).unwrap_or("").trim();
    if url.is_empty() {
        return Ok(());
    }
    if let Ok(parsed) = Url::parse(url) {
        if matches!(parsed.scheme(), "http" | "https") {
            let sha256 = profile.get("sha256").and_then(Value::as_str).unwrap_or("").trim();
            if sha256.is_empty() {
                return Err(
                    "custom model download URL requires a sha256 pin (set LMSTUDIO_CUSTOM_MODEL_SHA256); refusing to download unverified"
                        .into(),
                );
            }
        }
    }
    Ok(())
}

/// Build an additive selection payload for one consumer-supplied model.
///
/// # Arguments
/// * `registry` - the user's current catalog, whose installed models are kept.
/// * `spec` - custom model fields accepted by `normalize_custom_profile`.
/// * `role` - `main` for a switchable model or `keep-on` for an always-loaded one.
///
/// # Returns
/// The selection payload accepted by `apply_install_selection`, or an error.
pub(crate) fn custom_install_selection(registry: &Value, spec: &Value, role: &str) -> Result<Value, String> {
    if !matches!(role, "main" | "keep-on") {
        return Err(format!("unsupported custom model role: {role}"));
    }
    let custom = if json_bool(spec.get("custom")) {
        spec.clone()
    } else {
        normalize_custom_profile(spec)?
    };
    require_custom_download_sha256(&custom)?;
    let custom_id = custom.get("id").and_then(Value::as_str).unwrap_or("");
    let mut selected = Vec::new();
    let mut autostart = Vec::new();
    let mut current_main = None;
    for profile in profiles(registry) {
        let pid = profile.get("id").and_then(Value::as_str).unwrap_or("");
        if json_bool(profile.get("default_install")) && pid != custom_id {
            selected.push(pid.to_string());
            if json_bool(profile.get("default_keep_on")) || json_bool(profile.get("default_main")) {
                autostart.push(pid.to_string());
            }
        }
        if json_bool(profile.get("default_install")) && json_bool(profile.get("default_main")) && current_main.is_none() {
            current_main = Some(pid.to_string());
        }
    }
    selected.push(custom_id.to_string());
    autostart.push(custom_id.to_string());
    Ok(json!({
        "selected_ids": selected,
        "autostart_ids": autostart,
        "main_id": if role == "main" { custom_id.to_string() } else { current_main.unwrap_or_default() },
        "custom_profiles": [custom],
    }))
}

/// Merge normalized custom profiles into a registry copy and validate the selection.
///
/// # Arguments
/// * `new_registry` - the registry copy being rewritten.
/// * `custom_profiles` - raw or already-normalized custom specs.
///
/// # Returns
/// The set of all known profile ids after the merge.
fn merge_custom_profiles(new_registry: &mut Value, custom_profiles: &[Value]) -> Result<HashSet<String>, String> {
    if !new_registry.get("profiles").and_then(Value::as_array).is_some() {
        new_registry["profiles"] = json!([]);
    }
    let base = new_registry.get_mut("profiles").and_then(Value::as_array_mut).unwrap();
    for spec in custom_profiles {
        let profile = if json_bool(spec.get("custom")) {
            spec.clone()
        } else {
            normalize_custom_profile(spec)?
        };
        let pid = profile.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        base.retain(|item| item.get("id").and_then(Value::as_str) != Some(pid.as_str()));
        base.push(profile);
    }
    Ok(new_registry
        .get("profiles")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
        .collect())
}

/// Validate the selected/autostart id sets against the known ids.
///
/// # Arguments
/// * `known` - all profile ids in the merged registry.
/// * `selected_ids` - requested install ids.
/// * `autostart_ids` - requested boot ids.
///
/// # Returns
/// The `(selected_set, autostart_set)` pair, or an error.
fn validate_selection(known: &HashSet<String>, selected_ids: &[String], autostart_ids: &[String]) -> Result<(HashSet<String>, HashSet<String>), String> {
    let unknown: BTreeSet<_> = selected_ids.iter().filter(|pid| !known.contains(pid.as_str())).cloned().collect();
    if !unknown.is_empty() {
        return Err(format!("unknown model ids: {unknown:?}"));
    }
    let selected_set: HashSet<_> = selected_ids.iter().cloned().collect();
    let autostart_set: HashSet<_> = autostart_ids.iter().cloned().collect();
    let extra: BTreeSet<_> = autostart_set.difference(&selected_set).cloned().collect();
    if !extra.is_empty() {
        return Err(format!("autostart models not selected for install: {extra:?}"));
    }
    Ok((selected_set, autostart_set))
}

/// Resolve the main model id for a non-empty selection.
///
/// # Arguments
/// * `new_registry` - the merged registry being rewritten.
/// * `selected_set` - installed ids.
/// * `autostart_ordered` - autostart ids in registry order.
/// * `order` - all ids in registry order.
/// * `main_id` - optional explicit choice that must be selected.
///
/// # Returns
/// The resolved main id, or `None` for an empty selection.
fn resolve_main(
    new_registry: &Value,
    selected_set: &HashSet<String>,
    autostart_ordered: &[String],
    order: Vec<String>,
    main_id: Option<&str>,
) -> Option<String> {
    let mut resolved_main: Option<String> = None;
    if !selected_set.is_empty() {
        if let Some(main_id) = main_id {
            if selected_set.contains(main_id) {
                resolved_main = Some(main_id.to_string());
            }
        }
        if resolved_main.is_none() {
            for profile in new_registry.get("profiles").and_then(Value::as_array).unwrap() {
                let pid = profile.get("id").and_then(Value::as_str).unwrap_or("");
                if selected_set.contains(pid) && json_bool(profile.get("default_main")) {
                    resolved_main = Some(pid.to_string());
                    break;
                }
            }
        }
        if resolved_main.is_none() {
            resolved_main = autostart_ordered.first().cloned().or_else(|| {
                order.into_iter().find(|pid| selected_set.contains(pid))
            });
        }
    }
    resolved_main
}

/// Rewrite every profile's default_* flags to encode the selection.
///
/// # Arguments
/// * `new_registry` - the merged registry being rewritten.
/// * `selected_set` - installed ids.
/// * `autostart_ids` - requested boot ids.
/// * `autostart_set` - autostart ids as a set.
/// * `resolved_main` - the resolved main id.
///
/// # Returns
/// Nothing; mutates the registry in place.
fn apply_selection_flags(
    new_registry: &mut Value,
    selected_set: &HashSet<String>,
    autostart_ids: &[String],
    autostart_set: &HashSet<String>,
    resolved_main: &Option<String>,
) {
    let keep_on: HashSet<String> = autostart_set
        .iter()
        .filter(|pid| Some(pid.as_str()) != resolved_main.as_deref())
        .cloned()
        .collect();
    if let Some(profiles) = new_registry.get_mut("profiles").and_then(Value::as_array_mut) {
        for profile in profiles {
            let pid = profile.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            profile["default_install"] = Value::Bool(selected_set.contains(&pid));
            profile["default_keep_on"] = Value::Bool(keep_on.contains(&pid));
            profile["default_main"] = Value::Bool(Some(&pid) == resolved_main.as_ref());
            profile["default_startup"] = Value::Bool(autostart_ids.iter().any(|id| id == &pid));
        }
    }
}

/// Return a copy of the registry rewritten to encode an install selection.
///
/// # Arguments
/// * `registry` - the base registry (shipped catalog).
/// * `selected_ids` - profile ids to install.
/// * `autostart_ids` - subset of `selected_ids` to load at boot.
/// * `main_id` - optional explicit default active model.
/// * `custom_profiles` - user-added profiles appended before applying the selection.
///
/// # Returns
/// A new registry whose `default_*` flags reflect exactly the selection, or an
/// error when ids are unknown or autostart is not a subset of the selection.
pub(crate) fn apply_install_selection(
    registry: &Value,
    selected_ids: &[String],
    autostart_ids: &[String],
    main_id: Option<&str>,
    custom_profiles: &[Value],
) -> Result<Value, String> {
    let mut new_registry = registry.clone();
    let known = merge_custom_profiles(&mut new_registry, custom_profiles)?;
    let (selected_set, autostart_set) = validate_selection(&known, selected_ids, autostart_ids)?;
    let order: Vec<String> = new_registry
        .get("profiles")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let autostart_ordered: Vec<String> = order.iter().filter(|pid| autostart_set.contains(*pid)).cloned().collect();
    let resolved_main = resolve_main(&new_registry, &selected_set, &autostart_ordered, order, main_id);
    apply_selection_flags(&mut new_registry, &selected_set, autostart_ids, &autostart_set, &resolved_main);
    Ok(new_registry)
}
