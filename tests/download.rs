//! Public behavior of `lmstudio-download-models` with a fake `curl` and `lms`.

use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

/// sha256 of `good-model-content`.
const PIN: &str = "c8dfc6b1813ac7be2d4fbb1634f8e58c87053e55a3454f66c00120eb5ac95b73";

/// Fake curl: append the rest of the file to the partial, or stop when `offline` exists.
const CURL: &str = r#"#!/bin/sh
echo "curl $*" >> "$HOME/calls"
while [ "$1" != --output ]; do shift; done
[ ! -e "$HOME/offline" ] || { printf good- >> "$2"; exit 18; }
have=0; [ ! -e "$2" ] || have=$(wc -c < "$2")
printf good-model-content | tail -c +$((have + 1)) >> "$2"
"#;

/// Fake LM Studio CLI.
const LMS: &str = "#!/bin/sh\necho \"lms $*\" >> \"$HOME/calls\"\n[ ! -e \"$HOME/offline\" ]\n";

/// Create an isolated home with fake commands and a catalog.
///
/// Parameters: name - unique suffix; profiles - catalog models.
///
/// Returns: the home folder.
fn home(name: &str, profiles: Value) -> PathBuf {
    println!("name={name} profiles={profiles}");
    let home = std::env::temp_dir().join(format!("lmstudio-download-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    for (file, body) in [("bin/curl", CURL), (".lmstudio/bin/lms", LMS)] {
        let file = home.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, body).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let catalog = home.join(".config/lmstudio-local-agents/configs/lmstudio/model-profiles.json");
    fs::create_dir_all(catalog.parent().unwrap()).unwrap();
    fs::write(catalog, json!({"profiles": profiles}).to_string()).unwrap();
    println!("{}", home.display());
    home
}

/// Describe one direct download.
///
/// Parameters: id - model id; sha256 - pin.
///
/// Returns: the catalog profile.
fn file_profile(id: &str, sha256: &str) -> Value {
    println!("id={id} sha256={sha256}");
    let profile = json!({"id": id, "default_install": true, "download_url": format!("https://example.com/{id}.gguf"), "model_path": format!("{id}/{id}.gguf"), "sha256": sha256});
    println!("{profile}");
    profile
}

/// Run the downloader in an isolated home.
///
/// Parameters: home - fake home; args - options.
///
/// Returns: the finished process.
fn run(home: &PathBuf, args: &[&str]) -> Output {
    println!("home={} args={args:?}", home.display());
    let output = Command::new(env!("CARGO_BIN_EXE_lmstudio-download-models"))
        .args(args).env_clear().env("HOME", home)
        .env("PATH", format!("{}:/usr/bin:/bin", home.join("bin").display()))
        .output().unwrap();
    println!("{output:?}");
    output
}

/// Read a file as text, or an empty string.
///
/// Parameters: home - fake home; name - relative file.
///
/// Returns: the text.
fn read(home: &PathBuf, name: &str) -> String {
    println!("home={} name={name}", home.display());
    let text = fs::read_to_string(home.join(name)).unwrap_or_default();
    println!("{text}");
    text
}

/// Pinned files are stored once, while unpinned and wrong files never are.
///
/// Parameters: none. Returns: nothing.
#[test]
fn files_need_a_matching_pin() {
    println!("parameters=none");
    let home = home("pins", json!([file_profile("open", ""), file_profile("bad", &"0".repeat(64)), file_profile("good", PIN)]));
    let output = run(&home, &["--strict"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stdout);
    for expected in ["refusing to download open", "sha256 mismatch for bad", "completed model: good"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(!home.join(".lmstudio/models/open").exists());
    assert_eq!(fs::read_dir(home.join(".lmstudio/models/bad")).unwrap().count(), 0);
    assert_eq!(read(&home, ".lmstudio/models/good/good.gguf"), "good-model-content");
    assert_eq!(read(&home, "calls").lines().count(), 2);
    let output = run(&home, &[]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("still pending"));
    assert!(!read(&home, "calls").lines().skip(2).any(|call| call.contains("good.gguf")));
    fs::remove_dir_all(home).unwrap();
    println!("()");
}

/// An interrupted transfer keeps its partial file and resumes on the next run.
///
/// Parameters: none. Returns: nothing.
#[test]
fn interrupted_files_resume() {
    println!("parameters=none");
    let home = home("resume", json!([file_profile("good", PIN)]));
    fs::write(home.join("offline"), "").unwrap();
    assert!(run(&home, &[]).status.success());
    assert_eq!(read(&home, ".lmstudio/models/good/good.gguf.part"), "good-");
    fs::remove_file(home.join("offline")).unwrap();
    assert!(run(&home, &["--strict"]).status.success());
    assert_eq!(read(&home, ".lmstudio/models/good/good.gguf"), "good-model-content");
    assert!(!home.join(".lmstudio/models/good/good.gguf.part").exists());
    fs::remove_dir_all(home).unwrap();
    println!("()");
}

/// Repository models go through `lms get`, and a failure is reported.
///
/// Parameters: none. Returns: nothing.
#[test]
fn sources_use_lm_studio() {
    println!("parameters=none");
    let home = home("source", json!([{"id": "hosted", "default_install": true, "download_source": "acme/Tiny-GGUF@Q4_K_M", "model_path": "acme/Tiny-GGUF"}]));
    assert!(run(&home, &["--strict"]).status.success());
    assert_eq!(read(&home, "calls"), "lms get --gguf --yes acme/Tiny-GGUF@Q4_K_M\n");
    fs::write(home.join("offline"), "").unwrap();
    assert_eq!(run(&home, &["--strict"]).status.code(), Some(1));
    assert_eq!(run(&home, &[]).status.code(), Some(0));
    fs::remove_dir_all(home).unwrap();
    println!("()");
}

/// A missing catalog is not an error; a broken one or a wrong option is.
///
/// Parameters: none. Returns: nothing.
#[test]
fn catalog_and_option_errors() {
    println!("parameters=none");
    let home = home("errors", json!([]));
    let catalog = home.join(".config/lmstudio-local-agents/configs/lmstudio/model-profiles.json");
    assert_eq!(run(&home, &["--mystery"]).status.code(), Some(2));
    fs::write(&catalog, "not json").unwrap();
    assert_eq!(run(&home, &["--strict"]).status.code(), Some(1));
    assert_eq!(run(&home, &[]).status.code(), Some(0));
    fs::remove_file(&catalog).unwrap();
    let output = run(&home, &["--strict"]);
    assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("nothing to download"));
    fs::remove_dir_all(home).unwrap();
    println!("()");
}

/// Multi-shard profiles download and verify every shard, and reject unpinned or malformed shards.
///
/// Parameters: none.
/// Returns: nothing.
#[test]
fn multi_shard_profiles_download_and_verify_every_file() {
    println!("parameters=none");
    let shard_profile = json!({
        "id": "sharded",
        "default_install": true,
        "download_url": "https://example.com/sharded-00001-of-00002.gguf",
        "model_path": "owner/sharded/sharded-00001-of-00002.gguf",
        "sha256": PIN,
        "extra_files": [{
            "download_url": "https://example.com/sharded-00002-of-00002.gguf",
            "model_path": "owner/sharded/sharded-00002-of-00002.gguf",
            "sha256": PIN
        }]
    });
    let home_ok = home("shards-ok", json!([shard_profile]));
    let output = run(&home_ok, &["--strict"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(read(&home_ok, ".lmstudio/models/owner/sharded/sharded-00001-of-00002.gguf"), "good-model-content");
    assert_eq!(read(&home_ok, ".lmstudio/models/owner/sharded/sharded-00002-of-00002.gguf"), "good-model-content");
    assert_eq!(read(&home_ok, "calls").lines().count(), 2);
    assert!(run(&home_ok, &["--strict"]).status.success());
    assert_eq!(read(&home_ok, "calls").lines().count(), 2);
    fs::remove_dir_all(home_ok).unwrap();

    let unpinned_shard = json!({
        "id": "sharded-open",
        "default_install": true,
        "download_url": "https://example.com/open-00001-of-00002.gguf",
        "model_path": "owner/open/open-00001-of-00002.gguf",
        "sha256": PIN,
        "extra_files": [{
            "download_url": "https://example.com/open-00002-of-00002.gguf",
            "model_path": "owner/open/open-00002-of-00002.gguf",
            "sha256": ""
        }]
    });
    let home_open = home("shards-open", json!([unpinned_shard]));
    let output = run(&home_open, &["--strict"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!home_open.join(".lmstudio/models/owner/open/open-00002-of-00002.gguf").exists());
    fs::remove_dir_all(home_open).unwrap();

    let malformed_shard = json!({
        "id": "sharded-bad",
        "default_install": true,
        "download_url": "https://example.com/bad-00001-of-00002.gguf",
        "model_path": "owner/bad/bad-00001-of-00002.gguf",
        "sha256": PIN,
        "extra_files": [{"download_url": "https://example.com/missing-path.gguf"}]
    });
    let home_bad = home("shards-bad", json!([malformed_shard]));
    let output = run(&home_bad, &["--strict"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    fs::remove_dir_all(home_bad).unwrap();
    println!("()");
}
