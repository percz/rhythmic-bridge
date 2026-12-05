//! Pretty JSON read/write helpers (`plan.json`, `bridge_manifest.json`).

use rb_core::{RbError, RbResult};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::Path;

/// Write `value` as pretty-printed JSON (with a trailing newline), creating
/// the parent directory when needed.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> RbResult<()> {
    ensure_parent(path)?;
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    std::fs::write(path, text).map_err(|e| io_error(path, "write", &e))
}

/// Read and deserialise a JSON file.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> RbResult<T> {
    let text = std::fs::read_to_string(path).map_err(|e| io_error(path, "read", &e))?;
    serde_json::from_str(&text).map_err(|e| RbError::Export(format!("cannot parse {}: {e}", path.display())))
}

/// Create the parent directory of `path` if it does not exist yet.
pub(crate) fn ensure_parent(path: &Path) -> RbResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            std::fs::create_dir_all(parent).map_err(|e| io_error(parent, "create directory", &e))?;
        }
    }
    Ok(())
}

/// An I/O failure that names the file involved.
pub(crate) fn io_error(path: &Path, action: &str, e: &std::io::Error) -> RbError {
    RbError::Export(format!("cannot {action} {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;
    use rb_core::TransitionConfig;

    #[test]
    fn round_trip_creates_parent_and_pretty_prints() {
        let dir = temp_dir("json");
        let path = dir.join("nested").join("config.json");
        let cfg = TransitionConfig::demo(100.0, 140.0);
        write_json(&path, &cfg).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\n  \"bpm_a\": 100.0"));
        assert!(text.ends_with('\n'));
        let back: TransitionConfig = read_json(&path).unwrap();
        assert_eq!(back, cfg);
        let missing: RbResult<TransitionConfig> = read_json(&dir.join("absent.json"));
        assert!(missing.is_err());
        std::fs::write(dir.join("bad.json"), "{ not json").unwrap();
        let bad: RbResult<TransitionConfig> = read_json(&dir.join("bad.json"));
        assert!(matches!(bad, Err(RbError::Export(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
