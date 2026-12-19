//! Model registry resolution for LM Studio local agents.
//!
//! The functions here match `scripts/lmstudio_models.py`. Filesystem and `lms`
//! work stay in the installer and the model selector.
//!
//! This facade declares the focused sibling modules and re-exports the public
//! entry point; the implementation lives in `cli`, `registry`, `plan`, `boot`,
//! `custom`, `menu`, and `switcher`.

mod boot;
mod cli;
mod custom;
pub mod menu;
mod plan;
mod registry;
pub mod switcher;

pub use cli::run;

pub(crate) use custom::{custom_profile_from_source, normalize_custom_profile};
pub(crate) use plan::autostarts_by_default;

#[cfg(test)]
mod tests {
    use crate::plan::default_plan;
    use crate::registry::{load_registry, slugify_id, switch_env_var_for};
    use std::fs;
    use std::path::Path;

    #[test]
    fn slug_and_switch_variable_follow_the_python_rules() {
        assert_eq!(slugify_id(" Hello World "), "hello-world");
        assert_eq!(switch_env_var_for("hello-world"), "LMSTUDIO_USE_HELLO_WORLD");
    }

    #[test]
    fn shipped_default_plan_installs_nothing() {
        let registry = load_registry(Path::new(env!("CARGO_MANIFEST_DIR")).join("configs/lmstudio/model-profiles.json").as_path()).unwrap();
        let plan = default_plan(&registry).unwrap();
        assert!(plan.install_ids.is_empty());
        assert!(plan.keep_on_ids.is_empty());
        assert_eq!(plan.main_id, "");
        assert_eq!(plan.main_env_var, "LMSTUDIO_MAIN_MODEL");
    }

    #[test]
    fn missing_profiles_list_is_rejected() {
        let dir = std::env::temp_dir().join(format!("lmstudio-models-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("bad.json");
        fs::write(&path, r#"{"schema_version": 3}"#).unwrap();
        let error = load_registry(&path).unwrap_err();
        assert_eq!(error, "model registry must contain a 'profiles' list");
    }
}
