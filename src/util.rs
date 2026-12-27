//! Small things several parts need: names, ids, time, the web client.
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// Where files go that the user wants to keep.
pub fn downloads() -> PathBuf {
    std::env::var_os("XDG_DOWNLOAD_DIR")
        .filter(|v| !v.is_empty())
        .map_or_else(|| home().join("Downloads"), PathBuf::from)
        .join("Relay")
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Sorts by time and does not repeat.
pub fn new_id() -> String {
    let mut noise = [0u8; 4];
    let _ = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut noise));
    format!("{:x}-{:08x}", now(), u32::from_le_bytes(noise))
}

/// At most `most` bytes, without splitting a character.
pub fn cut(text: &str, most: usize) -> &str {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// One line that is safe to show.
pub fn one_line(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A single file name out of any text. Empty when nothing is left of it.
pub fn clean_name(name: &str) -> String {
    let name: String = one_line(name)
        .chars()
        .map(|c| if matches!(c, '/' | '\\') { '_' } else { c })
        .collect();
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if name.len() <= 180 {
        return name.to_string();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.len() <= 8 => format!("{}.{ext}", cut(stem, 170)),
        _ => cut(name, 180).to_string(),
    }
}

/// The last part of an address as a file name.
pub fn name_from_url(url: &str, fallback: &str) -> String {
    let bare = url.split(['?', '#']).next().unwrap_or("");
    let path = bare.split_once("://").map_or(bare, |(_, rest)| rest);
    let last = path.split_once('/').map_or("", |(_, path)| path);
    let last = last.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    match clean_name(&percent_decode(last)) {
        name if name.is_empty() => fallback.to_string(),
        name => name,
    }
}

fn percent_decode(text: &str) -> String {
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let hex = |b: u8| (b as char).to_digit(16);
        if let (b'%', [a, b, ..]) = (first, tail)
            && let (Some(a), Some(b)) = (hex(*a), hex(*b))
        {
            out.push((a * 16 + b) as u8);
            rest = &tail[2..];
        } else {
            out.push(first);
            rest = tail;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `name` in `dir`, numbered when it is taken.
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let mut path = dir.join(name);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let mut n = 2;
    while path.symlink_metadata().is_ok() {
        path = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    path
}

pub fn client() -> Result<reqwest::Client> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let made = new_client()?;
    Ok(CLIENT.get_or_init(|| made).clone())
}

/// A client with connections of its own.
pub fn new_client() -> Result<reqwest::Client> {
    let client = reqwest::Client::builder().connect_timeout(Duration::from_secs(20));
    Ok(client.build()?)
}

pub async fn sha256(path: &Path) -> Result<String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        use sha2::Digest;
        let mut sum = sha2::Sha256::new();
        std::io::copy(&mut std::fs::File::open(path)?, &mut sum)?;
        Ok(format!("{:x}", sum.finalize()))
    })
    .await?
}

/// The language of the desktop, from the same place the shell takes it:
/// a file with its code. Without the file the desktop is English.
pub fn language() -> String {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let file = set("OMARCHY_LANGUAGE_FILE").map(std::path::PathBuf::from);
    let file = file.unwrap_or_else(|| {
        let config = set("XDG_CONFIG_HOME").map(std::path::PathBuf::from);
        let config = config.unwrap_or_else(|| home().join(".config"));
        config.join("omarchy/language")
    });
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_leave_their_folder() {
        assert_eq!(clean_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(clean_name(".."), "");
        assert_eq!(clean_name("a\nb.jpg"), "a b.jpg");
        assert!(clean_name(&format!("{}.jpg", "ю".repeat(300))).ends_with(".jpg"));
        assert_eq!(
            name_from_url("https://a/x/%2e%2e%2fb.jpg?s=1", "m"),
            "_b.jpg"
        );
        assert_eq!(name_from_url("https://a.com", "media"), "media");
        assert_eq!(name_from_url("https://a/100%.jpg", "m"), "100%.jpg");
    }
}
