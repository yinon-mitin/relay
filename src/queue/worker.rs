//! The one process that downloads and sends. It ends when nothing is left to
//! do and is started again by the next request.
use super::history::{self, Known, Sent};
use super::store::{self, Item, ItemStatus, Job, JobStatus, StagedFile, Store, TRAY, Via};
use super::{fetch, resolve};
use crate::caption::Caption;
use crate::files;
use crate::media::{self, Ready};
use crate::stop::{self, Stop};
use crate::telegram::line::{Line, Place};
use crate::telegram::outbox::{NotSetUp, Outbox};
use crate::telegram::send::{Event, Outcome};
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

const DOWNLOADS: usize = 4;
/// Batches on their way: the next one uploads while this one is published.
const SENDS: usize = 2;
/// More than one, so a long listing does not hold up a single post.
const RESOLVES: usize = 3;
const PREVIEWS: usize = 4;
/// Of a long list, only what the window shows first gets previews.
const PREVIEWED: usize = 60;
const ALBUM: usize = 10;
const GIB: u64 = 1 << 30;

pub fn limit(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn free_space(dir: &Path) -> u64 {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return u64::MAX;
    };
    let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut info) } != 0 {
        return u64::MAX; // unknown: the write itself will tell
    }
    #[allow(clippy::unnecessary_cast)] // the field types differ between CPUs
    let bytes = info.f_bavail as u64 * info.f_frsize as u64;
    bytes
}

/// Start the worker unless one is running; that one sees the new work itself.
pub fn spawn() {
    use std::os::unix::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if std::env::var_os("RELAY_NO_WORKER").is_some() {
        return;
    }
    let _ = std::process::Command::new(exe)
        .arg("run")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn();
}

pub async fn run() -> Result<()> {
    loop {
        let Some(held) = files::lock("worker.lock", false)? else {
            return Ok(());
        };
        recover()?;
        work().await?;
        sweep(); // only now: a download that has just begun has an empty folder
        if let Err(e) = history::tidy() {
            eprintln!("relay: tidy the history: {e:#}");
        }
        drop(held);
        // A request that arrived while the lock was still held started no
        // worker of its own, so look once more.
        if next(&store::load()?, &Busy::default()).is_none() {
            return Ok(());
        }
    }
}

/// Put right what a killed worker left behind.
fn recover() -> Result<()> {
    store::update(|s| {
        for job in &mut s.jobs {
            job.wait_until = 0;
            for item in &mut job.items {
                match item.status {
                    ItemStatus::Downloading => item.status = ItemStatus::Waiting,
                    ItemStatus::Sending if item.publishing => {
                        item.status = ItemStatus::Unsure;
                        item.error = "Interrupted while publishing. Check the channel".into();
                    }
                    ItemStatus::Sending => item.status = ItemStatus::Ready,
                    _ => {}
                }
            }
        }
        Ok(())
    })
}

#[derive(Default)]
struct Busy {
    resolving: HashSet<String>,
    sending: usize,
    downloads: usize,
    previews: HashSet<(String, String)>,
}

enum Step {
    Resolve(Box<Job>),
    Download(String, Box<Item>),
    Preview(String, Box<Item>),
    Send(String, Vec<Item>),
    /// Nothing can move until space is freed.
    NoSpace(Vec<String>),
}

fn staged_bytes(store: &Store) -> u64 {
    store
        .jobs
        .iter()
        .flat_map(|j| &j.items)
        .filter(|i| i.via != Via::Local)
        .flat_map(|i| &i.files)
        .filter(|f| !f.sent)
        .map(|f| f.bytes)
        .sum()
}

