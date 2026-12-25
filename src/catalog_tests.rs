//! Catalog, plan, boot-list, custom-model and menu rules checked against the shipped catalog.

use crate::boot::{boot_load_specs, download_specs, installable_ids, BOOT_FIELDS, FIELD_SEPARATOR};
use crate::custom::{apply_install_selection, custom_install_selection, custom_profile_from_source, normalize_custom_profile};
use crate::menu::run_menu;
use crate::plan::{build_plan, default_plan, resolve_active_main, ModelPlan};
use crate::registry::{find_profile, load_registry, main_env_var, slugify_id, switch_env_var_for, upgrade_catalog};
use serde_json::{json, Map, Value};
use std::path::Path;

const QWEN: &str = "qwen4-35b-a3b";
const VIBE: &str = "vibethinker";

/// Load the shipped catalog.
///
/// Parameters: none.
///
/// Returns: the registry.
fn registry() -> Value {
    println!("parameters=none");
    let registry = load_registry(&Path::new(env!("CARGO_MANIFEST_DIR")).join("configs/lmstudio/model-profiles.json")).unwrap();
    println!("schema={}", registry["schema_version"]);
    registry
}

/// Convert borrowed ids to owned ids.
///
/// Parameters: ids - model ids.
///
/// Returns: owned ids.
fn ids(ids: &[&str]) -> Vec<String> {
    println!("ids={ids:?}");
    let owned = ids.iter().map(|id| id.to_string()).collect();
    println!("{owned:?}");
    owned
}

/// Build a string environment map.
///
/// Parameters: pairs - names and values.
///
/// Returns: the map.
fn env(pairs: &[(&str, &str)]) -> Map<String, Value> {
    println!("pairs={pairs:?}");
    let map = pairs.iter().map(|(name, value)| (name.to_string(), json!(value))).collect();
    println!("{map:?}");
    map
}

/// Build a plan without switch-variable overrides.
///
/// Parameters: registry - catalog; install, keep_on, main - requested plan.
///
/// Returns: the plan or its validation error.
fn plan(registry: &Value, install: &[&str], keep_on: &[&str], main: &str) -> Result<ModelPlan, String> {
    println!("schema={} install={install:?} keep_on={keep_on:?} main={main}", registry["schema_version"]);
    let result = build_plan(registry, &ids(install), &ids(keep_on), main, None);
    println!("ok={}", result.is_ok());
    result
}

/// Read named boot fields for every model a plan loads.
///
/// Parameters: registry - catalog; plan - resolved plan; pairs - environment.
///
/// Returns: one field map per model.
fn boot(registry: &Value, plan: &ModelPlan, pairs: &[(&str, &str)]) -> Vec<std::collections::HashMap<String, String>> {
    println!("schema={} main={} pairs={pairs:?}", registry["schema_version"], plan.main_id);
    let specs = boot_load_specs(registry, plan, Some(&env(pairs))).unwrap().iter().map(|line| {
        let values: Vec<&str> = line.split(FIELD_SEPARATOR).collect();
        assert_eq!(values.len(), BOOT_FIELDS.len());
        BOOT_FIELDS.iter().map(|name| name.to_string()).zip(values.iter().map(|value| value.to_string())).collect()
    }).collect();
    println!("{specs:?}");
    specs
}

/// Collect one string field from profiles or boot rows.
///
/// Parameters: rows - boot rows.
///
/// Returns: the model keys in order.
fn keys(rows: &[std::collections::HashMap<String, String>]) -> Vec<&str> {
    println!("rows={}", rows.len());
    let keys = rows.iter().map(|row| row["model_key"].as_str()).collect();
    println!("{keys:?}");
    keys
}

/// Apply an install selection without custom models.
///
/// Parameters: selected, autostart - ids; main - optional main id.
///
/// Returns: the rewritten catalog or a validation error.
fn select(selected: &[&str], autostart: &[&str], main: Option<&str>) -> Result<Value, String> {
    println!("selected={selected:?} autostart={autostart:?} main={main:?}");
    let result = apply_install_selection(&registry(), &ids(selected), &ids(autostart), main, &[]);
    println!("ok={}", result.is_ok());
    result
}

