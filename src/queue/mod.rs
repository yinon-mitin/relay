//! The queue: what comes in from the web and the computer, and what the user
//! does with it. The worker does the rest.
mod fetch;
mod history;
mod resolve;
pub mod store;
mod worker;

use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use history::Known;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::PathBuf;
use store::{Item, ItemStatus, Job, JobStatus, StagedFile, TRAY, Via};

#[derive(Subcommand)]
pub enum Action {
    /// Take what is behind a page address (`-` reads it from stdin).
    Add {
        url: String,
        /// Into the tray, whatever the setting says.
        #[arg(long)]
        collect: bool,
        /// To the channel, whatever the setting says.
        #[arg(long, conflicts_with = "collect")]
        now: bool,
    },
    /// Put files from the computer into the tray. They are never deleted.
    Put {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Make albums of them, ten files in each.
        #[arg(long)]
        album: bool,
    },
    /// Print the queue as JSON.
    List,
    /// Agree to a question. With items, only to those.
    Confirm { job: String, items: Vec<String> },
    /// Move a job's files, or some of them, into the tray.
    Collect { job: String, items: Vec<String> },
    /// Pause one job, or all of them.
    Pause { job: Option<String> },
    /// Go on with one job, or with all that are paused.
    Resume { job: Option<String> },
    /// End a job. What was picked in the tray returns there.
    Stop { job: String },
    /// Try failed items again. One item, or all that failed. An item whose
    /// outcome is unknown is repeated only when it is named.
    Retry { job: String, item: Option<String> },
    /// The post with an unknown outcome is in the channel: record it as sent
    /// and delete the original from the web.
    Settle { job: String, item: String },
    /// Take a job off the list, with the files that were downloaded for it.
    Remove { job: String },
    /// Work with collected files.
    Tray {
        #[command(subcommand)]
        action: TrayAction,
    },
    /// Clear the history of what was sent.
    History {
        #[command(subcommand)]
        action: HistoryAction,
    },
    /// Show or change the settings.
    Config {
        /// Put the source link under each post: on or off.
        #[arg(long, value_parser = ["on", "off"])]
        caption_source: Option<String>,
        /// Send photos that Telegram would reduce as files: on or off.
        #[arg(long, value_parser = ["on", "off"])]
        photo_files: Option<String>,
        /// Collect pages from the browser in the tray: on or off.
        #[arg(long, value_parser = ["on", "off"])]
        collect: Option<String>,
        /// The channel to send to, by its ID.
        #[arg(long, allow_hyphen_values = true)]
        channel: Option<String>,
        /// Tiles in a row of the window.
        #[arg(long, value_parser = clap::value_parser!(u8).range(2..=12))]
        columns: Option<u8>,
        /// Days a record stays in the history; 0 keeps it for good.
        #[arg(long)]
        keep_days: Option<u32>,
    },
    /// Work through the queue until nothing is left to do.
    Run,
}

#[derive(Subcommand)]
pub enum HistoryAction {
    /// Remove the posts named on stdin, one in a line, as the window names them.
    Forget,
    /// Remove all records. Relay still knows what was sent.
    Clear {
        /// Forget also what was sent: nothing counts as a repeat afterwards.
        #[arg(long)]
        everything: bool,
    },
    /// Remove what is older than the history is kept, and unused previews.
    Tidy,
}

