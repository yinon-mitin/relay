//! The queue file and the history of what was sent.
//!
//! One job is special: the tray. It collects files, from the computer and from
//! the web, until the user makes posts of them. Sending takes them out of the
//! tray into a job of their own.
use crate::files;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    /// Finding out what is behind the address.
    #[default]
    Resolving,
    /// Waiting for the user: `question` says why.
    Confirm,
    Active,
    Paused,
    Stopped,
    /// Finished, but some items need attention.
    Error,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemStatus {
    #[default]
    Waiting,
    Downloading,
    Ready,
    Sending,
    Sent,
    /// Sent before, so skipped.
    Duplicate,
    Error,
    /// The connection broke while publishing: the post may or may not exist.
    Unsure,
}

impl ItemStatus {
    pub fn finished(self) -> bool {
        matches!(
            self,
            Self::Sent | Self::Duplicate | Self::Error | Self::Unsure
        )
    }
}

/// How an item is fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Via {
    /// `url` is the media file itself.
    #[default]
    Direct,
    /// `url` is a page that yt-dlp understands.
    YtDlp,
    /// `url` is a post that is resolved when its turn comes.
    Page,
    /// A file of the user's, already in `files`. Never deleted.
    Local,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StagedFile {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    pub sent: bool,
    pub link: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub url: String,
    pub via: Via,
    /// The page the item belongs to: referer, source link, and history key.
    pub page: String,
    /// Position in a gallery-dl listing (1-based), 0 when it came otherwise.
    pub index: usize,
    pub name: String,
    pub status: ItemStatus,
    pub files: Vec<StagedFile>,
    pub bytes: u64,
    pub total: u64,
    pub error: String,
    pub link: String,
    pub thumb: String,
    /// A small picture of it on the web, until `thumb` is there.
    pub preview: String,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    /// Items with the same mark, side by side, are one post.
    pub album: String,
    pub caption: String,
    /// The page address stands for this one item.
    pub alone: bool,
    /// Publishing has begun: after a crash the outcome is unknown.
    pub publishing: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Job {
    pub id: String,
    pub source: String,
    pub title: String,
    pub created: u64,
    pub status: JobStatus,
    /// Goes to the tray instead of the channel.
    pub collect: bool,
    /// Made in the tray: `album` says what one post is. Otherwise the items
    /// go out in tens.
    pub composed: bool,
    /// Where it goes, fixed when the job is made: changing the channel later
    /// must not redirect what is under way. Empty means the current setting.
    pub channel: String,
    pub channel_title: String,
    /// The user has agreed to send what was sent before.
    pub force: bool,
    /// Why the job waits in `Confirm`: "many", "repeat", or
    /// "partial".
    pub question: String,
    /// Telegram asked to wait until this moment.
    pub wait_until: u64,
    pub error: String,
    /// What the browser saw on the page, best first. Used when no tool knows
    /// the site.
    pub media: Vec<String>,
    /// Exactly these addresses, no guessing (right-click on one picture).
    pub exact: bool,
    /// Items found, and how many of them were sent before.
    pub found: usize,
    pub known: usize,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Put the source link under each post.
    pub caption_source: bool,
    /// The language of the words that carry the link: "ru", otherwise English.
    pub caption_language: String,
    /// Photos that Telegram would reduce go as files.
    pub photo_files: bool,
    /// Where to send: a chat id.
    pub channel: String,
    pub channel_title: String,
    /// Pages from the browser go to the tray.
    pub collect: bool,
    /// Tiles in a row, 2 to 12.
    pub columns: u8,
}

pub const TRAY: &str = "tray";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub version: u32,
    pub config: Config,
    /// For ids in the tray, which outlives its items.
    pub counter: u64,
    pub jobs: Vec<Job>,
}

impl Item {
    pub fn kind(&self) -> &'static str {
        kind_of(&self.name)
    }
}

