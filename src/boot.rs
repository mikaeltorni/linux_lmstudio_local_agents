//! Boot-load and download-list serialization for the LM Studio boot script.
//!
//! Pure record builders over the registry plus a resolved plan; the unit
//! separator keeps empty fields from shifting columns for shell `read`.

use crate::plan::{autostarts_by_default, ModelPlan};
use crate::registry::{as_int, find_profile, is_truthy, json_bool, profiles, py_download_value};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::env;

/// Boot-load spec fields, in wire order.
pub(crate) const BOOT_FIELDS: &[&str] = &[
    "model_key",
    "load_key",
    "model_path",
    "context_length",
    "gpu",
    "parallel",
    "ttl",
    "identifier",
    "speculative_draft_mtp",
    "k_cache_quantization_type",
    "v_cache_quantization_type",
    "context_checkpoints",
    "eval_batch_size",
    "physical_batch_size",
    "flash_attention",
    "offload_kv_cache_to_gpu",
    "gpu_strict_vram_cap",
    "keep_model_in_memory",
];

/// Download-list fields, in wire order.
const DOWNLOAD_FIELDS: &[&str] = &[
    "id",
    "download_url",
    "download_source",
    "model_path",
    "sha256",
];

/// Non-whitespace field separator so Bash preserves empty fields.
pub(crate) const FIELD_SEPARATOR: char = '\u{1f}';

