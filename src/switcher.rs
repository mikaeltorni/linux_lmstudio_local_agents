//! Switch the active LM Studio model.
//!
//! Profile selection is separate from the `lms` process calls.

use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

pub(crate) struct Outcome {
    pub(crate) code: i32,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// Resolve a profile, ask `lms` to load it, and return the model key.
///
/// Parameters: profile - requested id, omitted when restoring; restore - read the state file;
/// catalog - registry path; state_file - persisted choice; lms - LM Studio CLI.
///
/// Returns: the model key printed by the command.
pub fn switch(profile: Option<&str>, restore: bool, catalog: &Path, state_file: &Path, lms: &Path) -> Result<String, String> {
    if restore && profile.is_some() {
        return Err("--restore cannot be combined with a profile".into());
    }
    if !restore && profile.is_none() {
        return Err("a profile or --restore is required".into());
    }
    let profiles = load_profiles(catalog)?;
    let selected = selected_profile(&profiles, if restore { None } else { profile }, state_file)?;
    switch_model(&selected, &profiles, lms)?;
    if let Some(parent) = state_file.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let id = text(&selected, "id");
    fs::write(state_file, format!("{id}\n")).map_err(|err| err.to_string())?;
    Ok(text(&selected, "model_key"))
}

fn load_profiles(path: &Path) -> Result<Vec<Value>, String> {
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|err| err.to_string())?;
    Ok(value.get("profiles").and_then(Value::as_array).cloned().unwrap_or_default())
}

fn selected_profile(profiles: &[Value], requested: Option<&str>, state_file: &Path) -> Result<Value, String> {
    let mut selected = requested.unwrap_or("").to_string();
    if requested.is_none() && state_file.is_file() {
        selected = fs::read_to_string(state_file).unwrap_or_default().trim().to_string();
    }
    if requested.is_none() && selected.is_empty() {
        selected = profiles.iter().find(|profile| profile.get("boot_preload").and_then(Value::as_bool).unwrap_or(false)).and_then(|profile| profile.get("id").and_then(Value::as_str)).unwrap_or("").to_string();
        if selected.is_empty() {
            return Err("no model profile is selected and no boot default is configured".into());
        }
    }
    profiles.iter().find(|profile| {
        selected == text(profile, "id") || selected == optional(profile, "command") || selected == text(profile, "model_key")
    }).cloned().ok_or_else(|| format!("Unknown LM Studio model profile: {selected}"))
}

/// Load the selected profile and free the slot used by the other switchable models.
///
/// When the load fails, the model that was active before the switch is loaded again.
///
/// Parameters: profile - the requested profile; profiles - every catalog profile; lms - LM Studio CLI.
///
/// Returns: `Ok(())` when the profile is active, or the load failure.
fn switch_model(profile: &Value, profiles: &[Value], lms: &Path) -> Result<(), String> {
    eprintln!("switch_model: profile={} profiles={} lms={}", identifier(profile), profiles.len(), lms.display());
    let _ = run_lms(lms, &["server", "start"]);
    let loaded = run_lms(lms, &["ps", "--json"]);
    let loaded_items = parse_list(&loaded.stdout);
    let candidates: Vec<&Value> = profiles.iter().filter(|item| !item.get("default_keep_on").and_then(Value::as_bool).unwrap_or(false)).collect();
    let previous = candidates.iter().find(|candidate| {
        loaded.code == 0 && loaded_items.iter().any(|item| loaded_matches(item, candidate))
    });
    for candidate in &candidates {
        if text(candidate, "id") == text(profile, "id") {
            continue;
        }
        let mut keys = vec![text(candidate, "model_key"), identifier(candidate)];
        keys.push(resolve_load_key(candidate, lms));
        for key in keys {
            if !key.is_empty() {
                let _ = run_lms(lms, &["unload", &key]);
            }
        }
    }
    if loaded.code == 0 && loaded_items.iter().any(|item| loaded_matches(item, profile)) {
        eprintln!("switch_model: already active");
        return Ok(());
    }
    let result = load_model(profile, lms);
    if result.code != 0 {
        let message = if result.stderr.is_empty() { result.stdout } else { result.stderr };
        if !message.is_empty() {
            eprintln!("{}", message.trim_end());
        }
        if let Some(previous) = previous.filter(|item| text(item, "id") != text(profile, "id")) {
            restore_previous(previous, lms);
        }
        let failure = format!("Failed to load LM Studio model: {}", identifier(profile));
        eprintln!("switch_model: failed");
        return Err(failure);
    }
    eprintln!("switch_model: loaded");
    Ok(())
}

/// Load the previously active model again after a failed switch.
///
/// Parameters: previous - the profile that was active; lms - LM Studio CLI.
///
/// Returns: nothing; a failed restore is reported on stderr.
fn restore_previous(previous: &Value, lms: &Path) {
    eprintln!("restore_previous: previous={} lms={}", identifier(previous), lms.display());
    let restored = load_model(previous, lms);
    if restored.code != 0 {
        eprintln!("Failed to restore previous model: {}", identifier(previous));
    }
    eprintln!("restore_previous: code={}", restored.code);
}