fn next(store: &Store, busy: &Busy) -> Option<Step> {
    if busy.resolving.len() < RESOLVES
        && let Some(job) = store
            .jobs
            .iter()
            .find(|j| j.status == JobStatus::Resolving && !busy.resolving.contains(&j.id))
    {
        return Some(Step::Resolve(Box::new(job.clone())));
    }
    if busy.previews.len() < PREVIEWS {
        for job in &store.jobs {
            if !matches!(job.status, JobStatus::Active | JobStatus::Confirm) {
                continue;
            }
            let bare = |i: &&Item| {
                matches!(i.status, ItemStatus::Waiting | ItemStatus::Duplicate)
                    && i.thumb.is_empty()
                    && !i.preview.is_empty()
                    && !busy.previews.contains(&(job.id.clone(), i.id.clone()))
            };
            if let Some(item) = job.items.iter().take(PREVIEWED).find(bare) {
                return Some(Step::Preview(job.id.clone(), Box::new(item.clone())));
            }
        }
    }
    let base = store::staging().ok()?;
    let _ = std::fs::create_dir_all(&base); // a missing folder has no known space
    let free = free_space(&base) >= limit("RELAY_FREE_MIN", 3 * GIB);
    let staged = staged_bytes(store) < limit("RELAY_STAGE_MAX", 10 * GIB);
    let active = || store.jobs.iter().filter(|j| j.status == JobStatus::Active);
    let mut blocked = Vec::new();

    if busy.downloads < DOWNLOADS {
        for job in active() {
            // The user's own files take no space.
            let waiting = |i: &&Item| i.status == ItemStatus::Waiting;
            let own = |i: &&Item| waiting(i) && i.via == Via::Local;
            if let Some(item) = job.items.iter().find(own) {
                return Some(Step::Download(job.id.clone(), Box::new(item.clone())));
            }
            let Some(item) = job.items.iter().find(waiting) else {
                continue;
            };
            if free && staged {
                return Some(Step::Download(job.id.clone(), Box::new(item.clone())));
            }
            blocked.push(job.id.clone());
        }
    }
    if busy.sending < SENDS {
        for job in active().filter(|j| j.id != TRAY) {
            if let Some(batch) = batch(job, blocked.contains(&job.id)) {
                return Some(Step::Send(job.id.clone(), batch));
            }
        }
    }
    let idle = busy.sending == 0 && busy.downloads == 0;
    (idle && !blocked.is_empty()).then_some(Step::NoSpace(blocked))
}

/// What goes out next: one post of a composed job, else up to ten files.
fn batch(job: &Job, blocked: bool) -> Option<Vec<Item>> {
    // What is still on its way here holds up everything behind it: the posts
    // keep the order of the list.
    let coming = |i: &Item| {
        i.status == ItemStatus::Downloading || (i.status == ItemStatus::Waiting && !blocked)
    };
    let mut ready = Vec::new();
    for first in &job.items {
        if coming(first) {
            break;
        }
        if first.status == ItemStatus::Ready {
            ready.push(first);
        }
    }
    if job.composed {
        // An album goes out whole. One of its files may be fetched again.
        for first in ready {
            let mine = |i: &&Item| {
                i.id == first.id
                    || (i.album == first.album
                        && !i.album.is_empty()
                        && i.status != ItemStatus::Sent)
            };
            let post: Vec<Item> = job.items.iter().filter(mine).cloned().collect();
            if post.iter().all(|i| i.status == ItemStatus::Ready) {
                return Some(post);
            }
            if post.iter().any(coming) {
                return None;
            }
        }
        return None;
    }
    let more = job.items.iter().any(coming);
    let files: usize = ready.iter().map(|i| i.files.len()).sum();
    if ready.is_empty() || (more && files < ALBUM) {
        return None;
    }
    let mut count = 0;
    let fits = |i: &&Item| {
        count += i.files.len();
        count <= ALBUM || count == i.files.len()
    };
    Some(ready.into_iter().take_while(fits).cloned().collect())
}

enum Finished {
    Resolve(String),
    Preview(String, String),
    Send,
    Download,
}

