//! Public behavior of the login start: settings files, daemon repair and model loading.

use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const QWEN_PATH: &str = "OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-v3-GGUF/Qwen4-35B-A3B-Uncensored-Heretic-v3-GSQ-RCO-IQ3_S-00001-of-00002.gguf";

/// Fake `lms`: logs calls, lists `ls`, rejects `ps` until `daemon up` when `locked`
/// exists, and rejects `server start` once per line of `server-errors`.
const FAKE_LMS: &str = r#"#!/bin/sh
echo "lms $*" >> "$HOME/calls"
case "$1" in
  ls) cat "$HOME/ls" ;;
  ps) [ ! -e "$HOME/locked" ] && echo "[]" ;;
  daemon) [ -e "$HOME/broken" ] || rm -f "$HOME/locked" ;;
  server)
    [ "$2" = start ] && [ -s "$HOME/server-errors" ] || exit 0
    head -n 1 "$HOME/server-errors" >&2
    sed -i 1d "$HOME/server-errors"
    exit 1 ;;
esac
"#;

/// Fake Node runtime: logs the SDK call and its GPU list, and fails when `load-fails` exists.
const FAKE_NODE: &str = "#!/bin/sh\necho \"sdk $* gpu=$CUDA_VISIBLE_DEVICES\" >> \"$HOME/calls\"\n[ ! -e \"$HOME/load-fails\" ]\n";

/// Install the launcher, command and fakes into an isolated home with both shipped models.
///
/// Parameters: name - unique folder suffix. Returns: the home folder.
fn home(name: &str) -> PathBuf {
    println!("name={name}");
    let home = std::env::temp_dir().join(format!("lmstudio-boot-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("configs/lmstudio");
    let config = home.join(".config/lmstudio-local-agents/configs/lmstudio");
    for folder in [home.join(".local/bin"), home.join(".lmstudio/bin"), home.join(".config/lm-studio"), config.clone()] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::copy(root.join("lmstudio-boot.sh"), home.join(".local/bin/lmstudio-boot.sh")).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_lmstudio-boot"), home.join(".local/bin/lmstudio-boot")).unwrap();
    fs::copy(root.join("defaults.sh"), config.join("defaults.sh")).unwrap();
    for (file, body) in [(".lmstudio/bin/lms", FAKE_LMS), (".local/bin/node", FAKE_NODE), (".local/bin/pkill", "#!/bin/sh\n")] {
        fs::write(home.join(file), body).unwrap();
        fs::set_permissions(home.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut catalog: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("model-profiles.json")).unwrap()).unwrap();
    for profile in catalog["profiles"].as_array_mut().unwrap() {
        profile["default_install"] = json!(true);
        profile["default_keep_on"] = json!(false);
        profile["default_startup"] = json!(false);
    }
    fs::write(config.join("model-profiles.json"), catalog.to_string()).unwrap();
    fs::write(home.join("ls"), json!([
        {"modelKey": "local-qwen", "path": QWEN_PATH}, {"modelKey": "vibethinker-1.5b"}
    ]).to_string()).unwrap();
    settings(&home, "");
    println!("{}", home.display());
    home
}

/// Write `serve.env` with fast retries.
///
/// Parameters: home - isolated home; extra - further shell lines. Returns: nothing.
fn settings(home: &Path, extra: &str) {
    println!("home={} extra={extra}", home.display());
    let text = format!("LMLA_DAEMON_SETTLE_SECONDS=0\nLMLA_DAEMON_MAX_ATTEMPTS=1\n{extra}\n");
    fs::write(home.join(".config/lm-studio/serve.env"), text).unwrap();
    println!("()");
}

/// Run the installed launcher as the login service does.
///
/// Parameters: home - isolated home. Returns: the finished process and the logged calls.
fn run(home: &Path) -> (Output, String) {
    println!("home={}", home.display());
    let _ = fs::remove_file(home.join("calls"));
    let output = Command::new(home.join(".local/bin/lmstudio-boot.sh"))
        .env_clear().env("HOME", home).env("PATH", "/usr/bin:/bin").output().unwrap();
    let calls = fs::read_to_string(home.join("calls")).unwrap_or_default();
    println!("{output:?} {calls}");
    (output, calls)
}

/// The settings file and defaults decide which model loads and how.
///
/// Parameters: none. Returns: nothing.
#[test]
fn chosen_model_loads_with_its_settings() {
    println!("parameters=none");
    let home = home("chosen");
    settings(&home, "export LMLA_USE_QWEN4_35B_A3B=1\nLMLA_CUDA_VISIBLE_DEVICES=1");
    let (output, calls) = run(&home);
    assert!(output.status.success(), "{output:?}");
    let expected = format!("sdk {}/.local/bin/lmstudio-sdk-loader.mjs --model local-qwen --identifier qwen4-35b-a3b", home.display());
    assert!(calls.contains(&expected), "{calls}");
    for part in ["--context-length 131072", "--k-cache q8_0", "--flash-attention --offload-kv-cache --mtp --no-gpu-strict-vram-cap --no-keep-model-in-memory gpu=1", "lms runtime select "] {
        assert!(calls.contains(part), "{part}: {calls}");
    }
    assert!(calls.find("lms unload qwen4-35b-a3b") < calls.find("sdk "), "{calls}");
    assert!(calls.trim_end().ends_with("lms server start"), "{calls}");
    fs::remove_dir_all(home).unwrap();
    println!("()");
}

/// A missing or failing model is reported while the server stays up.
///
/// Parameters: none. Returns: nothing.
#[test]
fn model_failures_do_not_stop_the_server() {
    println!("parameters=none");
    let home = home("models");
    settings(&home, "export LMLA_USE_QWEN4_35B_A3B=1");
    fs::write(home.join("load-fails"), "").unwrap();
    let (output, _) = run(&home);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("[boot] failed to load"));
    fs::write(home.join("ls"), "[]").unwrap();
    let (output, calls) = run(&home);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("model not found locally, skipping"));
    assert!(!calls.contains("sdk "), "{calls}");
    fs::remove_dir_all(home).unwrap();
    println!("()");
}

