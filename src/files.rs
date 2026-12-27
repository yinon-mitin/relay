//! Relay's own files. Everything here is readable by the owner only.
use anyhow::{Context, Result};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// `$RELAY_STATE`, else `$XDG_STATE_HOME/relay`, else `~/.local/state/relay`.
pub fn state_dir() -> Result<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let dir = if let Some(dir) = set("RELAY_STATE") {
        PathBuf::from(dir)
    } else if let Some(base) = set("XDG_STATE_HOME") {
        PathBuf::from(base).join("relay")
    } else {
        PathBuf::from(set("HOME").context("HOME is not set")?).join(".local/state/relay")
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .with_context(|| format!("create {}", dir.display()))?;
    Ok(dir)
}

/// Replace a file in one step; it is private from the first byte.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&tmp, path).with_context(|| format!("write {}", path.display()))
}