async fn work() -> Result<()> {
    finish_jobs()?; // a paused job may have ended while its last files were sent
    let mut busy = Busy::default();
    let outbox = Arc::new(Outbox::default());
    let mut line = Line::default();
    let mut tasks: JoinSet<Finished> = JoinSet::new();
    loop {
        while let Some(step) = next(&store::load()?, &busy) {
            match step {
                Step::Resolve(job) => {
                    busy.resolving.insert(job.id.clone());
                    let id = job.id.clone();
                    tasks.spawn(async move {
                        resolve_job(*job).await;
                        Finished::Resolve(id)
                    });
                    // The job stays "resolving" until the task ends.
                }
                Step::Download(job, item) => {
                    set_status(
                        &job,
                        std::slice::from_ref(&item.id),
                        ItemStatus::Downloading,
                    )?;
                    busy.downloads += 1;
                    tasks.spawn(async move {
                        download_item(&job, &item).await;
                        Finished::Download
                    });
                }
                Step::Preview(job, item) => {
                    busy.previews.insert((job.clone(), item.id.clone()));
                    tasks.spawn(async move {
                        preview_item(&job, &item).await;
                        Finished::Preview(job, item.id)
                    });
                }
                Step::Send(job, items) => {
                    let outbox = Arc::clone(&outbox);
                    let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
                    set_status(&job, &ids, ItemStatus::Sending)?;
                    busy.sending += 1;
                    let place = line.join();
                    tasks.spawn(async move {
                        send_items(&outbox, &job, items, place).await;
                        Finished::Send
                    });
                }
                Step::NoSpace(jobs) => store::update(|s| {
                    let why = "Not enough disk space. Free some, then resume";
                    for id in &jobs {
                        let job = s.job_mut(id)?;
                        if id != TRAY {
                            job.status = JobStatus::Paused;
                            job.error = why.into();
                            continue;
                        }
                        for item in &mut job.items {
                            if item.status == ItemStatus::Waiting {
                                item.status = ItemStatus::Error;
                                item.error = why.into();
                            }
                        }
                    }
                    Ok(())
                })?,
            }
        }
        if tasks.is_empty() {
            return Ok(());
        }
        // New requests are noticed within a second while something runs.
        match tokio::time::timeout(Duration::from_secs(1), tasks.join_next()).await {
            Err(_) => {}
            Ok(Some(done)) => {
                match done? {
                    Finished::Resolve(id) => {
                        busy.resolving.remove(&id);
                    }
                    Finished::Preview(job, item) => {
                        busy.previews.remove(&(job, item));
                        continue;
                    }
                    Finished::Send => busy.sending -= 1,
                    Finished::Download => busy.downloads -= 1,
                }
                finish_jobs()?;
            }
            Ok(None) => {}
        }
    }
}

fn set_status(job: &str, items: &[String], status: ItemStatus) -> Result<()> {
    store::update(|s| {
        for id in items {
            let item = s.item_mut(job, id)?;
            item.status = status;
            item.bytes = 0;
            item.error.clear();
            item.publishing = false;
        }
        Ok(())
    })
}

/// Resolves when the user stops, pauses, or removes the work.
async fn halted(job: &str, item: Option<&str>, running: JobStatus) {
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let Ok(s) = store::load() else { continue };
        let Some(j) = s.jobs.iter().find(|j| j.id == job) else {
            return;
        };
        let there = item.is_none_or(|id| j.items.iter().any(|i| i.id == id));
        if j.status != running || !there {
            return;
        }
    }
}

async fn resolve_job(job: Job) {
    let found = tokio::select! {
        found = resolve::resolve(&job) => found,
        () = halted(&job.id, None, JobStatus::Resolving) => return,
    };
    let result = store::update(|s| {
        let config = s.config.clone();
        let j = s.job_mut(&job.id)?;
        if j.status != JobStatus::Resolving {
            return Ok(());
        }
        match found {
            Err(e) => {
                j.status = JobStatus::Error;
                j.error = format!("{e:#}");
            }
            Ok(found) => {
                if !found.title.is_empty() {
                    j.title = found.title;
                }
                super::settle_items(j, found.items);
                if !found.broken.is_empty() {
                    j.status = JobStatus::Confirm;
                    j.question = "partial".into();
                    j.error = found.broken;
                }
                // The channel may have been changed while the page was read.
                super::follow_channel(j, &config);
                super::collect_if_ready(s, &job.id)?;
            }
        }
        Ok(())
    });
    if let Err(e) = result {
        eprintln!("relay: {}: {e:#}", job.id);
    }
    announce(&job.id);
}

