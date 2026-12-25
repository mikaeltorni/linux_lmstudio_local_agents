//! Public `lmstudio-models` commands: output, exit codes and errors.

use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const PIN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Run one command on the shipped catalog.
///
/// Parameters: args - command and options; input - standard input; installed - LMLA_INSTALL_MODELS value.
///
/// Returns: the finished process.
fn run(args: &[&str], input: &str, installed: &str) -> Output {
    println!("args={args:?} input={input} installed={installed}");
    let mut child = Command::new(env!("CARGO_BIN_EXE_lmstudio-models"))
        .args(args)
        .arg("--catalog").arg(catalog())
        .env("LMLA_INSTALL_MODELS", installed)
        .env_remove("LMLA_MAIN_MODEL")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let output = child.wait_with_output().unwrap();
    println!("{output:?}");
    output
}

/// Return the shipped catalog path.
///
/// Parameters: none. Returns: the path.
fn catalog() -> String {
    println!("parameters=none");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("configs/lmstudio/model-profiles.json").display().to_string();
    println!("{path}");
    path
}

/// Run a command that must print JSON.
///
/// Parameters: args - command and options; input - standard input.
///
/// Returns: the parsed output.
fn json_of(args: &[&str], input: &str) -> Value {
    println!("args={args:?} input={input}");
    let output = run(args, input, "");
    assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    let value = serde_json::from_slice(&output.stdout).unwrap();
    println!("{value}");
    value
}

/// The shipped catalog selects nothing, so list commands print nothing.
///
/// Parameters: none. Returns: nothing.
#[test]
fn shipped_defaults_are_empty() {
    println!("parameters=none");
    for command in ["active-main", "keep-on", "boot-load", "download-list"] {
        let output = run(&[command], "", "");
        assert!(output.status.success() && output.stdout.is_empty(), "{command}");
    }
    let plan = json_of(&["default-plan"], "");
    assert_eq!((&plan["install_ids"], &plan["keep_on_ids"], &plan["main_id"]), (&json!([]), &json!([]), &json!("")));
    println!("()");
}

/// `LMLA_INSTALL_MODELS` limits the download list and rejects unknown ids.
///
/// Parameters: none. Returns: nothing.
#[test]
fn download_list_honors_the_environment() {
    println!("parameters=none");
    let output = run(&["download-list"], "", "vibethinker");
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.starts_with("vibethinker\u{1f}https://"));
    let output = run(&["download-list"], "", "nope");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty() && !output.stderr.is_empty());
    println!("()");
}

/// Custom models work from a link, a repository or a pinned file, and unpinned files are refused.
///
/// Parameters: none. Returns: nothing.
#[test]
fn custom_model_commands() {
    println!("parameters=none");
    let linked = json_of(&["profile-from-source", "--source", "https://huggingface.co/acme/model-GGUF/resolve/main/model.Q4.gguf?download=true"], "");
    assert_eq!(linked["model_path"], "acme/model-GGUF/model.Q4.gguf");
    let hosted = json_of(&["custom-selection", "--source", "acme/model-GGUF@Q4_K_M", "--role", "main"], "");
    assert_eq!(hosted["main_id"], "model-gguf");
    let direct = ["custom-selection", "--name", "Demo Model", "--model-key", "demo", "--download-url", "https://example.com/demo.gguf", "--role", "main"];
    let output = run(&direct, "", "");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("LMLA_CUSTOM_MODEL_SHA256"));
    let pinned = [&direct[..], &["--sha256", PIN]].concat();
    assert_eq!(json_of(&pinned, "")["custom_profiles"][0]["sha256"], PIN);
    println!("()");
}

/// A selection read from standard input or a file produces the same customized catalog.
///
/// Parameters: none. Returns: nothing.
#[test]
fn apply_selection_reads_input_or_a_file() {
    println!("parameters=none");
    let choice = r#"{"selected_ids":["vibethinker"],"autostart_ids":["vibethinker"],"main_id":"vibethinker"}"#;
    let from_input = json_of(&["apply-selection"], choice);
    let file = std::env::temp_dir().join(format!("lmstudio-selection-{}.json", std::process::id()));
    std::fs::write(&file, choice).unwrap();
    let from_file = json_of(&["apply-selection", "--selection", file.to_str().unwrap()], "");
    std::fs::remove_file(&file).unwrap();
    assert_eq!(from_input, from_file);
    let installed: Vec<&str> = from_input["profiles"].as_array().unwrap().iter().filter(|profile| profile["default_install"] == true).filter_map(|profile| profile["id"].as_str()).collect();
    assert_eq!(installed, ["vibethinker"]);
    assert!(json_of(&["apply-selection"], "{}")["profiles"].as_array().unwrap().iter().all(|profile| profile["default_install"] == false));
    println!("()");
}

/// Upgrading a current catalog changes nothing.
///
/// Parameters: none. Returns: nothing.
#[test]
fn upgrade_keeps_a_current_catalog() {
    println!("parameters=none");
    let shipped: Value = serde_json::from_str(&std::fs::read_to_string(catalog()).unwrap()).unwrap();
    assert_eq!(json_of(&["upgrade-catalog", "--shipped-catalog", &catalog()], ""), shipped);
    println!("()");
}

/// Unknown commands, missing values and broken catalogs fail without output.
///
/// Parameters: none. Returns: nothing.
#[test]
fn invalid_requests_fail() {
    println!("parameters=none");
    let bad = std::env::temp_dir().join(format!("lmstudio-bad-{}.json", std::process::id()));
    std::fs::write(&bad, r#"{"schema_version": 1}"#).unwrap();
    for args in [vec!["mystery"], vec!["default-plan", "--mystery", "x"], vec!["upgrade-catalog"], vec!["custom-selection", "--role", "other"]] {
        let output = run(&args, "", "");
        assert!(!output.status.success() && output.stdout.is_empty() && !output.stderr.is_empty(), "{args:?}");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_lmstudio-models")).args(["default-plan", "--catalog"]).arg(&bad).output().unwrap();
    std::fs::remove_file(&bad).unwrap();
    assert_eq!(output.status.code(), Some(1));
    println!("()");
}