/// The shipped models keep their verified artifact and tuning, and are opt-in.
///
/// Parameters: none. Returns: nothing.
#[test]
fn shipped_catalog_values() {
    println!("parameters=none");
    let registry = registry();
    assert_eq!(registry["profiles"].as_array().unwrap().len(), 2);
    let qwen = find_profile(&registry, QWEN).unwrap();
    for (field, expected) in [
        ("command", json!(QWEN)), ("size_bytes", json!(16613949728_i64)), ("load_key", json!("qwen4-35b-a3b-uncensored-heretic-v3")),
        ("context_length", json!(131072)), ("parallel", json!(1)), ("gpu", json!("max")), ("ttl", json!(0)),
        ("k_cache_quantization_type", json!("q8_0")), ("v_cache_quantization_type", json!("q8_0")),
        ("context_checkpoints", json!(4)), ("eval_batch_size", json!(2048)), ("physical_batch_size", json!(512)),
        ("flash_attention", json!(true)), ("offload_kv_cache_to_gpu", json!(true)), ("speculative_draft_mtp", json!(true)),
        ("gpu_strict_vram_cap", json!(false)), ("keep_model_in_memory", json!(false)),
        ("default_main", json!(true)), ("default_install", json!(false)), ("default_startup", json!(false)), ("boot_preload", json!(false)),
        ("sha256", json!("4cceb1c7df15d71fb6246a1f0330aad2e2bb323bdae1d5989252f045db42c116")),
    ] {
        assert_eq!(qwen[field], expected, "{field}");
    }
    assert!(qwen["model_path"].as_str().unwrap().ends_with("Qwen4-35B-A3B-Uncensored-Heretic-v3-GSQ-RCO-IQ3_S-00001-of-00002.gguf"));
    let extra = qwen["extra_files"].as_array().unwrap();
    assert_eq!(extra.len(), 1);
    assert!(extra[0]["model_path"].as_str().unwrap().ends_with("Qwen4-35B-A3B-Uncensored-Heretic-v3-GSQ-RCO-IQ3_S-00002-of-00002.gguf"));
    assert_eq!(extra[0]["sha256"], json!("419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4"));
    let vibe = find_profile(&registry, "vibethinker-1.5b").unwrap();
    assert_eq!(vibe["id"], VIBE);
    assert!(["default_install", "default_keep_on", "default_startup"].iter().all(|field| vibe[*field] == false));
    assert!(find_profile(&registry, "nope").is_none());
    assert_eq!(main_env_var(&registry), "LMLA_MAIN_MODEL");
    assert_eq!(main_env_var(&json!({"profiles": []})), "LMLA_MAIN_MODEL");
    let defaults = default_plan(&registry).unwrap();
    assert!(boot(&registry, &defaults, &[]).is_empty());
    println!("()");
}

/// Switch variables beat the main variable, which beats the plan; the first truthy switch wins.
///
/// Parameters: none. Returns: nothing.
#[test]
fn active_main_precedence() {
    println!("parameters=none");
    let registry = registry();
    let both = plan(&registry, &[VIBE, QWEN], &[], QWEN).unwrap();
    for (pairs, expected) in [
        (vec![], QWEN),
        (vec![("LMLA_USE_VIBETHINKER", "1")], "vibethinker-1.5b"),
        (vec![("LMLA_USE_VIBETHINKER", "yes"), ("LMLA_USE_QWEN4_35B_A3B", "on")], "vibethinker-1.5b"),
        (vec![("LMLA_USE_VIBETHINKER", "0")], QWEN),
        (vec![("LMLA_MAIN_MODEL", VIBE)], "vibethinker-1.5b"),
        (vec![("LMLA_MAIN_MODEL", VIBE), ("LMLA_USE_QWEN4_35B_A3B", "1")], QWEN),
    ] {
        assert_eq!(resolve_active_main(&registry, &both, Some(&env(&pairs))).unwrap()["model_key"], expected, "{pairs:?}");
    }
    let single = plan(&registry, &[QWEN], &[], QWEN).unwrap();
    assert_eq!(resolve_active_main(&registry, &single, Some(&env(&[("LMLA_MAIN_MODEL", VIBE)]))).unwrap()["model_key"], QWEN);
    let backup = build_plan(&registry, &ids(&[VIBE, QWEN]), &[], QWEN, Some(&env(&[(VIBE, "LMLA_BACKUP")]))).unwrap();
    assert_eq!(backup.switch_env_vars[VIBE], "LMLA_BACKUP");
    assert_eq!(resolve_active_main(&registry, &backup, Some(&env(&[("LMLA_BACKUP", "1")]))).unwrap()["model_key"], "vibethinker-1.5b");
    println!("()");
}

