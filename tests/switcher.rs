//! Public behavior of `lmstudio-model` against a stateful fake `lms` and SDK loader.

use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Fake CLI: `ps` reads the `ps` file, `ls` the `ls` file; load and unload edit `ps`.
const FAKE_LMS: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE/calls"
case "$1" in
  ps) cat "$FAKE/ps" ;;
  ls) cat "$FAKE/ls" ;;
  unload) printf '[]' > "$FAKE/ps" ;;
  load) for last; do key=$prev; prev=$last; done
    [ "$key" != "$(cat "$FAKE/broken")" ] || { echo 'load failed' >&2; exit 1; } ;;
esac
"#;

/// Fake SDK loader run in place of node: it logs its arguments and can fail for one model.
const FAKE_NODE: &str = r#"#!/bin/sh
printf 'sdk %s\n' "$*" >> "$FAKE/calls"
[ "$3" != "$(cat "$FAKE/broken")" ] || { echo 'load failed' >&2; exit 1; }
"#;

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    /// Create an isolated fake LM Studio with the shipped catalog plus one plain profile.
    ///
    /// Parameters: name - unique directory suffix.
    ///
    /// Returns: the fixture.
    fn new(name: &str) -> Self {
        println!("name={name}");
        let dir = std::env::temp_dir().join(format!("lmstudio-switcher-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, body) in [("lms", FAKE_LMS), ("node", FAKE_NODE)] {
            fs::write(dir.join(file), body).unwrap();
            fs::set_permissions(dir.join(file), fs::Permissions::from_mode(0o755)).unwrap();
        }
        let fixture = Self { dir };
        fixture.set("ps", "[]");
        fixture.set("ls", "[]");
        fixture.set("broken", "none");
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("configs/lmstudio/model-profiles.json");
        let mut catalog: Value = serde_json::from_str(&fs::read_to_string(shipped).unwrap()).unwrap();
        catalog["profiles"].as_array_mut().unwrap().push(json!({
            "id": "alternate-coder", "command": "alternate", "identifier": "alternate-coder",
            "model_key": "alternate-coder-key", "model_path": "example/alternate-coder.gguf",
            "context_length": 40960, "gpu": "max", "parallel": 1, "ttl": 60, "speculative_draft_mtp": true
        }));
        fixture.set("catalog.json", &catalog.to_string());
        println!("dir={}", fixture.dir.display());
        fixture
    }

    /// Write one fixture file.
    ///
    /// Parameters: name - file name; body - new content.
    ///
    /// Returns: nothing.
    fn set(&self, name: &str, body: &str) {
        println!("name={name} body={body}");
        fs::write(self.dir.join(name), body).unwrap();
        println!("()");
    }

    /// Run the switch command.
    ///
    /// Parameters: args - profile or --restore.
    ///
    /// Returns: the finished process.
    fn run(&self, args: &[&str]) -> Output {
        println!("args={args:?}");
        let output = Command::new(env!("CARGO_BIN_EXE_lmstudio-model"))
            .args(args)
            .arg("--catalog").arg(self.dir.join("catalog.json"))
            .arg("--state-file").arg(self.dir.join("state/selected"))
            .env("LMS_CLI", self.dir.join("lms"))
            .env("NODE_BIN", self.dir.join("node"))
            .env("LMLA_SDK_LOADER", "loader.mjs")
            .env("FAKE", &self.dir)
            .output().unwrap();
        println!("{output:?}");
        output
    }

    /// Read every recorded fake call.
    ///
    /// Parameters: none.
    ///
    /// Returns: one line per call.
    fn calls(&self) -> Vec<String> {
        println!("parameters=none");
        let calls: Vec<String> = fs::read_to_string(self.dir.join("calls")).unwrap_or_default().lines().map(str::to_string).collect();
        println!("{calls:?}");
        calls
    }

    /// Return the recorded model loads.
    ///
    /// Parameters: none.
    ///
    /// Returns: SDK and CLI load calls in order.
    fn loads(&self) -> Vec<String> {
        println!("parameters=none");
        let loads = self.calls().into_iter().filter(|call| call.starts_with("load ") || call.starts_with("sdk ")).collect();
        println!("{loads:?}");
        loads
    }
}

