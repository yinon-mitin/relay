//! What was sent, and what is kept of it once its record is gone.
//!
//! A record leaves the history when the user removes it or when it grows old.
//! What stays in `seen.jsonl` is only what it takes to recognise the same
//! post again: checksums, never the names or the addresses themselves.

use super::store::{self, Item, Job, JobStatus, StagedFile, TRAY, Via};
use crate::files;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// A preview younger than this may belong to something that is not written
/// down yet.
const SETTLED: Duration = Duration::from_secs(3600);

/// One sent file. `keys` are the addresses it can be recognised by.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Sent {
    pub at: u64,
    pub name: String,
    pub page: String,
    pub keys: Vec<String>,
    pub sha256: String,
    pub bytes: u64,
    pub link: String,
    pub thumb: String,
    /// The chat id. Empty in records made before channels could be chosen.
    pub channel: String,
    pub channel_title: String,
    /// Files of one post share it.
    pub post: String,
    /// Where the user's own file is.
    pub path: String,
    pub duration: f64,
}

impl Sent {
    pub fn of(job: &Job, item: &Item, file: &StagedFile, post: &str, link: &str) -> Sent {
        let own = item.via == Via::Local;
        let name = file.path.file_name().unwrap_or_default();
        Sent {
            at: crate::util::now(),
            name: name.to_string_lossy().into_owned(),
            page: item.page.clone(),
            keys: store::item_keys(item),
            sha256: file.sha256.clone(),
            bytes: file.bytes,
            link: link.to_string(),
            thumb: item.thumb.clone(),
            channel: job.channel.clone(),
            channel_title: job.channel_title.clone(),
            post: post.to_string(),
            path: if own {
                file.path.to_string_lossy().into_owned()
            } else {
                String::new()
            },
            duration: item.duration,
        }
    }

    /// What the window knows the post of this record by.
    fn reference(&self) -> String {
        if self.post.is_empty() {
            format!("{}-{}", self.at, self.sha256)
        } else {
            self.post.clone()
        }
    }
}

/// What is left of a removed record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
struct Seen {
    /// Checksums of the addresses.
    keys: Vec<String>,
    sha256: String,
    channel: String,
}

impl From<&Sent> for Seen {
    fn from(sent: &Sent) -> Seen {
        Seen {
            keys: sent.keys.iter().map(|k| digest(k)).collect(),
            sha256: sent.sha256.clone(),
            channel: sent.channel.clone(),
        }
    }
}

fn digest(key: &str) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(key.as_bytes()))
}

pub fn path() -> Result<PathBuf> {
    Ok(files::state_dir()?.join("history.jsonl"))
}

fn seen_path() -> Result<PathBuf> {
    Ok(files::state_dir()?.join("seen.jsonl"))
}

/// A file that is not there is empty. Any other trouble is an error: what
/// follows deletes what the history does not name.
fn read(path: PathBuf) -> Result<String> {
    match std::fs::read(&path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| format!("read {}", path.display())),
    }
}

fn parsed<T: serde::de::DeserializeOwned>(text: &str) -> impl Iterator<Item = T> {
    text.lines().filter_map(|l| serde_json::from_str(l).ok())
}

/// Held while the history is added to or written anew.
fn lock() -> Result<Option<std::fs::File>> {
    files::lock("history.lock", true)
}

/// Append and flush to disk before returning: the caller deletes the original
/// right after this.
pub fn record_sent(entry: &Sent) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    let _held = lock()?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path()?)?;
    file.write_all(&line)?;
    file.sync_all()?;
    Ok(())
}

/// Addresses and checksums of everything sent. A damaged line is skipped.
#[derive(Default)]
pub struct Known {
    keys: HashSet<String>,
    sums: HashSet<String>,
}

impl Known {
    /// What `channel` has already. Without a chosen channel, or for a record
    /// that does not name one, assume it does: asking once too often is better
    /// than posting twice.
    pub fn load(channel: &str) -> Known {
        let meant = |of: &str| channel.is_empty() || of.is_empty() || of == channel;
        // In this order: a record that is being removed is in `seen` before
        // it leaves the history.
        let history = path().and_then(read).unwrap_or_default();
        let seen = seen_path().and_then(read).unwrap_or_default();
        let history = parsed::<Sent>(&history).map(|s| Seen::from(&s));
        let mut known = Known::default();
        for old in history
            .chain(parsed::<Seen>(&seen))
            .filter(|s| meant(&s.channel))
        {
            known.keys.extend(old.keys);
            if !old.sha256.is_empty() {
                known.sums.insert(old.sha256);
            }
        }
        known
    }

