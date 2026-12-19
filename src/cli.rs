//! Command-line dispatch for the `lmstudio-models` binary.
//!
//! `parse_args` owns raw argument parsing; each command handler owns one
//! operation; `execute` only routes the parsed command.

use crate::boot::{boot_load_specs, download_specs, parse_selection};
use crate::custom::{apply_install_selection, custom_install_selection, custom_profile_from_source};
use crate::plan::{default_plan, resolve_active_main};
use crate::registry::{load_registry, string_list, upgrade_catalog};
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

/// Run one models command.
///
/// # Arguments
/// * `args` - command-line arguments after the program name.
///
/// # Returns
/// Process exit code.
pub fn run(args: Vec<String>) -> i32 {
    match execute(&args) {
        Ok(output) => {
            print!("{output}");
            let _ = io::stdout().flush();
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

/// Route a parsed command to its handler.
///
/// # Arguments
/// * `args` - command-line arguments after the program name.
///
/// # Returns
/// The command's stdout text, or an error message.
fn execute(args: &[String]) -> Result<String, String> {
    let parsed = parse_args(args)?;
    let registry = load_registry(&parsed.catalog)?;
    match parsed.command.as_str() {
        "upgrade-catalog" => cmd_upgrade_catalog(&parsed, &registry),
        "profile-from-source" => Ok(pretty(&custom_profile_from_source(&parsed.source)?)),
        "custom-selection" => cmd_custom_selection(&parsed, &registry),
        "apply-selection" => cmd_apply_selection(&parsed, &registry),
        "active-main" | "keep-on" | "boot-load" | "download-list" | "default-plan" => {
            cmd_plan_based(&parsed.command, &registry)
        }
        other => Err(format!("unknown command: {other}")),
    }
}

/// Run the upgrade-catalog command.
///
/// # Arguments
/// * `parsed` - parsed arguments; `shipped_catalog` must be present.
/// * `registry` - the installed catalog.
///
/// # Returns
/// The upgraded catalog as pretty JSON, or an error message.
fn cmd_upgrade_catalog(parsed: &ParsedArgs, registry: &Value) -> Result<String, String> {
    let shipped = parsed
        .shipped_catalog
        .as_ref()
        .ok_or_else(|| "upgrade-catalog requires --shipped-catalog".to_string())?;
    Ok(pretty(&upgrade_catalog(registry, &load_registry(shipped)?)?))
}

/// Run the custom-selection command.
///
/// # Arguments
/// * `parsed` - parsed arguments carrying the custom model fields.
/// * `registry` - the user's current catalog.
///
/// # Returns
/// The selection payload as pretty JSON, or an error message.
fn cmd_custom_selection(parsed: &ParsedArgs, registry: &Value) -> Result<String, String> {
    let mut spec = if parsed.source.trim().is_empty() {
        json!({
            "name": parsed.name,
            "model_key": parsed.model_key,
            "download_url": parsed.download_url,
            "sha256": parsed.sha256,
        })
    } else {
        custom_profile_from_source(&parsed.source)?
    };
    if parsed.switch_env_set {
        spec["switch_env_var"] = Value::String(parsed.switch_env_var.clone());
    }
    Ok(pretty(&custom_install_selection(
        registry,
        &spec,
        &parsed.role,
    )?))
}

/// Run the apply-selection command, reading the payload from `--selection` or stdin.
///
/// # Arguments
/// * `parsed` - parsed arguments; `selection` is the optional payload file.
/// * `registry` - the base registry.
///
/// # Returns
/// The customized catalog as pretty JSON, or an error message.
fn cmd_apply_selection(parsed: &ParsedArgs, registry: &Value) -> Result<String, String> {
    let raw = match &parsed.selection {
        Some(path) => fs::read_to_string(path).map_err(|err| err.to_string())?,
        None => {
            let mut buffer = String::new();
            io::stdin().read_to_string(&mut buffer).map_err(|err| err.to_string())?;
            buffer
        }
    };
    let choice: Value = serde_json::from_str(if raw.trim().is_empty() { "{}" } else { &raw })
        .map_err(|err| err.to_string())?;
    let selected = string_list(choice.get("selected_ids"));
    let autostart = string_list(choice.get("autostart_ids"));
    let main_id = choice.get("main_id").and_then(Value::as_str).map(str::to_string);
    let customs = choice
        .get("custom_profiles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(pretty(&apply_install_selection(
        registry,
        &selected,
        &autostart,
        main_id.as_deref(),
        &customs,
    )?))
}

/// Run one of the default-plan-based commands.
///
/// # Arguments
/// * `command` - one of active-main, keep-on, boot-load, download-list, default-plan.
/// * `registry` - the parsed registry.
///
/// # Returns
/// The command's stdout text, or an error message.
fn cmd_plan_based(command: &str, registry: &Value) -> Result<String, String> {
    let plan = default_plan(registry)?;
    match command {
        "active-main" => {
            if plan.install_ids.is_empty() {
                Ok(String::new())
            } else {
                let profile = resolve_active_main(registry, &plan, None)?;
                Ok(format!("{}\n", profile["model_key"].as_str().unwrap_or("")))
            }
        }
        "keep-on" => Ok(plan
            .keep_on_model_keys(registry)?
            .into_iter()
            .map(|key| format!("{key}\n"))
            .collect()),
        "boot-load" => Ok(boot_load_specs(registry, &plan, None)?
            .into_iter()
            .map(|spec| format!("{spec}\n"))
            .collect()),
        "download-list" => {
            let selected = parse_selection(&env::var("LMSTUDIO_INSTALL_MODELS").unwrap_or_default());
            let selected_ref = if selected.is_empty() { None } else { Some(selected.as_slice()) };
            Ok(download_specs(registry, selected_ref)?
                .into_iter()
                .map(|line| format!("{line}\n"))
                .collect())
        }
        _ => Ok(pretty(&plan.as_value())),
    }
}

/// Parsed command-line arguments.
struct ParsedArgs {
    command: String,
    catalog: PathBuf,
    shipped_catalog: Option<PathBuf>,
    selection: Option<PathBuf>,
    name: String,
    model_key: String,
    download_url: String,
    source: String,
    sha256: String,
    switch_env_var: String,
    switch_env_set: bool,
    role: String,
}

/// Parse raw arguments into a command plus its flags.
///
/// # Arguments
/// * `args` - command-line arguments after the program name.
///
/// # Returns
/// The parsed arguments, or a usage/error message.
fn parse_args(args: &[String]) -> Result<ParsedArgs, String> {
    if args.is_empty() || args.iter().any(|arg| arg == "-h" || arg == "--help") {
        return Err("usage: lmstudio-models COMMAND --catalog PATH".into());
    }
    let command = args[0].clone();
    let mut catalog = None;
    let mut shipped_catalog = None;
    let mut selection = None;
    let mut name = String::new();
    let mut model_key = String::new();
    let mut download_url = String::new();
    let mut source = String::new();
    let mut sha256 = String::new();
    let mut switch_env_var = String::new();
    let mut switch_env_set = false;
    let mut role = "main".to_string();
    let mut index = 1;
    while index < args.len() {
        let flag = &args[index];
        let value = args.get(index + 1).ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--catalog" => catalog = Some(PathBuf::from(value)),
            "--shipped-catalog" => shipped_catalog = Some(PathBuf::from(value)),
            "--selection" => selection = Some(PathBuf::from(value)),
            "--name" => name = value.clone(),
            "--model-key" => model_key = value.clone(),
            "--download-url" => download_url = value.clone(),
            "--source" => source = value.clone(),
            "--sha256" => sha256 = value.clone(),
            "--switch-env-var" => {
                switch_env_var = value.clone();
                switch_env_set = true;
            }
            "--role" => role = value.clone(),
            other => return Err(format!("unknown argument: {other}")),
        }
        index += 2;
    }
    if !matches!(role.as_str(), "main" | "keep-on") {
        return Err(format!("unsupported custom model role: {role}"));
    }
    Ok(ParsedArgs {
        command,
        catalog: catalog.ok_or_else(|| "--catalog is required".to_string())?,
        shipped_catalog,
        selection,
        name,
        model_key,
        download_url,
        source,
        sha256,
        switch_env_var,
        switch_env_set,
        role,
    })
}

/// Render a JSON value as pretty-printed text with a trailing newline.
///
/// # Arguments
/// * `value` - the JSON value to render.
///
/// # Returns
/// The pretty-printed string.
fn pretty(value: &Value) -> String {
    format!("{}\n", serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string()))
}