impl Drop for Fixture {
    /// Remove the fixture directory.
    ///
    /// Parameters: none.
    ///
    /// Returns: nothing.
    fn drop(&mut self) {
        println!("dir={}", self.dir.display());
        let _ = fs::remove_dir_all(&self.dir);
        println!("()");
    }
}

const QWEN_PATH: &str = "OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-v3-GGUF/Qwen4-35B-A3B-Uncensored-Heretic-v3-GSQ-RCO-IQ3_S-00001-of-00002.gguf";

/// A failed load must bring back the model that was active before the switch.
///
/// Parameters: none. Returns: nothing.
#[test]
fn failed_switch_restores_the_previous_model() {
    println!("parameters=none");
    let fake = Fixture::new("restore-previous");
    fake.set("ps", r#"[{"identifier":"alternate-coder","modelKey":"alternate-coder-key","path":"example/alternate-coder.gguf"}]"#);
    fake.set("broken", "qwen4-35b-a3b-uncensored-heretic-v3");
    let output = fake.run(&["qwen4-35b-a3b"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("load failed") && stderr.contains("Failed to load LM Studio model: qwen4-35b-a3b"), "{stderr}");
    let loads = fake.loads();
    assert_eq!(loads.len(), 2, "{loads:?}");
    assert!(loads[0].contains("qwen4-35b-a3b-uncensored-heretic-v3"));
    assert_eq!(loads[1], "load -c 40960 --gpu max --parallel 1 --identifier alternate-coder --ttl 60 --speculative-draft-mtp alternate-coder-key -y");
    assert!(!fake.dir.join("state/selected").exists());
    println!("()");
}

/// Advanced profiles load through the SDK helper with every tuned setting.
///
/// Parameters: none. Returns: nothing.
#[test]
fn advanced_profile_uses_the_sdk_loader() {
    println!("parameters=none");
    let fake = Fixture::new("advanced");
    fake.set("ls", &json!([{"modelKey": "qwen4-35b-a3b@local", "path": QWEN_PATH}]).to_string());
    let output = fake.run(&["qwen4-35b-a3b"]);
    assert!(output.status.success());
    assert_eq!(output.stdout, b"qwen4-35b-a3b\n");
    assert_eq!(fake.loads(), ["sdk loader.mjs --model qwen4-35b-a3b@local --identifier qwen4-35b-a3b --context-length 131072 --gpu max --parallel 1 --ttl 0 --k-cache q8_0 --v-cache q8_0 --context-checkpoints 4 --eval-batch-size 2048 --physical-batch-size 512 --flash-attention --offload-kv-cache --mtp --no-gpu-strict-vram-cap --no-keep-model-in-memory"]);
    assert_eq!(fs::read_to_string(fake.dir.join("state/selected")).unwrap(), "qwen4-35b-a3b\n");
    println!("()");
}

/// The exact loaded artifact is kept; a different quant under the same name is replaced.
///
/// Parameters: none. Returns: nothing.
#[test]
fn only_the_exact_loaded_artifact_is_reused() {
    println!("parameters=none");
    for (key, path, expected) in [
        ("qwen4-35b-a3b-uncensored-heretic-v3", QWEN_PATH, 0),
        ("qwen4-35b-a3b@q2_k_xl", "OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-v3-GGUF/Qwen4-35B-A3B-Uncensored-Heretic-v3-GSQ-RCO-Q2_K_XL-00001-of-00002.gguf", 1),
    ] {
        let fake = Fixture::new(&format!("artifact-{expected}"));
        fake.set("ps", &json!([{"identifier": "qwen4-35b-a3b", "modelKey": key, "path": path}]).to_string());
        assert!(fake.run(&["qwen4-35b-a3b"]).status.success(), "{key}");
        assert_eq!(fake.loads().len(), expected, "{key}");
        assert_eq!(fake.calls().contains(&"unload qwen4-35b-a3b".to_string()), expected == 1, "{key}");
    }
    println!("()");
}

/// Switching frees other switchable models but never a keep-on model.
///
/// Parameters: none. Returns: nothing.
#[test]
fn keep_on_models_are_not_unloaded() {
    println!("parameters=none");
    let fake = Fixture::new("keep-on");
    let mut catalog: Value = serde_json::from_str(&fs::read_to_string(fake.dir.join("catalog.json")).unwrap()).unwrap();
    for profile in catalog["profiles"].as_array_mut().unwrap() {
        if profile["id"] == "vibethinker" {
            profile["default_keep_on"] = json!(true);
        }
    }
    fake.set("catalog.json", &catalog.to_string());
    assert!(fake.run(&["alternate"]).status.success());
    let calls = fake.calls();
    assert!(calls.contains(&"unload qwen4-35b-a3b".to_string()), "{calls:?}");
    assert!(!calls.contains(&"unload vibethinker-1.5b".to_string()), "{calls:?}");
    println!("()");
}

/// Restore needs a saved choice, then loads it; invalid requests change nothing.
///
/// Parameters: none. Returns: nothing.
#[test]
fn restore_and_invalid_requests() {
    println!("parameters=none");
    let fake = Fixture::new("restore");
    for (args, message) in [
        (vec!["--restore"], "no model profile is selected and no boot default is configured"),
        (vec!["--restore", "vibethinker"], "--restore cannot be combined with a profile"),
        (vec![], "a profile or --restore is required"),
        (vec!["unknown"], "Unknown LM Studio model profile: unknown"),
    ] {
        let output = fake.run(&args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains(message), "{args:?}");
        assert!(fake.calls().is_empty(), "{args:?}");
    }
    fs::create_dir_all(fake.dir.join("state")).unwrap();
    fake.set("state/selected", "alternate-coder\n");
    let output = fake.run(&["--restore"]);
    assert_eq!(output.stdout, b"alternate-coder-key\n");
    println!("()");
}

/// Without an override, the helper installed beside the command is used from any folder.
///
/// Parameters: none. Returns: nothing.
#[test]
fn default_sdk_loader_is_an_absolute_path() {
    println!("parameters=none");
    let fake = Fixture::new("default-loader");
    let bin = fake.dir.join("home/.local/bin");
    fs::create_dir_all(&bin).unwrap();
    let command = bin.join("lmstudio-model");
    fs::copy(env!("CARGO_BIN_EXE_lmstudio-model"), &command).unwrap();
    let loader = bin.join("lmstudio-sdk-loader.mjs");
    fs::write(&loader, "").unwrap();
    let output = Command::new(command)
        .arg("qwen4-35b-a3b").arg("--catalog").arg(fake.dir.join("catalog.json"))
        .env("HOME", fake.dir.join("home")).env("LMS_CLI", fake.dir.join("lms"))
        .env("NODE_BIN", fake.dir.join("node")).env("FAKE", &fake.dir)
        .env_remove("LMLA_SDK_LOADER").current_dir("/").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let expected = format!("sdk {} --model", loader.display());
    assert!(fake.loads()[0].starts_with(&expected), "{:?}", fake.loads());
    println!("()");
}

/// Malformed `lms` JSON falls back to the configured load key.
///
/// Parameters: none. Returns: nothing.
#[test]
fn malformed_lms_json_uses_the_configured_key() {
    println!("parameters=none");
    let fake = Fixture::new("bad-json");
    fake.set("ps", "not-json");
    fake.set("ls", "not-json");
    assert!(fake.run(&["qwen4-35b-a3b"]).status.success());
    assert!(fake.loads()[0].contains("--model qwen4-35b-a3b-uncensored-heretic-v3 "));
    println!("()");
}