/// Render a JSON scalar for the boot wire format.
///
/// # Arguments
/// * `value` - the JSON value to render.
///
/// # Returns
/// The scalar string form.
fn boot_scalar(value: &Value) -> String {
    match value {
        Value::Bool(flag) => if *flag { "true" } else { "false" }.to_string(),
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Build the boot-load spec lines for the models active at boot.
///
/// Parameters: registry - parsed catalog; plan - resolved plan; env_map - environment, or `None` for the real one.
///
/// Returns: one unit-separated line per active model, or an error message.
pub(crate) fn boot_load_specs(registry: &Value, plan: &ModelPlan, env_map: Option<&serde_json::Map<String, Value>>) -> Result<Vec<String>, String> {
    eprintln!("boot_load_specs: main={}", plan.main_id);
    let lines: Vec<String> = boot_models(registry, plan, env_map)?
        .iter()
        .map(|spec| BOOT_FIELDS.iter().map(|field| boot_scalar(&spec[field])).collect::<Vec<_>>().join(&FIELD_SEPARATOR.to_string()))
        .collect();
    eprintln!("boot_load_specs: count={}", lines.len());
    Ok(lines)
}

/// Put the named main model in place of the switchable model that starts at login.
///
/// Nothing changes when no switchable model starts, so a user who turned startup off keeps it off.
///
/// Parameters: active - startup models, changed in place; main - the named profile.
///
/// Returns: nothing.
fn replace_startup_model(active: &mut Vec<Value>, main: Value) {
    eprintln!("replace_startup_model: count={} main={}", active.len(), main["id"]);
    let keep_on = |profile: &Value| json_bool(profile.get("default_keep_on"));
    if !keep_on(&main) && active.iter().any(|profile| !keep_on(profile)) {
        active.retain(keep_on);
        active.push(main);
    }
    eprintln!("replace_startup_model: ()");
}

/// Resolve the models active at boot with their complete load settings.
///
/// Parameters: registry - parsed catalog; plan - resolved plan; env_map - environment, or `None` for the real one.
///
/// Returns: one object with every `BOOT_FIELDS` key per active model, or an error message.
pub(crate) fn boot_models(registry: &Value, plan: &ModelPlan, env_map: Option<&serde_json::Map<String, Value>>) -> Result<Vec<Value>, String> {
    eprintln!("boot_models: main={}", plan.main_id);
    if plan.install_ids.is_empty() {
        return Ok(Vec::new());
    }
    let lookup = |name: &str| -> Option<String> {
        if let Some(map) = env_map {
            return map.get(name).and_then(Value::as_str).map(str::to_string);
        }
        env::var(name).ok()
    };
    let installed: Vec<Value> = profiles(registry)
        .into_iter()
        .filter(|profile| {
            profile
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|pid| plan.install_ids.iter().any(|id| id == pid))
        })
        .collect();
    let mut active: Vec<Value> = installed.iter().filter(|profile| autostarts_by_default(profile)).cloned().collect();
    let switched = installed.iter().any(|profile| {
        let name = plan.switch_env_vars.get(profile["id"].as_str().unwrap_or("")).and_then(Value::as_str).unwrap_or("");
        !name.is_empty() && is_truthy(lookup(name).as_deref())
    });
    let named = lookup(&plan.main_env_var).filter(|name| !switched && !name.trim().is_empty());
    let main = named.and_then(|name| find_profile(registry, name.trim()).cloned());
    if let Some(main) = main.filter(|main| installed.contains(main)) {
        replace_startup_model(&mut active, main);
    }
    for selected in &installed {
        let pid = selected.get("id").and_then(Value::as_str).unwrap_or("");
        let var = plan.switch_env_vars.get(pid).and_then(Value::as_str).unwrap_or("");
        if var.is_empty() || !is_truthy(lookup(var).as_deref()) {
            continue;
        }
        let group = as_int(selected.get("group"));
        if group != 0 {
            active.retain(|profile| as_int(profile.get("group")) != group);
        }
        if !active.iter().any(|profile| profile.get("id") == selected.get("id")) {
            active.push(selected.clone());
        }
    }
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    for profile in active {
        let pid = profile.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if !seen.insert(pid) {
            continue;
        }
        let model_key = profile.get("model_key").and_then(Value::as_str).unwrap_or("");
        let load_key = profile.get("load_key").and_then(Value::as_str).filter(|value| !value.is_empty()).unwrap_or(model_key);
        let identifier = profile.get("identifier").and_then(Value::as_str).filter(|value| !value.is_empty()).unwrap_or(model_key);
        let spec = json!({
            "model_key": model_key,
            "load_key": load_key,
            "model_path": profile.get("model_path").cloned().unwrap_or(Value::String(String::new())),
            "context_length": profile.get("context_length").cloned().ok_or("missing context_length")?,
            "gpu": profile.get("gpu").cloned().ok_or("missing gpu")?,
            "parallel": profile.get("parallel").cloned().ok_or("missing parallel")?,
            "ttl": profile.get("ttl").cloned().unwrap_or(json!(0)),
            "identifier": identifier,
            "speculative_draft_mtp": profile.get("speculative_draft_mtp").and_then(Value::as_bool).unwrap_or(false),
            "k_cache_quantization_type": profile.get("k_cache_quantization_type").and_then(Value::as_str).unwrap_or(""),
            "v_cache_quantization_type": profile.get("v_cache_quantization_type").and_then(Value::as_str).unwrap_or(""),
            "context_checkpoints": profile.get("context_checkpoints").cloned().unwrap_or(Value::String(String::new())),
            "eval_batch_size": profile.get("eval_batch_size").cloned().unwrap_or(Value::String(String::new())),
            "physical_batch_size": profile.get("physical_batch_size").cloned().unwrap_or(Value::String(String::new())),
            "flash_attention": profile.get("flash_attention").and_then(Value::as_bool).unwrap_or(true),
            "offload_kv_cache_to_gpu": profile.get("offload_kv_cache_to_gpu").and_then(Value::as_bool).unwrap_or(true),
            "gpu_strict_vram_cap": profile.get("gpu_strict_vram_cap").and_then(Value::as_bool).unwrap_or(true),
            "keep_model_in_memory": profile.get("keep_model_in_memory").and_then(Value::as_bool).unwrap_or(true),
        });
        models.push(spec);
    }
    eprintln!("boot_models: count={}", models.len());
    Ok(models)
}

/// Parse a comma/space separated id list.
///
/// # Arguments
/// * `raw` - the raw environment/list text.
///
/// # Returns
/// The whitespace/comma separated ids.
pub(crate) fn parse_selection(raw: &str) -> Vec<String> {
    raw.replace(',', " ")
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// Resolve the installable ids for a selection (or the shipped defaults).
///
/// # Arguments
/// * `registry` - the parsed registry.
/// * `selected` - explicit ids, or `None`/empty for the `default_install` set.
///
/// # Returns
/// The ids in registry order, or an error naming unknown ids.
pub(crate) fn installable_ids(registry: &Value, selected: Option<&[String]>) -> Result<Vec<String>, String> {
    let known: HashSet<String> = profiles(registry)
        .iter()
        .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    if let Some(selected) = selected {
        if !selected.is_empty() {
            let unknown: BTreeSet<_> = selected
                .iter()
                .filter(|pid| !known.contains(pid.as_str()))
                .cloned()
                .collect();
            if !unknown.is_empty() {
                return Err(format!("unknown model ids: {unknown:?}"));
            }
            let wanted: HashSet<_> = selected.iter().cloned().collect();
            return Ok(profiles(registry)
                .into_iter()
                .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
                .filter(|pid| wanted.contains(pid))
                .collect());
        }
    }
    Ok(profiles(registry)
        .into_iter()
        .filter(|profile| json_bool(profile.get("default_install")))
        .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
        .collect())
}

/// Validate and build one download-list row for a companion shard entry.
///
/// Parameters: pid - owning model profile id; entry - JSON object from `extra_files`.
/// Returns: one unit-separated download line, or an error when required fields are missing.
fn extra_file_download_spec(pid: &str, entry: &Value) -> Result<String, String> {
    eprintln!("extra_file_download_spec: pid={pid} is_object={}", entry.is_object());
    let Some(object) = entry.as_object() else {
        return Err(format!("extra_files entry for {pid} must be an object"));
    };
    let url = object.get("download_url").and_then(Value::as_str).unwrap_or("").trim();
    let model_path = object.get("model_path").and_then(Value::as_str).unwrap_or("").trim();
    if url.is_empty() || model_path.is_empty() {
        return Err(format!("extra_files entry for {pid} requires non-empty download_url and model_path"));
    }
    let sha256 = object.get("sha256").map(py_download_value).unwrap_or_default();
    let line = [pid, url, "", model_path, sha256.as_str()].join(&FIELD_SEPARATOR.to_string());
    eprintln!("extra_file_download_spec: model_path={model_path}");
    Ok(line)
}

/// Build the download-list lines for the installable models that have a source.
///
/// Parameters: registry - parsed catalog; selected - explicit ids, or `None`/empty for the `default_install` set.
/// Returns: one unit-separated line per downloadable file (primary plus any `extra_files`).
pub(crate) fn download_specs(registry: &Value, selected: Option<&[String]>) -> Result<Vec<String>, String> {
    eprintln!("download_specs: selected={selected:?}");
    let mut lines = Vec::new();
    for pid in installable_ids(registry, selected)? {
        let Some(profile) = find_profile(registry, &pid) else { continue };
        let has_url = profile.get("download_url").and_then(Value::as_str).is_some_and(|value| !value.is_empty());
        let has_source = profile.get("download_source").and_then(Value::as_str).is_some_and(|value| !value.is_empty());
        if !(has_url || has_source) {
            continue;
        }
        let line = DOWNLOAD_FIELDS
            .iter()
            .map(|field| py_download_value(profile.get(field).unwrap_or(&Value::String(String::new()))))
            .collect::<Vec<_>>()
            .join(&FIELD_SEPARATOR.to_string());
        lines.push(line);
        if let Some(extra) = profile.get("extra_files") {
            let Some(entries) = extra.as_array() else {
                return Err(format!("extra_files for {pid} must be a list"));
            };
            for entry in entries {
                lines.push(extra_file_download_spec(&pid, entry)?);
            }
        }
    }
    eprintln!("download_specs: count={}", lines.len());
    Ok(lines)
}