/// Invalid plans and selections are refused.
///
/// Parameters: none. Returns: nothing.
#[test]
fn invalid_plans_and_selections() {
    println!("parameters=none");
    let registry = registry();
    for (install, keep_on, main) in [
        (vec![], vec![], QWEN), (vec!["mystery"], vec![], "mystery"),
        (vec![QWEN], vec![VIBE], QWEN), (vec![VIBE], vec![], QWEN),
    ] {
        assert!(plan(&registry, &install, &keep_on, main).is_err(), "{install:?} {keep_on:?} {main}");
    }
    assert!(select(&["nope"], &[], None).is_err());
    assert!(select(&[VIBE], &[QWEN], None).is_err());
    assert!(installable_ids(&registry, Some(&ids(&[VIBE, "nope"]))).is_err());
    println!("()");
}

/// Boot rows follow the active main, do not repeat a keep-on model, and carry every tuned value.
///
/// Parameters: none. Returns: nothing.
#[test]
fn boot_rows() {
    println!("parameters=none");
    let registry = registry();
    let single = plan(&registry, &[QWEN], &[], QWEN).unwrap();
    let rows = boot(&registry, &single, &[("LMLA_USE_QWEN4_35B_A3B", "1")]);
    assert_eq!(keys(&rows), [QWEN]);
    for (field, expected) in [
        ("load_key", "qwen4-35b-a3b-uncensored-heretic-v3"), ("context_length", "131072"), ("gpu", "max"), ("ttl", "0"), ("identifier", QWEN),
        ("speculative_draft_mtp", "true"), ("k_cache_quantization_type", "q8_0"), ("v_cache_quantization_type", "q8_0"),
        ("context_checkpoints", "4"), ("eval_batch_size", "2048"), ("physical_batch_size", "512"),
        ("flash_attention", "true"), ("offload_kv_cache_to_gpu", "true"),
        ("gpu_strict_vram_cap", "false"), ("keep_model_in_memory", "false"),
    ] {
        assert_eq!(rows[0][field], expected, "{field}");
    }
    let selected = select(&[QWEN], &[QWEN], Some(QWEN)).unwrap();
    assert_eq!(keys(&boot(&selected, &default_plan(&selected).unwrap(), &[])), [QWEN]);
    let keep_on = select(&[VIBE], &[VIBE], None).unwrap();
    assert_eq!(keys(&boot(&keep_on, &plan(&keep_on, &[VIBE], &[VIBE], VIBE).unwrap(), &[])), ["vibethinker-1.5b"]);
    println!("()");
}

/// A switched model replaces a startup model in its group and joins an ungrouped one.
///
/// Parameters: none. Returns: nothing.
#[test]
fn boot_groups() {
    println!("parameters=none");
    let mut registry = registry();
    for (index, startup) in [(0, true), (1, false)] {
        registry["profiles"][index]["default_install"] = json!(true);
        registry["profiles"][index]["default_startup"] = json!(startup);
        registry["profiles"][index]["group"] = json!(1);
    }
    registry["profiles"][1]["default_main"] = json!(true);
    let plan = default_plan(&registry).unwrap();
    let switch = [("LMLA_USE_QWEN4_35B_A3B", "1")];
    assert_eq!(keys(&boot(&registry, &plan, &switch)), [QWEN]);
    registry["profiles"][1]["group"] = json!(0);
    assert_eq!(keys(&boot(&registry, &plan, &switch)), ["vibethinker-1.5b", QWEN]);
    println!("()");
}