fn load_model(profile: &Value, lms: &Path) -> Outcome {
    let ps = run_lms(lms, &["ps", "--json"]);
    if ps.code == 0 {
        if let Ok(items) = serde_json::from_str::<Vec<Value>>(&ps.stdout) {
            if items.iter().any(|item| loaded_matches(item, profile)) {
                return Outcome { code: 0, stdout: String::new(), stderr: String::new() };
            }
        }
    }
    reload_model(profile, &resolve_load_key(profile, lms), lms)
}

/// Unload a model, wait until it is gone, then load it with its catalog settings.
///
/// Parameters: profile - load settings; load_key - key LM Studio lists; lms - LM Studio CLI.
///
/// Returns: the load command's result.
pub(crate) fn reload_model(profile: &Value, load_key: &str, lms: &Path) -> Outcome {
    eprintln!("reload_model: load_key={load_key}");
    let target = identifier(profile);
    for unload_key in [target.clone(), text(profile, "model_key")] {
        let unload = run_lms(lms, &["unload", &unload_key]);
        if unload.code == 0 {
            for _ in 0..10 {
                let check = run_lms(lms, &["ps", "--json"]);
                if check.code != 0 {
                    break;
                }
                let still = serde_json::from_str::<Vec<Value>>(&check.stdout).unwrap_or_default().iter().any(|item| {
                    let id = item.get("identifier").and_then(Value::as_str).or_else(|| item.get("modelKey").and_then(Value::as_str)).unwrap_or("");
                    id == target || id == text(profile, "model_key")
                });
                if !still {
                    break;
                }
                thread::sleep(Duration::from_millis(500));
            }
        }
    }
    if uses_advanced(profile) {
        let args = sdk_args(profile, load_key);
        let owned: Vec<&str> = args.iter().map(String::as_str).collect();
        return run_command(&owned);
    }
    let mut args = vec![
        "load".to_string(),
        "-c".to_string(),
        number(profile, "context_length"),
        "--gpu".to_string(),
        text(profile, "gpu"),
        "--parallel".to_string(),
        number(profile, "parallel"),
        "--identifier".to_string(),
        target,
    ];
    if profile.get("ttl").and_then(Value::as_i64).unwrap_or(0) != 0 {
        args.push("--ttl".to_string());
        args.push(number(profile, "ttl"));
    }
    if profile.get("speculative_draft_mtp").and_then(Value::as_bool).unwrap_or(false) {
        args.push("--speculative-draft-mtp".to_string());
    }
    args.push(load_key.to_string());
    args.push("-y".to_string());
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    run_lms(lms, &borrowed)
}

fn resolve_load_key(profile: &Value, lms: &Path) -> String {
    find_load_key(profile, lms).unwrap_or_else(|| configured_load_key(profile))
}

/// Read the load key named by a profile.
///
/// Parameters: profile - load settings.
///
/// Returns: `load_key`, or `model_key` when it is empty.
fn configured_load_key(profile: &Value) -> String {
    let key = optional(profile, "load_key");
    let key = if key.is_empty() { text(profile, "model_key") } else { key };
    eprintln!("configured_load_key: {key}");
    key
}

/// Find a downloaded model by its configured key, then by its file.
///
/// Parameters: profile - load settings; lms - LM Studio CLI.
///
/// Returns: the key LM Studio lists, or `None` when the model is not downloaded.
pub(crate) fn find_load_key(profile: &Value, lms: &Path) -> Option<String> {
    let configured = configured_load_key(profile);
    let listed = run_lms(lms, &["ls", "--json"]);
    let items = if listed.code == 0 { parse_list(&listed.stdout) } else { Vec::new() };
    let key = |item: &Value| item.get("modelKey").and_then(Value::as_str).map(str::to_string);
    let found = items.iter().filter_map(key).find(|name| *name == configured)
        .or_else(|| items.iter().find(|item| model_matches(item, profile)).and_then(key));
    eprintln!("find_load_key: {found:?}");
    found
}

fn model_matches(item: &Value, profile: &Value) -> bool {
    let model_path = optional(profile, "model_path");
    let model_key = text(profile, "model_key");
    let values = [
        item.get("modelKey").and_then(Value::as_str).unwrap_or(""),
        item.get("path").and_then(Value::as_str).unwrap_or(""),
        item.get("indexedModelIdentifier").and_then(Value::as_str).unwrap_or(""),
    ];
    if values.contains(&model_key.as_str()) || (!model_path.is_empty() && values.contains(&model_path.as_str())) {
        return true;
    }
    if model_path.is_empty() {
        return false;
    }
    let name = Path::new(&model_path).file_name().and_then(|name| name.to_str()).unwrap_or("");
    values.iter().any(|value| !value.is_empty() && value.ends_with(name))
}