impl Sent {
    pub fn of(job: &Job, item: &Item, file: &StagedFile, post: &str, link: &str) -> Sent {
        let own = item.via == Via::Local;
        let name = file.path.file_name().unwrap_or_default();
        Sent {
            at: crate::util::now(),
            name: name.to_string_lossy().into_owned(),
            page: item.page.clone(),
            keys: item_keys(item),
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
}

impl Job {
    /// Forget the files of a stopped job that wait to be sent, and return
    /// them for deletion. An item that is half in the channel keeps its rest:
    /// downloading it anew would post the first half twice.
    pub fn discard_ready(&mut self) -> Vec<PathBuf> {
        let mut gone = Vec::new();
        for item in &mut self.items {
            if item.status == ItemStatus::Ready && !item.files.iter().any(|f| f.sent) {
                gone.extend(item.files.drain(..).map(|f| f.path));
                item.status = ItemStatus::Waiting;
                item.bytes = 0;
            }
        }
        gone
    }
}

impl Store {
    pub fn job(&self, id: &str) -> Result<&Job> {
        let job = self.jobs.iter().find(|j| j.id == id);
        job.with_context(|| format!("There is no job {id}"))
    }

    pub fn job_mut(&mut self, id: &str) -> Result<&mut Job> {
        let job = self.jobs.iter_mut().find(|j| j.id == id);
        job.with_context(|| format!("There is no job {id}"))
    }

    pub fn item_mut(&mut self, job: &str, item: &str) -> Result<&mut Item> {
        let found = self.job_mut(job)?.items.iter_mut().find(|i| i.id == item);
        found.with_context(|| format!("There is no item {item} in job {job}"))
    }

    pub fn new_mark(&mut self) -> String {
        self.counter += 1;
        format!("t{}", self.counter)
    }

    /// Put items into the tray, each under a new id.
    pub fn collect(&mut self, mut items: Vec<Item>) {
        for item in &mut items {
            item.id = self.new_mark();
            item.error.clear();
            item.publishing = false;
            if !item.files.is_empty() {
                item.bytes = item.files.iter().map(|f| f.bytes).sum();
                item.total = item.bytes;
            }
        }
        if !self.jobs.iter().any(|j| j.id == TRAY) {
            self.jobs.push(Job {
                id: TRAY.into(),
                created: crate::util::now(),
                status: JobStatus::Active,
                ..Job::default()
            });
        }
        let tray = self.job_mut(TRAY).expect("it was just made");
        tray.items.extend(items);
    }
}

fn path() -> Result<PathBuf> {
    Ok(files::state_dir()?.join("queue.json"))
}

pub fn history_path() -> Result<PathBuf> {
    Ok(files::state_dir()?.join("history.jsonl"))
}

pub fn thumbs_dir() -> Result<PathBuf> {
    Ok(files::state_dir()?.join("thumbs"))
}

/// Downloaded files that wait to be sent.
pub fn staging() -> Result<PathBuf> {
    Ok(files::state_dir()?.join("files"))
}

/// An unreadable file is an error, not a fresh start: starting empty would
/// forget which files are still waiting to be sent.
pub fn load() -> Result<Store> {
    let path = path()?;
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is damaged; move it aside", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Store::default()),
        Err(e) => Err(e).with_context(|| format!("read {}", path.display())),
    }
}

/// Change the queue. The kernel frees the lock however the process ends.
pub fn update<T>(f: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    let _held = files::lock("queue.lock", true)?;
    let mut store = load()?;
    store.version = 1;
    let out = f(&mut store)?;
    files::write_private(&path()?, &serde_json::to_vec(&store)?)?;
    Ok(out)
}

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

/// Append and flush to disk before returning: the caller deletes the original
/// right after this.
pub fn record_sent(entry: &Sent) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(history_path()?)?;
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
        let mut known = Known::default();
        let text = history_path()
            .and_then(|p| Ok(std::fs::read_to_string(p)?))
            .unwrap_or_default();
        for sent in text
            .lines()
            .filter_map(|l| serde_json::from_str::<Sent>(l).ok())
            .filter(|s| channel.is_empty() || s.channel.is_empty() || s.channel == channel)
        {
            known.keys.extend(sent.keys);
            if !sent.sha256.is_empty() {
                known.sums.insert(sent.sha256);
            }
        }
        known
    }

    pub fn has_item(&self, item: &Item) -> bool {
        item_keys(item).iter().any(|k| self.keys.contains(k))
    }

    pub fn has_sum(&self, sum: &str) -> bool {
        self.sums.contains(sum)
    }
}