/// A daemon that rejects the passkey is restarted; a healthy one is left alone.
///
/// Parameters: none. Returns: nothing.
#[test]
fn rejected_daemon_is_restarted() {
    println!("parameters=none");
    let home = home("daemon");
    let (output, calls) = run(&home);
    assert!(output.status.success() && !calls.contains("daemon up"), "{calls}");
    fs::write(home.join("locked"), "").unwrap();
    let (output, calls) = run(&home);
    assert!(output.status.success(), "{output:?}");
    assert!(calls.contains("lms server stop\nlms daemon up\nlms ps --json"), "{calls}");
    fs::write(home.join("server-errors"), "Invalid passkey\n").unwrap();
    assert!(run(&home).0.status.success());
    fs::write(home.join("locked"), "").unwrap();
    fs::write(home.join("broken"), "").unwrap();
    let (output, calls) = run(&home);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("failed to start after 1 attempts"));
    assert!(!calls.contains("server start"), "{calls}");
    fs::remove_file(home.join(".lmstudio/bin/lms")).unwrap();
    let (output, _) = run(&home);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("lms not found"));
    fs::remove_dir_all(home).unwrap();
    println!("()");
}

/// `LMLA_MAIN_MODEL`, or the last switch, replaces the startup model; a switch variable wins.
///
/// Parameters: none. Returns: nothing.
#[test]
fn main_model_replaces_the_startup_model() {
    println!("parameters=none");
    let home = home("main");
    let path = home.join(".config/lmstudio-local-agents/configs/lmstudio/model-profiles.json");
    for (startup, saved, extra, expected) in [
        (true, "", "", "qwen4-35b-a3b"),
        (true, "vibethinker\n", "", "vibethinker"),
        (true, "vibethinker\n", "LMLA_MAIN_MODEL=qwen4-35b-a3b", "qwen4-35b-a3b"),
        (true, "", "LMLA_MAIN_MODEL=vibethinker", "vibethinker"),
        (true, "", "export LMLA_USE_QWEN4_35B_A3B=1\nLMLA_MAIN_MODEL=vibethinker", "qwen4-35b-a3b"),
        (true, "unknown\n", "", "qwen4-35b-a3b"),
        (false, "vibethinker\n", "", ""),
    ] {
        let mut catalog: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        for profile in catalog["profiles"].as_array_mut().unwrap() {
            profile["default_startup"] = json!(startup && profile["id"] == "qwen4-35b-a3b");
        }
        fs::write(&path, catalog.to_string()).unwrap();
        fs::write(home.join(".config/lm-studio/selected-model"), saved).unwrap();
        settings(&home, extra);
        let (output, calls) = run(&home);
        assert!(output.status.success(), "{output:?}");
        let loads: Vec<&str> = calls.lines().filter(|line| line.starts_with("sdk ") || line.starts_with("lms load ")).collect();
        assert_eq!(loads.len(), usize::from(!expected.is_empty()), "{saved} {extra}: {loads:?}");
        assert!(loads.iter().all(|load| load.contains(&format!("--identifier {expected}"))), "{saved} {extra}: {loads:?}");
    }
    fs::remove_dir_all(home).unwrap();
    println!("()");
}