/// Downloads cover only selected models that have a source.
///
/// Parameters: none. Returns: nothing.
#[test]
fn downloads() {
    println!("parameters=none");
    let registry = registry();
    assert!(download_specs(&registry, None).unwrap().is_empty());
    assert_eq!(installable_ids(&registry, Some(&ids(&[QWEN]))).unwrap(), [QWEN]);
    for (id, paths) in [
        (VIBE, vec!["mradermacher/VibeThinker-1.5B-GGUF/VibeThinker-1.5B.Q4_K_M.gguf"]),
        (QWEN, vec![
            "OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-v3-GGUF/Qwen4-35B-A3B-Uncensored-Heretic-v3-GSQ-RCO-IQ3_S-00001-of-00002.gguf",
            "OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-v3-GGUF/Qwen4-35B-A3B-Uncensored-Heretic-v3-GSQ-RCO-IQ3_S-00002-of-00002.gguf",
        ]),
    ] {
        let rows = download_specs(&registry, Some(&ids(&[id]))).unwrap();
        assert_eq!(rows.len(), paths.len());
        for (row, path) in rows.iter().zip(paths.iter()) {
            let fields: Vec<&str> = row.split(FIELD_SEPARATOR).collect();
            assert_eq!((fields.len(), fields[0], fields[2], fields[3]), (5, id, "", *path));
            assert!(fields[1].starts_with("https://") && fields[4].len() == 64);
        }
    }
    println!("()");
}

/// Old catalogs gain the shipped tuning and opt-in policy; newer ones keep the user's choices.
///
/// Parameters: none. Returns: nothing.
#[test]
fn catalog_upgrades() {
    println!("parameters=none");
    for (installed_schema, shipped_schema, kept) in [(15, 16, false), (16, 17, true)] {
        let mut shipped = registry();
        let mut installed = shipped.clone();
        shipped["schema_version"] = json!(shipped_schema);
        installed["schema_version"] = json!(installed_schema);
        let custom = normalize_custom_profile(&json!({"name": "Private Coder", "model_key": "private-coder", "download_url": "https://example.com/private-coder.gguf"})).unwrap();
        let profiles = installed["profiles"].as_array_mut().unwrap();
        let qwen = profiles.iter_mut().find(|profile| profile["id"] == QWEN).unwrap();
        for (field, value) in [
            ("model_path", json!("OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-v3-GGUF/old.gguf")), ("context_length", json!(40960)),
            ("switch_env_var", json!("MY_QWEN_SWITCH")), ("default_install", json!(true)), ("default_keep_on", json!(true)),
            ("default_main", json!(true)), ("default_startup", json!(true)), ("group", json!(7)),
        ] {
            qwen[field] = value;
        }
        profiles.push(custom.clone());
        let upgraded = upgrade_catalog(&installed, &shipped).unwrap();
        assert_eq!(upgraded["schema_version"], shipped_schema);
        let qwen = find_profile(&upgraded, QWEN).unwrap();
        assert!(qwen["model_path"].as_str().unwrap().ends_with("GSQ-RCO-IQ3_S-00001-of-00002.gguf"));
        assert_eq!(qwen["context_length"], 131072);
        assert_eq!((&qwen["switch_env_var"], &qwen["group"]), (&json!("MY_QWEN_SWITCH"), &json!(7)));
        for field in ["default_install", "default_keep_on", "default_startup"] {
            assert_eq!(qwen[field], kept, "{installed_schema} {field}");
        }
        assert_eq!(qwen["default_main"], true);
        assert_eq!(find_profile(&upgraded, custom["id"].as_str().unwrap()).unwrap()["custom"], true);
    }
    println!("()");
}