/// Tell the user about a question or a failure that needs the window.
fn announce(job: &str) {
    let Ok(s) = store::load() else { return };
    let Some(j) = s.jobs.iter().find(|j| j.id == job) else {
        return;
    };
    let title = if j.title.is_empty() {
        &j.source
    } else {
        &j.title
    };
    match j.status {
        JobStatus::Confirm if j.question == "repeat" => {
            super::notify("Sent before. Send again?", title)
        }
        JobStatus::Confirm if j.question == "partial" => {
            super::notify("The list is incomplete", title)
        }
        JobStatus::Confirm => super::notify(
            &format!("Found {}, new {}", j.found, j.found - j.known),
            title,
        ),
        JobStatus::Error => {
            super::notify("Relay needs attention", &format!("{title}\n{}", j.error))
        }
        _ => {}
    }
}

async fn preview_item(job: &str, item: &Item) {
    let thumb = fetch::preview(item, &format!("{job}-{}", item.id)).await;
    let _ = store::update(|s| {
        let it = s.item_mut(job, &item.id)?;
        it.preview.clear();
        if it.thumb.is_empty() {
            it.thumb = thumb;
        }
        Ok(())
    });
}

async fn download_item(job: &str, item: &Item) {
    let Ok(dir) = store::staging().map(|d| d.join(job).join(&item.id)) else {
        return;
    };
    let result = tokio::select! {
        r = download_into(job, item, &dir) => r,
        () = halted(job, Some(&item.id), JobStatus::Active) => {
            let _ = std::fs::remove_dir_all(&dir);
            let _ = store::update(|s| {
                let item = s.item_mut(job, &item.id)?;
                item.status = ItemStatus::Waiting;
                item.bytes = 0;
                Ok(())
            });
            return;
        }
    };
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&dir);
        let _ = store::update(|s| {
            let item = s.item_mut(job, &item.id)?;
            item.status = ItemStatus::Error;
            item.error = format!("{e:#}");
            Ok(())
        });
    }
}

async fn download_into(job: &str, item: &Item, dir: &Path) -> Result<()> {
    let paths = if item.via == Via::Local {
        item.files.iter().map(|f| f.path.clone()).collect()
    } else {
        fetch::fetch(job, item, dir).await?
    };
    let mut files = Vec::new();
    for path in paths {
        files.push(StagedFile {
            bytes: std::fs::metadata(&path)
                .with_context(|| format!("open {}", path.display()))?
                .len(),
            sha256: crate::util::sha256(&path).await?,
            path,
            ..StagedFile::default()
        });
    }
    let first = files
        .first()
        .context("Nothing was downloaded")?
        .path
        .clone();
    let id = format!("{job}-{}", item.id);
    let (thumb, looks) = tokio::join!(fetch::thumbnail(&first, &id), media::look(&first));

    let repeated = store::update(|s| {
        let j = s.job_mut(job)?;
        if j.status == JobStatus::Stopped {
            // Stopped at the very end of the download.
            let _ = std::fs::remove_dir_all(dir);
            let it = s.item_mut(job, &item.id)?;
            it.status = ItemStatus::Waiting;
            it.bytes = 0;
            return Ok(false);
        }
        let known = Known::load(&j.channel);
        // The tray only collects; what was sent before is marked in the window.
        let repeated = job != TRAY && !j.force && files.iter().all(|f| known.has_sum(&f.sha256));
        let single = j.items.len() == 1;
        if repeated && single {
            j.status = JobStatus::Confirm;
            j.question = "repeat".into();
            j.known = 1;
        }
        let Some(it) = j.items.iter_mut().find(|i| i.id == item.id) else {
            // Taken off the list at the very end of the download.
            let _ = std::fs::remove_dir_all(dir);
            return Ok(false);
        };
        if !thumb.is_empty() {
            it.thumb = thumb;
        }
        (it.width, it.height, it.duration) = looks;
        if item_is_photo(&first) {
            it.duration = 0.0; // ffprobe gives a picture the length of a frame
        }
        it.total = files.iter().map(|f| f.bytes).sum();
        it.bytes = it.total;
        if let Some(name) = first.file_name() {
            it.name = name.to_string_lossy().into_owned();
        }
        if repeated && !single {
            std::fs::remove_dir_all(dir)?;
            it.status = ItemStatus::Duplicate;
        } else {
            it.status = ItemStatus::Ready;
            it.files = files;
        }
        Ok(repeated)
    })?;
    if repeated {
        announce(job);
    }
    Ok(())
}

