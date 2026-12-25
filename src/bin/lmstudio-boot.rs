//! Start LM Studio at login. `lmstudio-boot.sh` reads the settings files and runs this.

use lmstudio_models::{boot, Boot};
use std::env;
use std::path::PathBuf;
use std::time::Duration;

/// Read a setting from the environment.
///
/// Parameters: name - variable name.
///
/// Returns: the value, or `None` when it is unset or empty.
fn setting(name: &str) -> Option<String> {
    let value = env::var(name).ok().filter(|value| !value.is_empty());
    eprintln!("setting: {name}={value:?}");
    value
}

/// Run the boot sequence.
///
/// Parameters: none. Returns: nothing; the process exits with 1 when the server cannot start.
fn main() {
    eprintln!("main: parameters=none");
    let home = PathBuf::from(setting("HOME").unwrap_or_default());
    let number = |name: &str, default: u64| setting(name).and_then(|value| value.parse().ok()).unwrap_or(default);
    if let Some(devices) = setting("LMLA_CUDA_VISIBLE_DEVICES") {
        env::set_var("CUDA_VISIBLE_DEVICES", devices);
    }
    let result = boot(&Boot {
        lms: &setting("LMLA_BIN_DIR").map_or_else(|| home.join(".lmstudio/bin"), PathBuf::from).join("lms"),
        catalog: &setting("LMLA_MODEL_CATALOG")
            .map_or_else(|| home.join(".config/lmstudio-local-agents/configs/lmstudio/model-profiles.json"), PathBuf::from),
        selected: &home.join(".config/lm-studio/selected-model"),
        attempts: number("LMLA_DAEMON_MAX_ATTEMPTS", 12),
        settle: Duration::from_secs(number("LMLA_DAEMON_SETTLE_SECONDS", 8)),
    });
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
    eprintln!("main: ()");
}