    pub fn has_item(&self, item: &Item) -> bool {
        let keys = store::item_keys(item);
        keys.iter().any(|k| self.keys.contains(&digest(k)))
    }

    pub fn has_sum(&self, sum: &str) -> bool {
        self.sums.contains(sum)
    }
}

/// Which records to remove.
pub enum Which {
    /// The posts the window names.
    Posts(HashSet<String>),
    /// Those sent before this moment.
    Before(u64),
    All,
}

/// Take records out of the history, leaving what it takes to recognise them.
/// Finished jobs and previews go with them. Returns how many records went.
pub fn forget(which: &Which) -> Result<usize> {
    let gone = {
        let _held = lock()?;
        let mut gone = Vec::new();
        let mut kept = String::new();
        for line in read(path()?)?.lines() {
            let removed = serde_json::from_str::<Sent>(line)
                .ok()
                .filter(|s| match which {
                    Which::Posts(named) => named.contains(&s.reference()),
                    Which::Before(moment) => s.at < *moment,
                    Which::All => true,
                });
            match removed {
                Some(sent) => gone.push(sent),
                None => {
                    kept.push_str(line);
                    kept.push('\n');
                }
            }
        }
        if !gone.is_empty() {
            // First what stays of them: between the two writes a record is in
            // both files, never in neither.
            remember(&gone)?;
            files::write_private(&path()?, kept.as_bytes())?;
        }
        gone
    };
    drop_jobs(which, &gone)?;
    sweep(&gone.iter().map(|s| PathBuf::from(&s.thumb)).collect())?;
    Ok(gone.len())
}

/// Remove the history and also what stayed of earlier records: after this,
/// nothing is known to have been sent.
pub fn erase() -> Result<usize> {
    let count = forget(&Which::All)?;
    let _held = lock()?;
    files::write_private(&seen_path()?, b"")?;
    Ok(count)
}

/// What goes by itself: records older than the user keeps them, and previews
/// that nothing shows.
pub fn tidy() -> Result<usize> {
    let days = u64::from(store::load()?.config.keep_days);
    if days == 0 {
        sweep(&HashSet::new())?;
        return Ok(0);
    }
    let moment = crate::util::now().saturating_sub(days * 86400);
    forget(&Which::Before(moment))
}

fn remember(gone: &[Sent]) -> Result<()> {
    let text = read(seen_path()?)?;
    let mut have: HashSet<Seen> = parsed(&text).collect();
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for sent in gone {
        let seen = Seen::from(sent);
        if have.insert(seen.clone()) {
            out.push_str(&serde_json::to_string(&seen)?);
            out.push('\n');
        }
    }
    files::write_private(&seen_path()?, out.as_bytes())
}

/// Finished jobs hold the same names and addresses as the history.
fn drop_jobs(which: &Which, gone: &[Sent]) -> Result<()> {
    let sent: HashSet<(&str, &str)> = gone
        .iter()
        .map(|s| (s.sha256.as_str(), s.channel.as_str()))
        .collect();
    let goes =
        |job: &Job| {
            job.id != TRAY
                && job.status == JobStatus::Done
                && match which {
                    Which::Posts(_) => job.items.iter().flat_map(|i| &i.files).any(|f| {
                        f.sent && sent.contains(&(f.sha256.as_str(), job.channel.as_str()))
                    }),
                    Which::Before(moment) => job.created < *moment,
                    Which::All => true,
                }
        };
    if !store::load()?.jobs.iter().any(goes) {
        return Ok(());
    }
    store::update(|s| {
        s.jobs.retain(|j| !goes(j));
        Ok(())
    })
}

/// Delete previews that neither the history nor the queue names: those of the
/// records that just went at once, others when they have settled.
fn sweep(gone: &HashSet<PathBuf>) -> Result<()> {
    let dir = store::thumbs_dir()?;
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("read {}", dir.display())),
    };
    // The queue first: what leaves it during this is in the history by then.
    let queue = store::load()?;
    let history = read(path()?)?;
    let shown: HashSet<PathBuf> = queue
        .jobs
        .into_iter()
        .flat_map(|j| j.items)
        .map(|i| i.thumb)
        .chain(parsed::<Sent>(&history).map(|s| s.thumb))
        .map(PathBuf::from)
        .collect();
    for entry in entries.flatten() {
        let file = entry.path();
        if shown.contains(&file) {
            continue;
        }
        let made = entry.metadata().and_then(|m| m.modified());
        let age = made
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok());
        if gone.contains(&file) || age.is_some_and(|a| a >= SETTLED) {
            store::delete_inside(&dir, &file)?;
        }
    }
    Ok(())
}
