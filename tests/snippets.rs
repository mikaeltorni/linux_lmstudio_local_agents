//! Checks for the installer catalog snippets.

use std::path::PathBuf;
use std::process::Command;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_lmstudio-snippets"))
}

fn catalog() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("configs/lmstudio/model-profiles.json")
}

#[test]
fn selection_from_ids_matches_the_shipped_vibethinker_rule() {
    let output = Command::new(bin())
        .args(["selection-from-ids", catalog().to_str().unwrap(), "vibethinker"])
        .output()
        .expect("snippets");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        r#"{"selected_ids": ["vibethinker"], "autostart_ids": []}"#
    );
}
