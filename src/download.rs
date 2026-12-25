//! Download the catalog's selected models, resuming partial files and checking their pins.
//!
//! Direct http(s) files need a sha256 pin. Models with a source go through `lms get`.

use crate::boot::{download_specs, parse_selection, FIELD_SEPARATOR};
use crate::registry::load_registry;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where models come from and where they are stored.
pub struct Paths {
    pub home: PathBuf,
    pub catalog: PathBuf,
    pub models_dir: PathBuf,
}

/// Download every selected model that is not already present and verified.
///
/// Parameters: paths - home, catalog and model folder.
///
/// Returns: the number of models still missing, or a catalog error.
pub fn download_models(paths: &Paths) -> Result<usize, String> {
    eprintln!("download_models: catalog={} models_dir={}", paths.catalog.display(), paths.models_dir.display());
    if !paths.catalog.is_file() {
        log(&format!("no catalog at {}; nothing to download", paths.catalog.display()));
        eprintln!("download_models: pending=0");
        return Ok(0);
    }
    let registry = load_registry(&paths.catalog)?;
    let selected = parse_selection(&env::var("LMLA_INSTALL_MODELS").unwrap_or_default());
    let specs = download_specs(&registry, if selected.is_empty() { None } else { Some(&selected) })?;
    let mut pending = 0;
    for spec in specs {
        let fields: Vec<&str> = spec.split(FIELD_SEPARATOR).collect();
        let [id, url, source, model_path, sha256] = fields[..] else {
            return Err(format!("unexpected download entry with {} fields", fields.len()));
        };
        let done = if source.is_empty() {
            download_file(id, url, sha256, &paths.models_dir.join(model_path))
        } else {
            download_source(id, source, &paths.home)
        };
        pending += usize::from(!done);
    }
    eprintln!("download_models: pending={pending}");
    Ok(pending)
}

/// Download one pinned file next to its destination, then move it into place once verified.
///
/// Parameters: id - model id; url - http(s) address; sha256 - pin; target - final file.
///
/// Returns: whether the verified file is in place.
fn download_file(id: &str, url: &str, sha256: &str, target: &Path) -> bool {
    eprintln!("download_file: id={id} target={}", target.display());
    let done = if url.is_empty() {
        true
    } else if sha256.is_empty() {
        log(&format!("refusing to download {id} from {url}: no sha256 pin (custom http(s) downloads require LMLA_CUSTOM_MODEL_SHA256); failing closed"));
        false
    } else {
        matches_pin(target, sha256) || fetch_verified(id, url, sha256, target)
    };
    eprintln!("download_file: done={done}");
    done
}

/// Resume a partial download, verify it and move it into place.
///
/// An interrupted transfer keeps its partial file. A complete file with the wrong checksum is
/// removed, because resuming it could never succeed.
///
/// Parameters: id - model id; url - http(s) address; sha256 - pin; target - final file.
///
/// Returns: whether the verified file is in place.
fn fetch_verified(id: &str, url: &str, sha256: &str, target: &Path) -> bool {
    eprintln!("fetch_verified: id={id} target={}", target.display());
    log(&format!("downloading model: {id}"));
    let mut name = OsString::from(target);
    name.push(".part");
    let partial = PathBuf::from(name);
    let prepared = target.parent().map(fs::create_dir_all).transpose();
    let fetched = prepared.is_ok()
        && (matches_pin(&partial, sha256)
            || Command::new("curl")
                .args(["-L", "--fail", "--retry", "8", "--retry-delay", "3", "--continue-at", "-", url, "--output"])
                .arg(&partial)
                .status()
                .is_ok_and(|status| status.success()));
    let done = if !fetched {
        log(&format!("download incomplete for {id}; will resume on the next run"));
        false
    } else if !matches_pin(&partial, sha256) {
        log(&format!("sha256 mismatch for {id}; removing the unverified file"));
        let _ = fs::remove_file(&partial);
        false
    } else if let Err(error) = fs::rename(&partial, target) {
        log(&format!("could not store {id}: {error}"));
        false
    } else {
        log(&format!("completed model: {id}"));
        true
    };
    eprintln!("fetch_verified: done={done}");
    done
}

/// Download one model repository through LM Studio.
///
/// Parameters: id - model id; source - `lms get` model name or link; home - user home folder.
///
/// Returns: whether `lms get` succeeded.
fn download_source(id: &str, source: &str, home: &Path) -> bool {
    eprintln!("download_source: id={id} source={source}");
    log(&format!("downloading model through LM Studio: {id} ({source})"));
    let program = [".lmstudio/bin/lms", ".local/bin/lms"].iter().map(|name| home.join(name))
        .find(|file| file.is_file())
        .unwrap_or_else(|| PathBuf::from("lms"));
    let done = Command::new(program)
        .args(["get", "--gguf", "--yes", source])
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !done {
        log(&format!("LM Studio download incomplete for {id}; will retry on the next run"));
    }
    eprintln!("download_source: done={done}");
    done
}

/// Compare a file with its sha256 pin.
///
/// Parameters: file - file to read; sha256 - expected hex digest.
///
/// Returns: whether the file exists and matches.
fn matches_pin(file: &Path, sha256: &str) -> bool {
    eprintln!("matches_pin: file={}", file.display());
    let matches = file.is_file()
        && Command::new("sha256sum").arg("--").arg(file).output().is_ok_and(|output| {
            let text = String::from_utf8_lossy(&output.stdout);
            let digest = text.trim_start_matches('\\').split_whitespace().next().unwrap_or("");
            output.status.success() && digest.eq_ignore_ascii_case(sha256)
        });
    eprintln!("matches_pin: {matches}");
    matches
}

/// Print one timestamped progress line for the user and the service journal.
///
/// Parameters: message - text to show.
///
/// Returns: nothing.
pub fn log(message: &str) {
    let time = Command::new("date").arg("+%Y-%m-%dT%H:%M:%S%z").output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default();
    println!("[{time}] [lmstudio-download] {message}");
    let _ = std::io::stdout().flush();
}