fn item_is_photo(path: &Path) -> bool {
    store::kind_of(&path.to_string_lossy()) == "photo"
}

fn finish_jobs() -> Result<()> {
    let ended = store::update(|s| {
        let mut ended = Vec::new();
        for job in &mut s.jobs {
            // A stop or a pause may come when the last file is already out.
            if !matches!(
                job.status,
                JobStatus::Active | JobStatus::Paused | JobStatus::Stopped
            ) || job.id == TRAY
                || job.items.is_empty()
                || !job.items.iter().all(|i| i.status.finished())
            {
                continue;
            }
            let bad = job
                .items
                .iter()
                .filter(|i| matches!(i.status, ItemStatus::Error | ItemStatus::Unsure))
                .count();
            job.status = if bad > 0 {
                JobStatus::Error
            } else {
                JobStatus::Done
            };
            job.error = match (bad, job.items.len()) {
                (0, _) => String::new(),
                (_, 1) => job.items[0].error.clone(),
                (n, all) => format!("{n} of {all} need attention"),
            };
            ended.push(job.clone());
        }
        // Finished sends live on in the history; keep only the recent rows.
        let mut spare = s
            .jobs
            .iter()
            .filter(|j| j.status == JobStatus::Done)
            .count()
            .saturating_sub(20);
        s.jobs.retain(|j| {
            let drop = spare > 0 && j.status == JobStatus::Done;
            spare -= usize::from(drop);
            !drop
        });
        Ok(ended)
    })?;
    for job in ended {
        if job.status == JobStatus::Error {
            announce(&job.id);
        } else if job.items.iter().any(|i| i.status == ItemStatus::Sent) {
            let sent = job.items.iter().filter(|i| i.status == ItemStatus::Sent);
            let what = match job.items.as_slice() {
                [one] => one.name.clone(),
                _ => format!("{} ({})", job.title, sent.count()),
            };
            let head = match job.channel_title.as_str() {
                "" => "In the channel".to_string(),
                title => format!("In {}", crate::util::one_line(title)),
            };
            super::notify(&head, &what);
        }
    }
    Ok(())
}

/// Folders of finished downloads. Only empty ones can be removed this way.
fn sweep() {
    let jobs = store::staging().and_then(|d| Ok(std::fs::read_dir(d)?));
    for job in jobs.into_iter().flatten().flatten() {
        let items = std::fs::read_dir(job.path());
        for item in items.into_iter().flatten().flatten() {
            let _ = std::fs::remove_dir(item.path());
        }
        let _ = std::fs::remove_dir(job.path());
    }
}