fn loaded_matches(item: &Value, profile: &Value) -> bool {
    let loaded = item.get("identifier").and_then(Value::as_str).unwrap_or("");
    if !loaded.is_empty() && loaded != identifier(profile) {
        return false;
    }
    let configured = optional(profile, "load_key");
    if !configured.is_empty() && item.get("modelKey").and_then(Value::as_str) == Some(configured.as_str()) {
        return true;
    }
    model_matches(item, profile)
}

fn uses_advanced(profile: &Value) -> bool {
    ["k_cache_quantization_type", "v_cache_quantization_type", "context_checkpoints", "eval_batch_size", "physical_batch_size"]
        .iter()
        .any(|field| !optional(profile, field).is_empty())
}

/// Locate the SDK helper: `LMLA_SDK_LOADER`, or the copy in the user's command folder.
///
/// Parameters: none.
///
/// Returns: the helper path.
fn sdk_loader() -> String {
    eprintln!("sdk_loader: parameters=none");
    let path = std::env::var("LMLA_SDK_LOADER").ok().filter(|path| !path.is_empty()).unwrap_or_else(|| {
        format!("{}/.local/bin/lmstudio-sdk-loader.mjs", std::env::var("HOME").unwrap_or_default())
    });
    eprintln!("sdk_loader: {path}");
    path
}

/// Build the command-line arguments for the LM Studio SDK loader.
///
/// Parameters: profile - load settings; load_key - LM Studio model key to load.
/// Returns: argv vector starting with the Node binary and loader script path.
fn sdk_args(profile: &Value, load_key: &str) -> Vec<String> {
    eprintln!("sdk_args: load_key={load_key} identifier={}", identifier(profile));
    let loader = sdk_loader();
    let mut args = vec![
        std::env::var("NODE_BIN").unwrap_or_else(|_| "node".to_string()),
        loader,
        "--model".to_string(),
        load_key.to_string(),
        "--identifier".to_string(),
        identifier(profile),
        "--context-length".to_string(),
        number(profile, "context_length"),
        "--gpu".to_string(),
        text(profile, "gpu"),
        "--parallel".to_string(),
        number(profile, "parallel"),
        "--ttl".to_string(),
        number(profile, "ttl"),
    ];
    for (field, option) in [
        ("k_cache_quantization_type", "--k-cache"),
        ("v_cache_quantization_type", "--v-cache"),
        ("context_checkpoints", "--context-checkpoints"),
        ("eval_batch_size", "--eval-batch-size"),
        ("physical_batch_size", "--physical-batch-size"),
    ] {
        let value = optional(profile, field);
        if !value.is_empty() {
            args.push(option.to_string());
            args.push(value);
        }
    }
    if profile.get("flash_attention").and_then(Value::as_bool).unwrap_or(true) {
        args.push("--flash-attention".to_string());
    }
    if profile.get("offload_kv_cache_to_gpu").and_then(Value::as_bool).unwrap_or(true) {
        args.push("--offload-kv-cache".to_string());
    }
    if profile.get("speculative_draft_mtp").and_then(Value::as_bool).unwrap_or(false) {
        args.push("--mtp".to_string());
    }
    if !profile.get("gpu_strict_vram_cap").and_then(Value::as_bool).unwrap_or(true) {
        args.push("--no-gpu-strict-vram-cap".to_string());
    }
    if !profile.get("keep_model_in_memory").and_then(Value::as_bool).unwrap_or(true) {
        args.push("--no-keep-model-in-memory".to_string());
    }
    eprintln!("sdk_args: count={}", args.len());
    args
}

pub(crate) fn run_lms(lms: &Path, args: &[&str]) -> Outcome {
    let mut command = vec![lms.to_string_lossy().to_string()];
    command.extend(args.iter().map(|arg| (*arg).to_string()));
    let borrowed: Vec<&str> = command.iter().map(String::as_str).collect();
    run_command(&borrowed)
}

fn run_command(args: &[&str]) -> Outcome {
    let Some((program, rest)) = args.split_first() else {
        return Outcome { code: 1, stdout: String::new(), stderr: String::new() };
    };
    match Command::new(program).args(rest).output() {
        Ok(output) => Outcome {
            code: output.status.code().unwrap_or(1),
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        },
        Err(err) => Outcome { code: 1, stdout: String::new(), stderr: err.to_string() },
    }
}

fn parse_list(text: &str) -> Vec<Value> {
    serde_json::from_str(text).unwrap_or_default()
}

fn text(value: &Value, field: &str) -> String {
    match value.get(field) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn optional(value: &Value, field: &str) -> String {
    text(value, field)
}

fn number(value: &Value, field: &str) -> String {
    value.get(field).and_then(Value::as_i64).map(|number| number.to_string()).unwrap_or_else(|| text(value, field))
}

fn identifier(profile: &Value) -> String {
    let explicit = optional(profile, "identifier");
    if explicit.is_empty() { text(profile, "model_key") } else { explicit }
}
