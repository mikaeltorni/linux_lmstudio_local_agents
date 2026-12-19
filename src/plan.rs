//! Install-time model plan: which models install, stay on, and hold the main slot.
//!
//! Pure resolution over the registry; runtime environment reads happen only in
//! `resolve_active_main` when no explicit env map is supplied.

use crate::registry::{find_profile, is_truthy, main_env_var, profiles};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};
use std::env;

/// A resolved set of install-time model choices.
pub(crate) struct ModelPlan {
    pub(crate) install_ids: Vec<String>,
    pub(crate) keep_on_ids: Vec<String>,
    pub(crate) main_id: String,
    pub(crate) switch_env_vars: Map<String, Value>,
    pub(crate) main_env_var: String,
}

impl ModelPlan {
    /// Return the model keys of the keep-on models, in registry order.
    ///
    /// # Arguments
    /// * `registry` - the parsed registry.
    ///
    /// # Returns
    /// The keep-on model keys, or an error naming the first missing one.
    pub(crate) fn keep_on_model_keys(&self, registry: &Value) -> Result<Vec<String>, String> {
        self.keep_on_ids
            .iter()
            .map(|pid| {
                find_profile(registry, pid)
                    .and_then(|profile| profile.get("model_key").and_then(Value::as_str))
                    .map(str::to_string)
                    .ok_or_else(|| format!("missing model key for {pid}"))
            })
            .collect()
    }

    /// Return a JSON-serializable view of the plan.
    ///
    /// # Arguments
    /// * none.
    ///
    /// # Returns
    /// The plan as a JSON value.
    pub(crate) fn as_value(&self) -> Value {
        json!({
            "install_ids": self.install_ids,
            "keep_on_ids": self.keep_on_ids,
            "main_id": self.main_id,
            "switch_env_vars": self.switch_env_vars,
            "main_env_var": self.main_env_var,
        })
    }
}

/// Return the requested ids in registry order (stable, de-duplicated).
///
/// # Arguments
/// * `registry` - the parsed registry.
/// * `ids` - the requested profile ids.
///
/// # Returns
/// The matching ids in registry order.
fn ordered_ids(registry: &Value, ids: &HashSet<String>) -> Vec<String> {
    profiles(registry)
        .into_iter()
        .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
        .filter(|pid| ids.contains(pid))
        .collect()
}

/// Build and validate a model plan from explicit choices.
///
/// # Arguments
/// * `registry` - the parsed registry.
/// * `install_ids` - profile ids to install.
/// * `keep_on_ids` - profile ids to keep loaded (subset of installs).
/// * `main_id` - the default active main model id (must be installed).
/// * `switch_env_vars` - optional id to variable overrides.
///
/// # Returns
/// The validated plan, or an error message.
pub(crate) fn build_plan(
    registry: &Value,
    install_ids: &[String],
    keep_on_ids: &[String],
    main_id: &str,
    switch_env_vars: Option<&Map<String, Value>>,
) -> Result<ModelPlan, String> {
    let install_set: HashSet<String> = install_ids.iter().cloned().collect();
    if install_set.is_empty() {
        return Err("at least one model must be selected for installation".into());
    }
    for pid in &install_set {
        match find_profile(registry, pid) {
            Some(profile) if profile.get("id").and_then(Value::as_str) == Some(pid) => {}
            _ => return Err(format!("unknown model id: {pid}")),
        }
    }
    let keep_on_set: HashSet<String> = keep_on_ids.iter().cloned().collect();
    let extra: BTreeSet<_> = keep_on_set.difference(&install_set).cloned().collect();
    if !extra.is_empty() {
        return Err(format!("keep-on models not in install set: {extra:?}"));
    }
    if !install_set.contains(main_id) {
        return Err(format!("main model '{main_id}' is not in the install set"));
    }
    let mut resolved = Map::new();
    for pid in ordered_ids(registry, &install_set) {
        let override_value = switch_env_vars
            .and_then(|values| values.get(&pid))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let fallback = find_profile(registry, &pid)
            .and_then(|profile| profile.get("switch_env_var"))
            .and_then(Value::as_str)
            .unwrap_or("");
        resolved.insert(pid, Value::String(override_value.unwrap_or(fallback).to_string()));
    }
    Ok(ModelPlan {
        install_ids: ordered_ids(registry, &install_set),
        keep_on_ids: ordered_ids(registry, &keep_on_set),
        main_id: main_id.to_string(),
        switch_env_vars: resolved,
        main_env_var: main_env_var(registry),
    })
}

