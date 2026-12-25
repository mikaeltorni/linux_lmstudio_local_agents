//! Start the LM Studio daemon and server, then load the models chosen for boot.

use crate::boot::boot_models;
use crate::plan::default_plan;
use crate::registry::load_registry;
use crate::switcher::{find_load_key, reload_model, run_lms};
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

/// Paths and retry limits for one boot.
pub struct Boot<'a> {
    pub lms: &'a Path,
    pub catalog: &'a Path,
    pub selected: &'a Path,
    pub attempts: u64,
    pub settle: Duration,
}

/// Start the server, load every boot model and confirm the server still answers.
///
/// A model that is missing or fails to load is reported and skipped.
///
/// Parameters: boot - paths and retry limits.
///
/// Returns: nothing, or the reason the server could not be started.
pub fn boot(boot: &Boot) -> Result<(), String> {
    eprintln!("boot: lms={} catalog={}", boot.lms.display(), boot.catalog.display());
    if !boot.lms.is_file() {
        return Err(format!("lms not found (expected {})", boot.lms.display()));
    }
    restore_selection(boot.selected);
    if let Some(alias) = env::var("LMLA_LLM_RUNTIME_ALIAS").ok().filter(|alias| !alias.is_empty()) {
        run_lms(boot.lms, &["runtime", "select", &alias]);
    }
    ensure_daemon(boot)?;
    if !start_server(boot)? {
        eprintln!("[boot] server is not up yet; loading models anyway");
    }
    if let Err(error) = load_models(boot) {
        eprintln!("[boot] cannot read the model catalog: {error}");
    }
    if !start_server(boot)? {
        return Err("lms server start failed after retries".into());
    }
    eprintln!("boot: ()");
    Ok(())
}

/// Reuse the last selected model unless a main model or switch variable is already set.
///
/// Parameters: selected - file written by `lmstudio-model`.
///
/// Returns: nothing; `LMLA_MAIN_MODEL` is set when a selection is restored.
fn restore_selection(selected: &Path) {
    eprintln!("restore_selection: {}", selected.display());
    let set = |name: &str, value: &str| !value.is_empty() && (name == "LMLA_MAIN_MODEL" || name.starts_with("LMLA_USE_"));
    if !env::vars_os().any(|(name, value)| set(&name.to_string_lossy(), &value.to_string_lossy())) {
        let model: String = fs::read_to_string(selected).unwrap_or_default().split_whitespace().collect();
        if !model.is_empty() {
            env::set_var("LMLA_MAIN_MODEL", model);
        }
    }
    eprintln!("restore_selection: ()");
}

/// Restart the daemon until the `lms` command can authenticate to it.
///
/// After a cold start the daemon can hold a passkey that `lms` does not know. `lms daemon up`
/// does nothing while that daemon runs, so it is stopped first and writes a matching key when
/// it returns. The key files are never deleted, because `lms` cannot recreate them.
///
/// Parameters: boot - paths and retry limits.
///
/// Returns: nothing, or an error when every attempt failed.
fn ensure_daemon(boot: &Boot) -> Result<(), String> {
    eprintln!("ensure_daemon: attempts={}", boot.attempts);
    let ready = || run_lms(boot.lms, &["ps", "--json"]).code == 0;
    for attempt in 1..=boot.attempts {
        if ready() {
            eprintln!("ensure_daemon: ()");
            return Ok(());
        }
        eprintln!("[boot] LM Studio headless daemon not ready yet (attempt {attempt}/{}); restarting", boot.attempts);
        run_lms(boot.lms, &["server", "stop"]);
        let user = Command::new("id").arg("-u").output().map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());
        if let Some(user) = user.ok().filter(|user| !user.is_empty()) {
            let _ = Command::new("pkill").args(["-u", &user, "-f", "(^|/)llmster( |$)"]).status();
        }
        thread::sleep(Duration::from_secs(2));
        run_lms(boot.lms, &["daemon", "up"]);
        thread::sleep(boot.settle);
    }
    if ready() {
        eprintln!("ensure_daemon: ()");
        return Ok(());
    }
    Err(format!("[boot] LM Studio headless daemon failed to start after {} attempts", boot.attempts))
}

/// Start the server, trying five times and repairing a rejected passkey.
///
/// Parameters: boot - paths and retry limits.
///
/// Returns: whether the server started, or an error when the daemon cannot be repaired.
fn start_server(boot: &Boot) -> Result<bool, String> {
    eprintln!("start_server: lms={}", boot.lms.display());
    for attempt in 1..=5 {
        let mut result = run_lms(boot.lms, &["server", "start"]);
        let message = format!("{}{}", result.stdout, result.stderr);
        if result.code != 0 && message.to_lowercase().contains("invalid passkey") {
            ensure_daemon(boot)?;
            result = run_lms(boot.lms, &["server", "start"]);
        }
        if result.code == 0 {
            eprintln!("start_server: true");
            return Ok(true);
        }
        eprintln!("{}", message.trim_end());
        if attempt < 5 {
            thread::sleep(Duration::from_secs(3));
        }
    }
    eprintln!("start_server: false");
    Ok(false)
}

/// Load the always-on models, then the main model.
///
/// Each model is reloaded even when present, so a service restart applies changed settings.
///
/// Parameters: boot - paths and retry limits.
///
/// Returns: nothing, or a catalog error; single model failures are only reported.
fn load_models(boot: &Boot) -> Result<(), String> {
    eprintln!("load_models: catalog={}", boot.catalog.display());
    let registry = load_registry(boot.catalog)?;
    for model in boot_models(&registry, &default_plan(&registry)?, None)? {
        let name = model["model_key"].as_str().unwrap_or_default();
        let Some(load_key) = find_load_key(&model, boot.lms) else {
            eprintln!("[boot] model not found locally, skipping: {name}");
            continue;
        };
        let loaded = reload_model(&model, &load_key, boot.lms);
        if loaded.code != 0 {
            eprintln!("{}{}[boot] failed to load {name}", loaded.stdout, loaded.stderr);
        }
    }
    eprintln!("load_models: ()");
    Ok(())
}
