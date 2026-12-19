//! Registry loading, profile lookup, and JSON value coercion.
//!
//! Pure helpers over the model registry JSON. Filesystem access is limited to
//! `load_registry`; `lms` work stays in the installer and the model selector.

use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use url::Url;

/// Environment values treated as "on" for switch variables.
pub(crate) const TRUTHY: &[&str] = &["1", "true", "yes", "y", "on"];

/// Fallback top-level switch variable when the registry omits `main_env_var`.
pub(crate) const DEFAULT_MAIN_ENV_VAR: &str = "LMSTUDIO_MAIN_MODEL";

/// Load a registry file and require its `profiles` list.
///
/// # Arguments
/// * `path` - path to the model registry JSON.
///
/// # Returns
/// The parsed registry value, or an error message.
pub(crate) fn load_registry(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let data: Value = serde_json::from_str(&text).map_err(|err| err.to_string())?;
    if !data.get("profiles").and_then(Value::as_array).is_some() {
        return Err("model registry must contain a 'profiles' list".into());
    }
    Ok(data)
}

/// Return the registry's profile list.
///
/// # Arguments
/// * `registry` - the parsed registry.
///
/// # Returns
/// A cloned vector of the `profiles` entries (empty when absent).
pub(crate) fn profiles(registry: &Value) -> Vec<Value> {
    registry
        .get("profiles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Coerce a JSON value to an integer (numbers, numeric strings, bools).
///
/// # Arguments
/// * `value` - the JSON value to coerce.
///
/// # Returns
/// The integer value, or 0 when it cannot be represented.
pub(crate) fn as_int(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(number)) => number.as_i64().unwrap_or(0),
        Some(Value::String(text)) => text.parse().unwrap_or(0),
        Some(Value::Bool(true)) => 1,
        _ => 0,
    }
}

/// Whether an environment value should be treated as enabled.
///
/// # Arguments
/// * `value` - raw environment value (or `None`).
///
/// # Returns
/// True when the normalized value is one of `TRUTHY`.
pub(crate) fn is_truthy(value: Option<&str>) -> bool {
    TRUTHY.contains(&value.unwrap_or("").trim().to_ascii_lowercase().as_str())
}

/// Coerce a JSON value to a boolean (bool, nonzero number, non-empty/non-"0"/non-"false" string).
///
/// # Arguments
/// * `value` - the JSON value to coerce.
///
/// # Returns
/// The coerced boolean.
pub(crate) fn json_bool(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_i64().unwrap_or(0) != 0,
        Some(Value::String(text)) => !text.is_empty() && text != "0" && text.to_ascii_lowercase() != "false",
        _ => false,
    }
}

/// Upgrade shipped profiles while preserving user model-selection choices.
///
/// # Arguments
/// * `installed` - the user's current, possibly customized catalog.
/// * `shipped` - the repository catalog with the newest built-in profiles.
///
/// # Returns
/// An upgraded catalog: built-in artifacts from `shipped`, user choices and
/// unknown/custom profiles retained.
pub(crate) fn upgrade_catalog(installed: &Value, shipped: &Value) -> Result<Value, String> {
    if as_int(installed.get("schema_version")) >= as_int(shipped.get("schema_version")) {
        return Ok(installed.clone());
    }
    let mut result = shipped.clone();
    let installed_by_id: Vec<(String, Value)> = profiles(installed)
        .into_iter()
        .filter_map(|profile| {
            let id = profile.get("id").and_then(Value::as_str)?.to_string();
            Some((id, profile))
        })
        .collect();
    let choice_fields = [
        "switch_env_var",
        "default_install",
        "default_keep_on",
        "default_main",
        "default_startup",
        "group",
    ];
    let installed_schema = as_int(installed.get("schema_version"));
    if let Some(result_profiles) = result.get_mut("profiles").and_then(Value::as_array_mut) {
        for profile in result_profiles.iter_mut() {
            let id = profile.get("id").and_then(Value::as_str).unwrap_or("");
            let Some((_, previous)) = installed_by_id.iter().find(|(pid, _)| pid == id) else {
                continue;
            };
            let install_policy = as_int(profile.get("install_policy_schema"));
            let startup_policy = as_int(profile.get("startup_policy_schema"));
            for field in choice_fields {
                if matches!(field, "default_install" | "default_keep_on" | "default_main")
                    && installed_schema < install_policy
                {
                    continue;
                }
                if field == "default_startup" && installed_schema < startup_policy {
                    continue;
                }
                if let Some(value) = previous.get(field) {
                    profile[field] = value.clone();
                }
            }
        }
    }
    let shipped_ids: HashSet<String> = profiles(shipped)
        .iter()
        .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    if let Some(result_profiles) = result.get_mut("profiles").and_then(Value::as_array_mut) {
        for profile in profiles(installed) {
            let id = profile.get("id").and_then(Value::as_str).unwrap_or("");
            if !shipped_ids.contains(id) {
                result_profiles.push(profile);
            }
        }
    }
    Ok(result)
}