#[derive(Subcommand)]
pub enum TrayAction {
    /// Send items to the channel in this order; without items, all of them.
    Send { items: Vec<String> },
    /// Make one post of 2 to 10 items, in this order.
    Album { items: Vec<String> },
    /// Take the albums of these items apart.
    Split {
        #[arg(required = true)]
        items: Vec<String>,
    },
    /// Set the text under a post, read from stdin.
    Caption { item: String },
    /// Save files in Downloads and take them out of the tray.
    Save {
        #[arg(required = true)]
        items: Vec<String>,
    },
    /// Take items out. Downloaded files are deleted, the user's own are not.
    Drop {
        #[arg(required = true)]
        items: Vec<String>,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Post {
    Address(String),
    Seen {
        url: String,
        #[serde(default)]
        preview: String,
    },
}

/// What the browser sends.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Request {
    pub page: String,
    pub title: String,
    /// Media seen on the page, best first.
    pub media: Vec<String>,
    /// Exactly `media`, no search on the page.
    pub exact: bool,
    /// Posts collected from a listing.
    pub posts: Vec<Post>,
    /// Into the tray or not; the setting decides when it is absent.
    pub collect: Option<bool>,
}

fn is_web(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
        && !url.contains(char::is_whitespace)
}

/// Queue a request and wake the worker. Returns the job id.
pub fn accept(mut request: Request) -> Result<String> {
    request.media.retain(|u| is_web(u));
    let page = request.page.trim();
    let source = page.split('#').next().unwrap_or("").to_string();
    ensure!(is_web(&source), "Only web pages can be added");
    ensure!(
        !request.exact || !request.media.is_empty(),
        "There is no media at this address"
    );
    let mut seen = std::collections::HashSet::new();
    let mut posts = Vec::new();
    for post in request.posts {
        let (url, preview) = match post {
            Post::Address(url) => (url, String::new()),
            Post::Seen { url, preview } => (url, preview),
        };
        if is_web(&url) && seen.insert(store::address_key(&url)) {
            posts.push(Item {
                page: url.clone(),
                via: Via::Page,
                name: url.clone(),
                preview: if is_web(&preview) {
                    preview
                } else {
                    String::new()
                },
                url,
                ..Item::default()
            });
        }
    }
    let id = store::update(|s| {
        let collect = request.collect.unwrap_or(s.config.collect);
        // The key pressed twice is one request.
        if let Some(job) = s.jobs.iter().find(|j| {
            j.source == source
                && j.collect == collect
                && j.exact == request.exact
                && (!j.exact || j.media == request.media)
                // One page of a list and the whole list have the same address.
                && posts.iter().all(|p| j.items.iter().any(|i| i.url == p.url))
                && matches!(
                    j.status,
                    JobStatus::Resolving | JobStatus::Active | JobStatus::Confirm
                )
        }) {
            return Ok(job.id.clone());
        }
        let mut job = Job {
            id: crate::util::new_id(),
            source,
            title: crate::util::cut(&crate::util::one_line(&request.title), 200).to_string(),
            created: crate::util::now(),
            collect,
            channel: s.config.channel.clone(),
            channel_title: s.config.channel_title.clone(),
            media: request.media,
            exact: request.exact,
            ..Job::default()
        };
        if !posts.is_empty() {
            settle_items(&mut job, posts);
        }
        let id = job.id.clone();
        s.jobs.insert(0, job);
        collect_if_ready(s, &id)?;
        Ok(id)
    })?;
    worker::spawn();
    Ok(id)
}

/// Give a job its items and decide whether to start or to ask first.
fn settle_items(job: &mut Job, mut items: Vec<Item>) {
    let single = items.len() == 1;
    let known = Known::load(&job.channel);
    for (n, item) in items.iter_mut().enumerate() {
        item.id = format!("{:04}", n + 1);
        // Not when the user picked one picture: the next one from the same
        // page is a different thing.
        item.alone = single && !job.exact;
        if known.has_item(item) {
            job.known += 1;
            if !single {
                item.status = ItemStatus::Duplicate;
            }
        }
    }
    job.found = items.len();
    job.items = items;
    job.question = match (single, job.known) {
        (true, 0) => "",
        (true, _) => "repeat",
        _ => "many",
    }
    .to_string();
    job.status = if job.question.is_empty() {
        JobStatus::Active
    } else {
        JobStatus::Confirm
    };
}

/// A job that still waits for the user's answer goes where the window says at
/// the moment of the answer. What was agreed to keeps its channel.
fn follow_channel(job: &mut Job, config: &store::Config) {
    if job.status != JobStatus::Confirm || job.channel == config.channel {
        return;
    }
    job.channel = config.channel.clone();
    job.channel_title = config.channel_title.clone();
    let known = Known::load(&job.channel);
    let single = job.items.len() == 1;
    job.known = 0;
    for item in &mut job.items {
        let same = |f: &StagedFile| known.has_sum(&f.sha256);
        let there = known.has_item(item) || (!item.files.is_empty() && item.files.iter().all(same));
        job.known += usize::from(there);
        match item.status {
            ItemStatus::Waiting if there && !single => item.status = ItemStatus::Duplicate,
            ItemStatus::Duplicate if !there => item.status = ItemStatus::Waiting,
            _ => {}
        }
    }
    if job.question != "partial" {
        let repeat = single && job.known > 0;
        job.question = if repeat { "repeat" } else { "many" }.to_string();
    }
}

/// A job for the tray ends there as soon as nothing is left to ask.
fn collect_if_ready(s: &mut store::Store, id: &str) -> Result<()> {
    let job = s.job(id)?;
    if job.collect && job.status == JobStatus::Active {
        move_to_tray(s, id, &[])?;
    }
    Ok(())
}

/// Move unfinished items of a job, or only the named ones, into the tray.
fn move_to_tray(s: &mut store::Store, id: &str, only: &[String]) -> Result<usize> {
    let job = s.job_mut(id)?;
    let (go, stay): (Vec<Item>, Vec<Item>) = job.items.drain(..).partition(|i| {
        (only.is_empty() || only.contains(&i.id))
            && matches!(
                i.status,
                ItemStatus::Waiting | ItemStatus::Ready | ItemStatus::Error
            )
            && !i.files.iter().any(|f| f.sent)
    });
    job.items = stay;
    let done = job.items.iter().all(|i| i.status == ItemStatus::Duplicate);
    let count = go.len();
    let go = go.into_iter().map(|mut item| {
        if item.status == ItemStatus::Error {
            item.status = if item.files.is_empty() {
                ItemStatus::Waiting
            } else {
                ItemStatus::Ready
            };
        }
        item
    });
    s.collect(go.collect());
    if done {
        s.jobs.retain(|j| j.id != id);
    }
    Ok(count)
}

pub fn notify(head: &str, body: &str) {
    let _ = std::process::Command::new("omarchy-notification-send")
        .args(["--app-name", "Relay", "-g", "󰒊", head])
        .arg(crate::util::one_line(body))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Delete what was downloaded for these items, and their pictures. The user's
/// own files are not in the staging folder and stay.
fn discard(items: &[Item]) -> Result<()> {
    let thumbs = store::thumbs_dir()?;
    for item in items {
        delete_staged(item.files.iter().map(|f| &f.path))?;
        let thumb = PathBuf::from(&item.thumb);
        if item.status != ItemStatus::Sent && thumb.starts_with(&thumbs) {
            store::delete_inside(&thumbs, &thumb)?;
        }
    }
    Ok(())
}

fn delete_staged<'a>(files: impl IntoIterator<Item = &'a PathBuf>) -> Result<()> {
    let root = store::staging()?;
    for path in files.into_iter().filter(|p| p.starts_with(&root)) {
        store::delete_inside(&root, path)?;
    }
    Ok(())
}

/// Every item of a post when one of them is named.
fn whole_posts(items: &[Item], named: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for id in named {
        let item = items.iter().find(|i| i.id == *id);
        let item = item.with_context(|| format!("There is no item {id}"))?;
        for i in items {
            let same = i.id == item.id || (!item.album.is_empty() && i.album == item.album);
            if same && !out.contains(&i.id) {
                out.push(i.id.clone());
            }
        }
    }
    Ok(out)
}

fn take(items: &mut Vec<Item>, ids: &[String]) -> Vec<Item> {
    ids.iter()
        .filter_map(|id| {
            let at = items.iter().position(|i| i.id == *id)?;
            Some(items.remove(at))
        })
        .collect()
}

/// Prints how many files were added and how many were not photos or videos.
fn put(paths: Vec<PathBuf>, album: bool) -> Result<()> {
    let (mut files, mut skipped) = (Vec::new(), 0);
    for path in paths {
        let path = path
            .canonicalize()
            .with_context(|| format!("open {}", path.display()))?;
        if path.is_dir() {
            // The files of a folder, not of the folders in it.
            let inside = std::fs::read_dir(&path)?.flatten().map(|e| e.path());
            let mut inside: Vec<_> = inside.filter(|p| p.is_file()).collect();
            inside.sort();
            files.append(&mut inside);
        } else {
            files.push(path);
        }
    }
    files.retain(|path| {
        let good = crate::media::is_media(path);
        skipped += usize::from(!good);
        good
    });
    ensure!(!files.is_empty(), "There are no photos or videos here");
    let mut items = Vec::new();
    for path in files {
        let bytes = path.metadata()?.len();
        items.push(Item {
            via: Via::Local,
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            total: bytes,
            files: vec![StagedFile {
                path,
                bytes,
                ..StagedFile::default()
            }],
            ..Item::default()
        });
    }
    store::update(|s| {
        // The same file twice in one post would confuse the answers about it.
        let mut have: std::collections::HashSet<PathBuf> = s
            .job(TRAY)
            .iter()
            .flat_map(|t| &t.items)
            .flat_map(|i| i.files.iter().map(|f| f.path.clone()))
            .collect();
        items.retain(|i| have.insert(i.files[0].path.clone()));
        let added = items.len();
        if album {
            let mut left = items
                .iter()
                .filter(|i| store::kind_of(&i.name) != "gif")
                .count();
            let (mut mark, mut used) = (String::new(), 0);
            for item in items
                .iter_mut()
                .filter(|i| store::kind_of(&i.name) != "gif")
            {
                if used % 10 == 0 {
                    // One file is no album.
                    mark = if left > 1 {
                        s.new_mark()
                    } else {
                        String::new()
                    };
                }
                item.album = mark.clone();
                used += 1;
                left -= 1;
            }
            // Items of one post stand side by side.
            items.sort_by_key(|i| store::kind_of(&i.name) == "gif");
        }
        s.collect(items);
        Ok(added)
    })
    .map(|added| {
        println!(
            "{}",
            serde_json::json!({"added": added, "skipped": skipped})
        )
    })
}

fn tray(action: TrayAction) -> Result<()> {
    let gone = store::update(|s| {
        let mark = s.new_mark();
        let config = s.config.clone();
        let tray = s.job_mut(TRAY).context("The tray is empty")?;
        let mut gone = Vec::new();
        match action {
            TrayAction::Send { items } => {
                ensure!(!config.channel.is_empty(), "Choose a channel first");
                let all = items.is_empty();
                let mut ids = if all {
                    tray.items.iter().map(|i| i.id.clone()).collect()
                } else {
                    whole_posts(&tray.items, &items)?
                };
                // What is still on its way stays, and its album with it.
                let late: Vec<String> = tray
                    .items
                    .iter()
                    .filter(|i| i.status != ItemStatus::Ready)
                    .map(|i| i.id.clone())
                    .collect();
                let late = whole_posts(&tray.items, &late)?;
                ids.retain(|id| !late.contains(id));
                ensure!(!ids.is_empty(), "Nothing here is ready to be sent");
                let mut picked = take(&mut tray.items, &ids);
                for (n, item) in picked.iter_mut().enumerate() {
                    item.id = format!("{:04}", n + 1);
                }
                let job = Job {
                    id: crate::util::new_id(),
                    created: crate::util::now(),
                    status: JobStatus::Active,
                    composed: true,
                    force: true,
                    channel: config.channel,
                    channel_title: config.channel_title,
                    found: picked.len(),
                    items: picked,
                    ..Job::default()
                };
                s.jobs.insert(0, job);
            }
            TrayAction::Album { items } => {
                let ids = whole_posts(&tray.items, &items)?;
                ensure!(
                    (2..=10).contains(&ids.len()),
                    "An album holds 2 to 10 files"
                );
                let named = |i: &&Item| ids.contains(&i.id);
                ensure!(
                    !tray.items.iter().filter(named).any(|i| i.kind() == "gif"),
                    "Telegram does not take GIFs into albums"
                );
                let at = tray.items.iter().position(|i| ids.contains(&i.id));
                let mut picked = take(&mut tray.items, &ids);
                // One post has one text.
                let text = picked.iter().map(|i| i.caption.as_str());
                let text = text
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                for (n, item) in picked.iter_mut().enumerate() {
                    item.album = mark.clone();
                    item.caption = if n == 0 { text.clone() } else { String::new() };
                }
                let at = at.unwrap_or(0).min(tray.items.len());
                tray.items.splice(at..at, picked);
            }
            TrayAction::Split { items } => {
                let ids = whole_posts(&tray.items, &items)?;
                for item in tray.items.iter_mut().filter(|i| ids.contains(&i.id)) {
                    item.album.clear();
                }
            }
            TrayAction::Caption { item } => {
                let mut text = String::new();
                std::io::stdin().take(16 << 10).read_to_string(&mut text)?;
                let ids = whole_posts(&tray.items, &[item])?;
                for item in tray.items.iter_mut().filter(|i| ids.contains(&i.id)) {
                    let first = item.id == ids[0];
                    item.caption = if first {
                        text.trim().into()
                    } else {
                        String::new()
                    };
                }
            }
            TrayAction::Save { items } => {
                let dir = crate::util::downloads();
                std::fs::create_dir_all(&dir)?;
                for id in &items {
                    let item = tray.items.iter().find(|i| i.id == *id);
                    let item = item.with_context(|| format!("There is no item {id}"))?;
                    ensure!(item.status == ItemStatus::Ready, "The file is not here yet");
                    for file in item.files.iter().filter(|_| item.via != Via::Local) {
                        let name = file.path.file_name().unwrap_or_default();
                        let to = crate::util::free_name(&dir, &name.to_string_lossy());
                        // A copy first: Downloads may be on another disk.
                        std::fs::copy(&file.path, &to)?;
                    }
                }
                gone = take(&mut tray.items, &items);
            }
            TrayAction::Drop { items } => gone = take(&mut tray.items, &items),
        }
        lone_albums(s);
        Ok(gone)
    })?;
    discard(&gone)
}

/// An album that lost all but one of its files is a plain post.
fn lone_albums(s: &mut store::Store) {
    let Ok(tray) = s.job_mut(TRAY) else { return };
    let marks: Vec<String> = tray.items.iter().map(|i| i.album.clone()).collect();
    for item in &mut tray.items {
        if marks.iter().filter(|m| **m == item.album).count() < 2 {
            item.album.clear();
        }
    }
}

#[derive(Serialize)]
struct Listing {
    #[serde(flatten)]
    store: store::Store,
    logged_in: bool,
}

pub async fn run(action: Action) -> Result<()> {
    match action {
        Action::Add { url, collect, now } => {
            let mut page = url;
            if page == "-" {
                page.clear();
                std::io::stdin().take(16 << 10).read_to_string(&mut page)?;
            }
            let id = accept(Request {
                page,
                collect: (collect || now).then_some(collect),
                ..Request::default()
            })?;
            println!("{id}");
            return Ok(());
        }
        Action::Put { files, album } => put(files, album)?,
        Action::List => {
            let listing = Listing {
                store: store::load()?,
                logged_in: crate::telegram::account::Stored::load()?.is_some(),
            };
            println!("{}", serde_json::to_string_pretty(&listing)?);
            return Ok(());
        }
        Action::Run => return worker::run().await,
        Action::History { action } => {
            let gone = match action {
                HistoryAction::Forget => {
                    let mut named = String::new();
                    std::io::stdin().take(1 << 20).read_to_string(&mut named)?;
                    let named = named.split_whitespace().map(str::to_string);
                    history::forget(&history::Which::Posts(named.collect()))?
                }
                HistoryAction::Clear { everything: false } => {
                    history::forget(&history::Which::All)?
                }
                HistoryAction::Clear { everything: true } => history::erase()?,
                HistoryAction::Tidy => history::tidy()?,
            };
            println!("{gone}");
            return Ok(());
        }
        Action::Tray { action } => tray(action)?,
        Action::Config {
            caption_source,
            photo_files,
            collect,
            channel,
            columns,
            keep_days,
        } => {
            let named = channel.map(|id| {
                let list = crate::telegram::channels::remembered();
                let known = list.into_iter().find(|c| c.id == id);
                known.context("This account cannot post to that channel")
            });
            let named = named.transpose()?;
            let config = store::update(|s| {
                if let Some(on) = caption_source {
                    s.config.caption_source = on == "on";
                }
                if let Some(on) = photo_files {
                    s.config.photo_files = on == "on";
                }
                if let Some(on) = collect {
                    s.config.collect = on == "on";
                }
                if let Some(channel) = named {
                    s.config.channel = channel.id;
                    s.config.channel_title = channel.title;
                    let config = s.config.clone();
                    for job in &mut s.jobs {
                        follow_channel(job, &config);
                    }
                }
                if let Some(columns) = columns {
                    s.config.columns = columns;
                }
                if let Some(days) = keep_days {
                    s.config.keep_days = days;
                }
                Ok(s.config.clone())
            })?;
            println!("{}", serde_json::to_string_pretty(&config)?);
            return Ok(());
        }
        Action::Confirm { job, items } => {
            let gone = store::update(|s| {
                let j = s.job_mut(&job)?;
                ensure!(
                    j.status == JobStatus::Confirm,
                    "There is nothing to confirm"
                );
                let mut gone = Vec::new();
                if !items.is_empty() {
                    let (picked, rest): (Vec<_>, Vec<_>) =
                        j.items.drain(..).partition(|i| items.contains(&i.id));
                    j.items = picked;
                    gone = rest;
                    ensure!(!j.items.is_empty(), "There are no such items");
                    // Picked by hand: also what was sent before.
                    j.force = true;
                    for item in &mut j.items {
                        item.status = ItemStatus::Waiting;
                    }
                }
                // Agreeing to a repeat means "send it again"; agreeing to a
                // gallery does not, its repeated items stay skipped.
                j.force |= j.question == "repeat";
                j.question.clear();
                j.error.clear();
                j.status = JobStatus::Active;
                if j.items.iter().all(|i| i.status == ItemStatus::Duplicate) {
                    j.status = JobStatus::Done;
                }
                collect_if_ready(s, &job)?;
                Ok(gone)
            })?;
            discard(&gone)?;
        }
        Action::Collect { job, items } => store::update(|s| {
            let j = s.job_mut(&job)?;
            ensure!(
                job != TRAY && !matches!(j.status, JobStatus::Active | JobStatus::Resolving),
                "Pause the job first"
            );
            j.question.clear();
            // Picked by hand: also what was sent before.
            for item in j.items.iter_mut().filter(|i| items.contains(&i.id)) {
                if item.status == ItemStatus::Duplicate {
                    item.status = ItemStatus::Waiting;
                }
            }
            ensure!(
                move_to_tray(s, &job, &items)? > 0,
                "There is nothing to collect"
            );
            // The rest of a list that was not agreed to is not wanted.
            if !items.is_empty() {
                let waits = |j: &Job| j.id == job && j.status == JobStatus::Confirm;
                s.jobs.retain(|j| !waits(j));
            }
            Ok(())
        })?,
        Action::Pause { job } => store::update(|s| {
            let mut any = false;
            for j in s.jobs.iter_mut().filter(|j| j.id != TRAY) {
                if j.status == JobStatus::Active && job.as_ref().is_none_or(|id| *id == j.id) {
                    j.status = JobStatus::Paused;
                    j.error.clear();
                    any = true;
                }
            }
            ensure!(any, "The job is not running");
            Ok(())
        })?,
        // What is running now is ended by the worker, which sees the status.
        Action::Stop { job } => {
            let gone = store::update(|s| {
                let j = s.job_mut(&job)?;
                ensure!(job != TRAY, "The tray cannot be stopped");
                ensure!(j.status != JobStatus::Done, "The job is already done");
                j.status = JobStatus::Stopped;
                j.error.clear();
                Ok(end_stopped(s, &job))
            })?;
            delete_staged(&gone)?;
        }
        Action::Resume { job } => store::update(|s| {
            let mut any = false;
            for j in s.jobs.iter_mut() {
                let meant = match &job {
                    Some(id) => {
                        *id == j.id && matches!(j.status, JobStatus::Paused | JobStatus::Stopped)
                    }
                    None => j.status == JobStatus::Paused,
                };
                if !meant {
                    continue;
                }
                any = true;
                j.error.clear();
                j.status = if j.items.is_empty() {
                    JobStatus::Resolving
                } else if j.question.is_empty() {
                    JobStatus::Active
                } else {
                    JobStatus::Confirm
                };
            }
            ensure!(any, "The job is not paused");
            Ok(())
        })?,
        Action::Retry { job, item } => store::update(|s| {
            let j = s.job_mut(&job)?;
            j.error.clear();
            let partial = j.status == JobStatus::Confirm && j.question == "partial";
            if j.items.is_empty() || partial {
                ensure!(j.id != TRAY, "Nothing here can be tried again");
                j.items.clear();
                j.known = 0;
                j.question.clear();
                j.status = JobStatus::Resolving;
                return Ok(());
            }
            let named = whole_posts(&j.items, item.as_slice())?;
            let mut touched = false;
            for it in &mut j.items {
                let named = named.contains(&it.id);
                let again = match it.status {
                    ItemStatus::Error => named || item.is_none(),
                    ItemStatus::Unsure => named,
                    _ => false,
                };
                if !again {
                    continue;
                }
                touched = true;
                it.error.clear();
                it.publishing = false;
                let here = |f: &StagedFile| f.sent || f.path.is_file();
                let hashed = |f: &StagedFile| !f.sha256.is_empty();
                it.status = if !it.files.is_empty() && it.files.iter().all(|f| here(f) && hashed(f))
                {
                    ItemStatus::Ready
                } else {
                    if it.via != Via::Local {
                        it.files.clear();
                    }
                    ItemStatus::Waiting
                };
            }
            ensure!(touched, "Nothing here can be tried again");
            j.status = JobStatus::Active;
            Ok(())
        })?,
        Action::Settle { job, item } => settle(&job, &item)?,
        Action::Remove { job } => {
            let gone = store::update(|s| {
                ensure!(job != TRAY, "The tray cannot be removed");
                let j = s.job(&job)?;
                ensure!(
                    !j.items.iter().any(|i| i.status == ItemStatus::Sending),
                    "Files are being sent right now; stop the job and wait a moment"
                );
                let items = j.items.clone();
                s.jobs.retain(|j| j.id != job);
                Ok(items)
            })?;
            discard(&gone)?;
        }
    }
    worker::spawn();
    Ok(())
}

/// The user stopped a job: what was picked in the tray goes back there, what
/// came straight from the web is dropped. Returns files to delete.
fn end_stopped(s: &mut store::Store, id: &str) -> Vec<PathBuf> {
    let Ok(job) = s.job_mut(id) else {
        return Vec::new();
    };
    if !job.composed {
        return job.discard_ready();
    }
    let _ = move_to_tray(s, id, &[]);
    s.jobs.retain(|j| j.id != id || !j.items.is_empty());
    Vec::new()
}

fn settle(job: &str, item: &str) -> Result<()> {
    let s = store::load()?;
    let j = s.job(job)?;
    let named = whole_posts(&j.items, &[item.to_string()])?;
    let post = crate::util::new_id();
    let items: Vec<&Item> = j
        .items
        .iter()
        .filter(|i| named.contains(&i.id) && i.status == ItemStatus::Unsure)
        .collect();
    ensure!(!items.is_empty(), "This item is not in question");
    for it in items {
        for file in it.files.iter().filter(|f| !f.sent) {
            history::record_sent(&history::Sent::of(j, it, file, &post, ""))?;
        }
        delete_staged(it.files.iter().map(|f| &f.path))?;
    }
    store::update(|s| {
        let j = s.job_mut(job)?;
        for it in j.items.iter_mut().filter(|i| named.contains(&i.id)) {
            if it.status == ItemStatus::Unsure {
                it.status = ItemStatus::Sent;
                it.publishing = false;
                it.error.clear();
            }
        }
        let bad = |i: &Item| matches!(i.status, ItemStatus::Error | ItemStatus::Unsure);
        if j.status == JobStatus::Error && !j.items.iter().any(bad) {
            j.status = JobStatus::Done;
            j.error.clear();
        }
        Ok(())
    })
}

/// Take over the history and settings of Catch's Reupload.
pub fn import_catch() -> Result<usize> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map_or_else(|| crate::util::home().join(".local/state"), PathBuf::from);
    let from = state.join("omarchy/catch");
    let text = std::fs::read_to_string(from.join("reupload-history.jsonl"))
        .context("Catch has no Reupload history")?;
    let thumbs = store::thumbs_dir()?;
    std::fs::create_dir_all(&thumbs)?;
    let have = std::fs::read_to_string(history::path()?).unwrap_or_default();
    let have: std::collections::HashSet<(u64, String)> = have
        .lines()
        .filter_map(|l| serde_json::from_str::<history::Sent>(l).ok())
        .map(|e| (e.at, e.sha256))
        .collect();
    let mut count = 0;
    for line in text.lines() {
        let Ok(mut entry) = serde_json::from_str::<history::Sent>(line) else {
            continue;
        };
        if have.contains(&(entry.at, entry.sha256.clone())) {
            continue;
        }
        let old = PathBuf::from(&entry.thumb);
        entry.thumb.clear();
        if let Some(name) = old.file_name().filter(|_| old.starts_with(&from)) {
            let new = thumbs.join(format!("catch-{}", name.to_string_lossy()));
            if std::fs::copy(&old, &new).is_ok() {
                entry.thumb = new.to_string_lossy().into_owned();
            }
        }
        history::record_sent(&entry)?;
        count += 1;
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Old {
        config: store::Config,
    }
    let old = std::fs::read(from.join("reupload.json")).unwrap_or_default();
    let old: Old = serde_json::from_slice(&old).unwrap_or_default();
    store::update(|s| {
        if s.config.channel.is_empty() {
            s.config.channel = old.config.channel;
            s.config.channel_title = old.config.channel_title;
            s.config.caption_source = old.config.caption_source;
        }
        Ok(())
    })?;
    Ok(count)
}