/// The end of a batch: every item that is still "sending" gets its status.
async fn send_items(outbox: &Outbox, job: &str, items: Vec<Item>, mut place: Place) {
    let Ok(root) = store::staging() else { return };
    // Converted copies go here and not to /tmp, which is memory.
    let scratch = root.join(format!("{job}.{}.sending", items[0].id));
    let (switch, stop) = stop::switch();
    let watched = job.to_string();
    let watch = tokio::spawn(async move {
        halted(&watched, None, JobStatus::Active).await;
        switch.stop();
        std::future::pending::<()>().await // the switch must outlive the work
    });
    let result = post_all(outbox, job, &items, &scratch, &stop, &mut place).await;
    watch.abort();
    let _ = std::fs::remove_dir_all(&scratch);
    let gone = store::update(|s| {
        let setup = result.as_ref().err().is_some_and(|e| e.is::<NotSetUp>());
        let why = result.as_ref().err().map(|e| format!("{e:#}"));
        let j = s.job_mut(job)?;
        j.wait_until = 0;
        if setup {
            j.status = JobStatus::Paused;
            j.error = why.clone().unwrap_or_default();
        }
        for item in j.items.iter_mut() {
            // Others may be on their way in a batch of their own.
            if item.status != ItemStatus::Sending || !items.iter().any(|i| i.id == item.id) {
                continue;
            }
            if item.files.iter().all(|f| f.sent) {
                item.status = ItemStatus::Sent;
                item.publishing = false;
            } else if let Some(why) = why.as_ref().filter(|_| !setup) {
                item.status = ItemStatus::Error;
                item.error = why.clone();
            } else {
                // Stopped before its turn.
                item.status = ItemStatus::Ready;
                item.publishing = false;
                item.total = item.files.iter().map(|f| f.bytes).sum();
                item.bytes = item.total;
            }
        }
        let on_the_way = j.items.iter().any(|i| i.status == ItemStatus::Sending);
        Ok(if j.status == JobStatus::Stopped && !on_the_way {
            super::end_stopped(s, job)
        } else {
            Vec::new()
        })
    });
    if let Err(e) = gone.and_then(|gone| super::delete_staged(&gone)) {
        eprintln!("relay: {job}: {e:#}");
    }
}

/// Give items a status, but only those that are still being sent.
fn settle(job: &str, items: &[&Item], status: ItemStatus, why: &str) -> Result<()> {
    store::update(|s| {
        for item in items {
            let it = s.item_mut(job, &item.id)?;
            if it.status == ItemStatus::Sending {
                it.status = status;
                it.error = why.to_string();
                it.publishing = false;
            }
        }
        Ok(())
    })
}

/// Prepare the files, upload them, and publish. An error means that nothing
/// more of this batch can go out; troubles of single posts are only recorded.
async fn post_all(
    outbox: &Outbox,
    job: &str,
    items: &[Item],
    scratch: &Path,
    stop: &Stop,
    place: &mut Place,
) -> Result<()> {
    let s = store::update(|s| {
        let config = s.config.clone();
        let j = s.job_mut(job)?;
        if j.channel.is_empty() {
            j.channel = config.channel;
            j.channel_title = config.channel_title;
        }
        Ok(s.clone())
    })?;
    let j = s.job(job)?;
    if j.channel.is_empty() {
        return Err(NotSetUp("Choose a channel first").into());
    }
    let Some(open) = stop.or(outbox.open(&j.channel)).await else {
        return Ok(());
    };
    let desk = open?;

    // Each file remembers whose it is.
    let mut ready: Vec<Ready> = Vec::new();
    let mut files: Vec<(&Item, &StagedFile)> = Vec::new();
    for item in items {
        files.extend(item.files.iter().filter(|f| !f.sent).map(|f| (item, f)));
    }
    let owner = |file: &Path| files.iter().find(|(_, f)| f.path == file).copied();
    let mut broken: Option<(String, String)> = None;
    for (n, (item, file)) in files.iter().enumerate() {
        let dir = scratch.join(n.to_string());
        std::fs::create_dir_all(&dir)?;
        let Some(_bench) = stop.or(outbox.bench.lock()).await else {
            return Ok(());
        };
        match stop
            .or(media::prepare(
                &file.path,
                &dir,
                desk.limit(),
                s.config.photo_files,
            ))
            .await
        {
            None => return Ok(()),
            Some(Ok(one)) => ready.push(one),
            Some(Err(e)) => {
                let why = format!("{e:#}");
                settle(job, &[item], ItemStatus::Error, &why)?;
                broken.get_or_insert((item.name.clone(), why));
            }
        }
    }
    if let Some((name, why)) = broken.filter(|_| j.composed) {
        // The user made this album; a part of it is not what they asked for.
        let all: Vec<&Item> = items.iter().collect();
        return settle(job, &all, ItemStatus::Error, &format!("{name}: {why}"));
    }
    // Half of an item must not go out when its other half is broken.
    let bad = |i: &Item| {
        i.files
            .iter()
            .any(|f| !f.sent && !ready.iter().any(|r| r.source == f.path))
    };
    let skip: HashSet<String> = items
        .iter()
        .filter(|i| bad(i))
        .map(|i| i.id.clone())
        .collect();
    ready.retain(|r| owner(&r.source).is_some_and(|(i, _)| !skip.contains(&i.id)));

    let groups = media::groups(ready, ALBUM);
    let places = place.split(groups.len());
    let (files, desk, s) = (&files, &desk, &s);
    let posts = groups
        .into_iter()
        .zip(places)
        .map(|(group, mut place)| async move {
            let owner = |file: &Path| files.iter().find(|(_, f)| f.path == file).copied();
            let whose: Vec<(&Item, &StagedFile)> =
                group.iter().filter_map(|r| owner(&r.source)).collect();
            let them: Vec<&Item> = whose.iter().map(|(i, _)| *i).collect();
            let caption = caption(s, j, &group, &them);
            let last = Mutex::new(Instant::now() - Duration::from_secs(1));
            let on = |event: Event| report(job, &them, event, &last);
            match desk.send(&group, &caption, stop, &mut place, on).await {
                Outcome::Sent(links) => sent(j, &whose, &links)?,
                Outcome::Failed(e) => settle(job, &them, ItemStatus::Error, &e)?,
                Outcome::Unsure(e) => settle(job, &them, ItemStatus::Unsure, &e)?,
                Outcome::Stopped => {}
            }
            Ok::<_, anyhow::Error>(()) // only now the next one may publish
        });
    futures_util::future::try_join_all(posts).await?;
    Ok(())
}