/// Minimal custom models receive safe derived fields, from a name or a source.
///
/// Parameters: none. Returns: nothing.
#[test]
fn custom_model_fields() {
    println!("parameters=none");
    assert_eq!(slugify_id("My Cool Model 7B!"), "my-cool-model-7b");
    assert_eq!(switch_env_var_for("my-cool-model-7b"), "LMLA_USE_MY_COOL_MODEL_7B");
    let profile = normalize_custom_profile(&json!({"name": "Tiny Llama 1B", "model_key": "tinyllama-1b", "download_url": "https://example.com/repo/TinyLlama-1B.gguf?download=true"})).unwrap();
    for (field, expected) in [
        ("id", json!("tiny-llama-1b")), ("switch_env_var", json!("LMLA_USE_TINY_LLAMA_1B")), ("model_path", json!("tiny-llama-1b/TinyLlama-1B.gguf")),
        ("default_install", json!(true)), ("custom", json!(true)), ("gpu", json!("max")), ("context_length", json!(131072)), ("sha256", json!("")),
    ] {
        assert_eq!(profile[field], expected, "{field}");
    }
    for (source, id, download, key) in [
        ("https://huggingface.co/acme/Tiny-Llama-GGUF@Q4_K_M", "tiny-llama-gguf", "acme/Tiny-Llama-GGUF@Q4_K_M", "acme/Tiny-Llama-GGUF@Q4_K_M"),
        ("acme/Other-GGUF@Q5_K_M", "other-gguf", "acme/Other-GGUF@Q5_K_M", "acme/Other-GGUF@Q5_K_M"),
        ("https://huggingface.co/acme/Tiny-Llama-GGUF", "tiny-llama-gguf", "https://huggingface.co/acme/Tiny-Llama-GGUF", "acme/Tiny-Llama-GGUF"),
    ] {
        let profile = custom_profile_from_source(source).unwrap();
        assert_eq!((&profile["id"], &profile["model_key"], &profile["download_source"]), (&json!(id), &json!(key), &json!(download)), "{source}");
    }
    let url = "https://huggingface.co/acme/model-GGUF/resolve/main/model-Q4_K_M.gguf";
    let exact = custom_profile_from_source(url).unwrap();
    assert_eq!((&exact["download_url"], &exact["model_path"]), (&json!(url), &json!("acme/model-GGUF/model-Q4_K_M.gguf")));
    assert!(exact.get("download_source").is_none());
    assert_eq!(normalize_custom_profile(&json!({"name": "Fixture", "download_url": url, "model_path": "owner/custom/model.gguf"})).unwrap()["model_path"], "owner/custom/model.gguf");
    for (name, value) in [("Agent Model", "USE_AGENT_MODEL"), ("Autocomplete Model", "")] {
        assert_eq!(normalize_custom_profile(&json!({"name": name, "switch_env_var": value})).unwrap()["switch_env_var"], value);
    }
    println!("()");
}

/// Unsafe or incomplete custom models are refused with a useful message.
///
/// Parameters: none. Returns: nothing.
#[test]
fn custom_model_rejections() {
    println!("parameters=none");
    for (spec, message) in [
        (json!({"model_key": "x"}), ""),
        (json!({"name": "Agent Model", "switch_env_var": "NOT-VALID"}), "environment variable"),
        (json!({"name": "Bad URL", "download_url": "file:///etc/passwd"}), "HTTP(S)"),
        (json!({"name": "Bad Hash", "download_url": "https://example.com/model.gguf", "sha256": "short"}), "sha256"),
    ] {
        let error = normalize_custom_profile(&spec).unwrap_err();
        assert!(error.contains(message), "{spec}: {error}");
    }
    let unpinned = json!({"name": "My Agent", "model_key": "my-agent", "download_url": "https://example.com/my-agent.gguf"});
    assert!(custom_install_selection(&registry(), &unpinned, "main").unwrap_err().contains("LMLA_CUSTOM_MODEL_SHA256"));
    let hosted = custom_profile_from_source("acme/Tiny-Llama-GGUF@Q4_K_M").unwrap();
    assert!(custom_install_selection(&registry(), &hosted, "main").is_ok());
    println!("()");
}

/// A consumer's custom model becomes the main model or an always-on model.
///
/// Parameters: none. Returns: nothing.
#[test]
fn custom_model_roles() {
    println!("parameters=none");
    for (role, switch) in [("main", "USE_MY_AGENT"), ("keep-on", "")] {
        let mut registry = registry();
        for field in ["default_install", "default_main", "default_startup"] {
            registry["profiles"][1][field] = json!(role == "keep-on");
        }
        let spec = json!({"name": "My Agent", "model_key": "my-agent", "download_url": "https://example.com/my-agent.gguf", "sha256": "a".repeat(64), "switch_env_var": switch});
        let choice = custom_install_selection(&registry, &spec, role).unwrap();
        let selected: Vec<String> = serde_json::from_value(choice["selected_ids"].clone()).unwrap();
        let autostart: Vec<String> = serde_json::from_value(choice["autostart_ids"].clone()).unwrap();
        let catalog = apply_install_selection(&registry, &selected, &autostart, choice["main_id"].as_str(), choice["custom_profiles"].as_array().unwrap()).unwrap();
        let plan = default_plan(&catalog).unwrap();
        assert_eq!(plan.main_id == "my-agent", role == "main");
        assert_eq!(plan.keep_on_ids.contains(&"my-agent".to_string()), role == "keep-on");
        assert_eq!(plan.switch_env_vars["my-agent"], switch);
    }
    println!("()");
}