/// Return the registry's top-level `main_env_var`, or the default.
///
/// # Arguments
/// * `registry` - the parsed registry.
///
/// # Returns
/// The configured or default main environment variable name.
pub(crate) fn main_env_var(registry: &Value) -> String {
    registry
        .get("main_env_var")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_MAIN_ENV_VAR)
        .to_string()
}

/// Find a profile by id, command, or model_key.
///
/// # Arguments
/// * `registry` - the parsed registry.
/// * `identifier` - id, command, or model_key to look up.
///
/// # Returns
/// The first matching profile, or `None`.
pub(crate) fn find_profile<'a>(registry: &'a Value, identifier: &str) -> Option<&'a Value> {
    if identifier.is_empty() {
        return None;
    }
    registry
        .get("profiles")
        .and_then(Value::as_array)?
        .iter()
        .find(|profile| {
            ["id", "command", "model_key"]
                .iter()
                .any(|field| profile.get(field).and_then(Value::as_str) == Some(identifier))
        })
}

/// Extract a string list from a JSON value.
///
/// # Arguments
/// * `value` - the JSON value expected to be an array of strings.
///
/// # Returns
/// The string entries (empty when absent or not an array).
pub(crate) fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Render a JSON value the way the Python `str()` renders download fields.
///
/// # Arguments
/// * `value` - the JSON value to render.
///
/// # Returns
/// The Python-style scalar rendering.
pub(crate) fn py_download_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => number.to_string(),
        Value::Null => "None".to_string(),
        other => other.to_string(),
    }
}

/// Slugify a display name into a profile id.
///
/// # Arguments
/// * `value` - raw name or id text.
///
/// # Returns
/// Lowercase hyphen-separated slug.
pub(crate) fn slugify_id(value: &str) -> String {
    let pattern = Regex::new(r"[^a-z0-9]+").expect("slug pattern");
    pattern
        .replace_all(&value.trim().to_ascii_lowercase(), "-")
        .trim_matches('-')
        .to_string()
}

/// Derive the default switch environment variable for a model id.
///
/// # Arguments
/// * `model_id` - the profile id.
///
/// # Returns
/// The `LMSTUDIO_USE_<ID>` variable name.
pub(crate) fn switch_env_var_for(model_id: &str) -> String {
    let pattern = Regex::new(r"[^A-Z0-9]+").expect("env pattern");
    let suffix = pattern
        .replace_all(&model_id.to_ascii_uppercase(), "_")
        .trim_matches('_')
        .to_string();
    format!("LMSTUDIO_USE_{suffix}")
}

/// Map a Hugging Face direct GGUF URL to LM Studio's indexed repository layout.
///
/// # Arguments
/// * `url` - parsed and validated download URL.
///
/// # Returns
/// The repository-relative model path when the source has that layout.
pub(crate) fn indexed_hugging_face_path(url: &Url) -> Option<String> {
    eprintln!("url_host={:?}, url_path_bytes={}", url.host_str(), url.path().len());
    let components: Vec<_> = url.path().trim_start_matches('/').split('/').collect();
    let component = Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]*$").expect("repository segment");
    let result = match components.as_slice() {
        [owner, repo, "resolve", _, .., file]
            if matches!(url.host_str(), Some("huggingface.co" | "www.huggingface.co"))
                && component.is_match(owner)
                && component.is_match(repo)
                && file.to_ascii_lowercase().ends_with(".gguf") =>
        {
            Some(format!("{owner}/{repo}/{file}"))
        }
        _ => None,
    };
    eprintln!("{result:?}");
    result
}