/// The user's words, then where the files are from.
fn caption(s: &Store, job: &Job, group: &[Ready], items: &[&Item]) -> Caption {
    let own = items
        .iter()
        .map(|i| i.caption.as_str())
        .find(|c| !c.is_empty());
    let mut caption = Caption::from(own.unwrap_or(""));
    if s.config.caption_source {
        let page = |i: &&Item| match i.page.as_str() {
            "" => job.source.clone(),
            page => page.to_string(),
        };
        let pages: Vec<String> = items.iter().map(page).collect();
        let kinds = group.iter().map(|r| r.kind);
        let files: Vec<_> = kinds.zip(pages.iter().map(String::as_str)).collect();
        caption.sources(&files, &crate::util::language());
    }
    caption
}

fn report(job: &str, items: &[&Item], event: Event, last: &Mutex<Instant>) {
    if let Event::Progress { sent, total, .. } = event {
        let mut last = last.lock().expect("no panic inside");
        if sent < total && last.elapsed() < Duration::from_millis(400) {
            return;
        }
        *last = Instant::now();
    }
    let done = store::update(|s| match event {
        Event::Progress { file, sent, total } => {
            let item = s.item_mut(job, &items[file].id)?;
            (item.bytes, item.total) = (sent, total);
            Ok(())
        }
        Event::Publishing => {
            for item in items {
                s.item_mut(job, &item.id)?.publishing = true;
            }
            Ok(())
        }
        Event::Wait(seconds) => {
            s.job_mut(job)?.wait_until = crate::util::now() + seconds;
            Ok(())
        }
    });
    if let Err(e) = done {
        eprintln!("relay: {job}: {e:#}");
    }
}

/// The order matters: history first, then the original from the web goes.
fn sent(job: &Job, whose: &[(&Item, &StagedFile)], links: &[String]) -> Result<()> {
    let post = crate::util::new_id();
    let link = |n: usize| links.get(n).or(links.first()).cloned().unwrap_or_default();
    for (n, (item, file)) in whose.iter().enumerate() {
        history::record_sent(&Sent::of(job, item, file, &post, &link(n)))?;
    }
    store::update(|s| {
        for (n, (item, file)) in whose.iter().enumerate() {
            let it = s.item_mut(&job.id, &item.id)?;
            it.link = link(n);
            it.publishing = false;
            for f in it.files.iter_mut().filter(|f| f.path == file.path) {
                f.sent = true;
                f.link = link(n);
            }
            if it.files.iter().all(|f| f.sent) {
                it.status = ItemStatus::Sent;
            }
        }
        Ok(())
    })?;
    super::delete_staged(whose.iter().map(|(_, f)| &f.path))
}