/// Whether a profile is boot-loaded into VRAM by default.
///
/// # Arguments
/// * `profile` - a registry profile.
///
/// # Returns
/// True when `default_startup` says so, else when keep-on or main is set.
pub(crate) fn autostarts_by_default(profile: &Value) -> bool {
    if profile.get("default_startup").is_some() {
        return crate::registry::json_bool(profile.get("default_startup"));
    }
    crate::registry::json_bool(profile.get("default_keep_on")) || crate::registry::json_bool(profile.get("default_main"))
}

/// Build the default (non-interactive) plan from the registry's flags.
///
/// # Arguments
/// * `registry` - the parsed registry.
///
/// # Returns
/// The default plan, or an error when zero or multiple profiles set `default_main`.
pub(crate) fn default_plan(registry: &Value) -> Result<ModelPlan, String> {
    let install_ids: Vec<String> = profiles(registry)
        .into_iter()
        .filter(|profile| crate::registry::json_bool(profile.get("default_install")))
        .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let keep_on_ids: Vec<String> = profiles(registry)
        .into_iter()
        .filter(|profile| crate::registry::json_bool(profile.get("default_install")) && crate::registry::json_bool(profile.get("default_keep_on")))
        .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let mains: Vec<String> = profiles(registry)
        .into_iter()
        .filter(|profile| crate::registry::json_bool(profile.get("default_install")) && crate::registry::json_bool(profile.get("default_main")))
        .filter_map(|profile| profile.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    if install_ids.is_empty() {
        return Ok(ModelPlan {
            install_ids: Vec::new(),
            keep_on_ids: Vec::new(),
            main_id: String::new(),
            switch_env_vars: Map::new(),
            main_env_var: main_env_var(registry),
        });
    }
    if mains.len() != 1 {
        return Err(format!("exactly one installed profile must set default_main, found {mains:?}"));
    }
    build_plan(registry, &install_ids, &keep_on_ids, &mains[0], None)
}

/// Resolve the active main model from the environment.
///
/// # Arguments
/// * `registry` - the parsed registry.
/// * `plan` - a resolved plan.
/// * `env_map` - environment mapping; reads `std::env` when `None`.
///
/// # Returns
/// The active main profile, or an error naming the missing one.
pub(crate) fn resolve_active_main(registry: &Value, plan: &ModelPlan, env_map: Option<&Map<String, Value>>) -> Result<Value, String> {
    let lookup = |name: &str| -> Option<String> {
        if let Some(map) = env_map {
            return map.get(name).and_then(Value::as_str).map(str::to_string);
        }
        env::var(name).ok()
    };
    for pid in &plan.install_ids {
        if let Some(var) = plan.switch_env_vars.get(pid).and_then(Value::as_str) {
            if !var.is_empty() && is_truthy(lookup(var).as_deref()) {
                return find_profile(registry, pid).cloned().ok_or_else(|| format!("missing profile {pid}"));
            }
        }
    }
    let named = lookup(&plan.main_env_var).unwrap_or_default();
    let named = named.trim().to_string();
    if !named.is_empty() {
        if let Some(candidate) = find_profile(registry, &named) {
            if plan.install_ids.iter().any(|pid| Some(pid.as_str()) == candidate.get("id").and_then(Value::as_str)) {
                return Ok(candidate.clone());
            }
        }
    }
    find_profile(registry, &plan.main_id)
        .cloned()
        .ok_or_else(|| format!("missing main profile {}", plan.main_id))
}