/// Selections set install, startup and main flags exactly.
///
/// Parameters: none. Returns: nothing.
#[test]
fn install_selections() {
    println!("parameters=none");
    let both = select(&[VIBE, QWEN], &[VIBE, QWEN], None).unwrap();
    let plan = default_plan(&both).unwrap();
    assert_eq!((plan.main_id.as_str(), plan.keep_on_ids.as_slice(), plan.install_ids.len()), (QWEN, ids(&[VIBE]).as_slice(), 2));
    let subset = select(&[VIBE], &[VIBE], None).unwrap();
    assert_eq!(default_plan(&subset).unwrap().main_id, VIBE);
    let quiet = select(&[VIBE, QWEN], &[QWEN], None).unwrap();
    assert_eq!(keys(&boot(&quiet, &default_plan(&quiet).unwrap(), &[])), [QWEN]);
    let empty = select(&[], &[], None).unwrap();
    assert!(empty["profiles"].as_array().unwrap().iter().all(|profile| profile["default_install"] == false));
    let plan = default_plan(&empty).unwrap();
    assert!(plan.install_ids.is_empty() && plan.main_id.is_empty() && boot(&empty, &plan, &[]).is_empty());
    assert!(download_specs(&empty, None).unwrap().is_empty());
    println!("()");
}

/// Run scripted menu commands.
///
/// Parameters: commands - input lines.
///
/// Returns: the selection and the rendered text.
fn menu(commands: &[&str]) -> (Value, String) {
    println!("commands={commands:?}");
    let mut shown = Vec::new();
    let selection = run_menu(registry()["profiles"].as_array().unwrap(), ids(commands), &mut shown);
    println!("{selection}");
    (selection, String::from_utf8(shown).unwrap())
}

/// Menu commands toggle install and startup together where one implies the other.
///
/// Parameters: none. Returns: nothing.
#[test]
fn menu_toggles() {
    println!("parameters=none");
    for (commands, selected, autostart) in [
        (vec![], json!([]), json!([])),
        (vec!["2", "2"], json!([]), json!([])),
        (vec!["b2"], json!([QWEN]), json!([QWEN])),
        (vec!["b2", "2"], json!([]), json!([])),
        (vec!["1", "2", "2", "b1", ""], json!([VIBE]), json!([VIBE])),
        (vec!["all", "2", "done"], json!([VIBE]), json!([])),
        (vec!["all", "none"], json!([]), json!([])),
    ] {
        let (selection, shown) = menu(&commands);
        assert_eq!((&selection["selected_ids"], &selection["autostart_ids"]), (&selected, &autostart), "{commands:?}");
        assert!(shown.contains("LMLA_USE_QWEN4_35B_A3B") && shown.contains("LMLA_USE_VIBETHINKER"));
    }
    println!("()");
}

/// Models added in the menu can be customized and applied to a catalog.
///
/// Parameters: none. Returns: nothing.
#[test]
fn menu_custom_models() {
    println!("parameters=none");
    let (selection, _) = menu(&["none", "a", "https://huggingface.co/acme/Tiny-Llama-GGUF@Q4_K_M", "e3", "USE_TINY_LLAMA", "s3", "g3", "2", ""]);
    assert_eq!((&selection["selected_ids"], &selection["autostart_ids"]), (&json!(["tiny-llama-gguf"]), &json!([])));
    let custom = &selection["custom_profiles"][0];
    assert_eq!((&custom["model_key"], &custom["switch_env_var"], &custom["group"]), (&json!("acme/Tiny-Llama-GGUF@Q4_K_M"), &json!("USE_TINY_LLAMA"), &json!(2)));
    let catalog = apply_install_selection(&registry(), &ids(&["tiny-llama-gguf"]), &[], None, selection["custom_profiles"].as_array().unwrap()).unwrap();
    assert_eq!(default_plan(&catalog).unwrap().main_id, "tiny-llama-gguf");
    let (selection, _) = menu(&["none", "a", "owner/one@q4_k_m", "a", "owner/two@q5_k_m", ""]);
    assert_eq!(selection["selected_ids"], json!(["one", "two"]));
    assert_eq!(selection["custom_profiles"].as_array().unwrap().len(), 2);
    println!("()");
}