/// Addresses that identify an item. The page counts only when it holds this
/// one item: every picture of a gallery shares the gallery's address.
pub fn item_keys(item: &Item) -> Vec<String> {
    let mut keys = vec![address_key(&item.url)];
    if item.alone || item.via == Via::Page {
        keys.push(address_key(&item.page));
    }
    keys.retain(|k| !k.is_empty());
    keys.dedup();
    keys
}

/// An address without the parts that change between visits: the fragment
/// always, and the query when the path already names a media file (there it
/// holds a signature or a size).
pub fn address_key(url: &str) -> String {
    let url = url.split('#').next().unwrap_or("");
    let bare = url.split('?').next().unwrap_or("");
    if media_extension(bare).is_some() {
        bare.to_string()
    } else {
        url.to_string()
    }
}

pub const VIDEO_EXT: [&str; 7] = ["mp4", "webm", "mov", "m4v", "mkv", "avi", "m3u8"];
pub const IMAGE_EXT: [&str; 7] = ["jpg", "jpeg", "png", "webp", "gif", "avif", "jfif"];

/// What a name says about its file: "photo", "video", or "gif".
pub fn kind_of(name: &str) -> &'static str {
    match media_extension(name.split(['?', '#']).next().unwrap_or("")).as_deref() {
        Some("gif") => "gif",
        Some(ext) if VIDEO_EXT.contains(&ext) => "video",
        Some(_) => "photo",
        None => "",
    }
}

/// The media extension of a path or address without a query.
pub fn media_extension(path: &str) -> Option<String> {
    let last = path.rsplit('/').next()?;
    let ext = last.rsplit_once('.')?.1.to_ascii_lowercase();
    (VIDEO_EXT.contains(&ext.as_str()) || IMAGE_EXT.contains(&ext.as_str())).then_some(ext)
}

/// Delete a staged file, and only a staged file: the path must be inside
/// `root` after links are resolved.
pub fn delete_inside(root: &Path, file: &Path) -> Result<()> {
    let real = match file.canonicalize() {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("find {}", file.display())),
    };
    let root = root.canonicalize()?;
    anyhow::ensure!(
        real.starts_with(&root) && real != root,
        "{} is outside {}",
        real.display(),
        root.display()
    );
    std::fs::remove_file(&real).with_context(|| format!("delete {}", real.display()))?;
    if let Some(parent) = real.parent().filter(|p| *p != root) {
        let _ = std::fs::remove_dir(parent); // only when it is empty
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_drop_signatures_but_keep_page_queries() {
        assert_eq!(address_key("https://a/b.jpg?sig=1#x"), "https://a/b.jpg");
        assert_eq!(
            address_key("https://a/i.php?id=5#x"),
            "https://a/i.php?id=5"
        );
    }

    #[test]
    fn a_gallery_page_does_not_identify_its_pictures() {
        let mut item = Item {
            url: "https://a/1.jpg".into(),
            page: "https://a/gallery".into(),
            ..Item::default()
        };
        assert_eq!(item_keys(&item), ["https://a/1.jpg"]);
        item.alone = true;
        assert_eq!(item_keys(&item).len(), 2);
    }

    #[test]
    fn deleting_refuses_a_link_that_leads_outside() {
        let root = std::env::temp_dir().join(format!("relay-del-{}", std::process::id()));
        let inside = root.join("in");
        std::fs::create_dir_all(&inside).unwrap();
        let outside = root.join("keep.txt");
        std::fs::write(&outside, "x").unwrap();
        std::os::unix::fs::symlink(&outside, inside.join("link")).unwrap();
        assert!(delete_inside(&inside, &inside.join("link")).is_err());
        assert!(outside.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
