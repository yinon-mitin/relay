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
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp{}-{n}", std::process::id()));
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

/// Hold a lock file of ours. `None` when it is taken and `wait` is false.
pub fn lock(name: &str, wait: bool) -> Result<Option<std::fs::File>> {
    use std::os::fd::AsRawFd;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(state_dir()?.join(name))?;
    let how = libc::LOCK_EX | if wait { 0 } else { libc::LOCK_NB };
    while unsafe { libc::flock(file.as_raw_fd(), how) } != 0 {
        let e = std::io::Error::last_os_error();
        match e.kind() {
            std::io::ErrorKind::Interrupted => {}
            std::io::ErrorKind::WouldBlock => return Ok(None),
            _ => return Err(e).context("lock the queue"),
        }
    }
    Ok(Some(file))
}
