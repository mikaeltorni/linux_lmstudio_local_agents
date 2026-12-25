//! Download the selected models; used by the installer and the background download service.

use lmstudio_models::download::{download_models, log, Paths};
use std::env;
use std::path::PathBuf;

/// Read a path from the environment.
///
/// Parameters: name - variable name; default - path used when it is unset or empty.
///
/// Returns: the chosen path.
fn path_from_env(name: &str, default: PathBuf) -> PathBuf {
    eprintln!("path_from_env: name={name} default={}", default.display());
    let path = env::var_os(name).filter(|value| !value.is_empty()).map_or(default, PathBuf::from);
    eprintln!("path_from_env: {}", path.display());
    path
}

/// Run the downloads. `--strict` makes a missing model an error instead of a later retry.
///
/// Parameters: none. Returns: nothing; the process exits with 0, 1 or 2.
fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    eprintln!("main: args={args:?}");
    let strict = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => false,
        ["--strict"] => true,
        _ => {
            eprintln!("usage: lmstudio-download-models [--strict]");
            std::process::exit(2);
        }
    };
    let home = path_from_env("HOME", PathBuf::from("/"));
    let paths = Paths {
        catalog: path_from_env("LMLA_CATALOG", home.join(".config/lmstudio-local-agents/configs/lmstudio/model-profiles.json")),
        models_dir: path_from_env("LMLA_MODELS_DIR", home.join(".lmstudio/models")),
        home,
    };
    let pending = download_models(&paths).unwrap_or_else(|error| {
        log(&format!("cannot resolve the download list: {error}"));
        1
    });
    if pending > 0 && !strict {
        log("one or more models still pending; the service will retry on the next login");
    }
    let code = i32::from(strict && pending > 0);
    eprintln!("main: code={code}");
    std::process::exit(code);
}
