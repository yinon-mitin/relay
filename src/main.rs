mod caption;
mod files;
mod host;
mod media;
mod queue;
mod stop;
mod telegram;
mod util;

use anyhow::{Context, Result, ensure};
use caption::Caption;
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::path::PathBuf;
use telegram::account::Stored;
use telegram::login::Asker;
use telegram::send::{Event, Outcome};
use telegram::{Account, channels};

/// Sends photos, videos, and GIFs to Telegram channels as posts with previews.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Log in to Telegram.
    Login {
        /// Ask and answer in JSON lines, for the window.
        #[arg(long)]
        json: bool,
        /// Take over a login from stdin: {"api_id", "api_hash", "dc", "key"}.
        #[arg(long, conflicts_with = "json")]
        import: bool,
    },
    /// End the login, here and at Telegram.
    Logout,
    /// Say whose account this is.
    Account,
    /// List the channels this account can post to.
    Channels {
        #[arg(long)]
        json: bool,
    },
    #[command(flatten)]
    Queue(queue::Action),
    /// Take over the history and settings of Catch's Reupload.
    #[command(hide = true)]
    ImportCatch,
    /// Send files to a channel at once, past the queue. They are not changed or deleted.
    Send {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Channel ID, as `relay channels` shows it.
        #[arg(long, allow_hyphen_values = true)]
        channel: String,
        /// Text of the first post.
        #[arg(long, default_value = "")]
        caption: String,
        /// Files in one post, 1 to 10.
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u8).range(1..=10))]
        album: u8,
        /// Send photos that Telegram would reduce as files.
        #[arg(long)]
        photo_files: bool,
        /// Report in JSON lines.
        #[arg(long)]
        json: bool,
    },
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    // Browsers start a program without a way to pass it a command.
    let name = std::env::args_os().next().unwrap_or_default();
    if std::path::Path::new(&name).ends_with("relay-host") {
        return match host::run() {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(_) => std::process::ExitCode::FAILURE,
        };
    }
    match run(Cli::parse().command).await {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => std::process::ExitCode::FAILURE,
        Err(e) => {
            eprintln!("relay: {e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run(command: Command) -> Result<bool> {
    match command {
        Command::Login { json, import } => {
            let name = if import {
                telegram::login::import().await?
            } else {
                telegram::login::run(&Asker { json }).await?
            };
            if json {
                println!("{}", json!({"account": name}));
            } else {
                println!("Logged in as {name}");
            }
        }
        Command::Logout => {
            if let Ok(account) = Account::open().await {
                account.client.sign_out().await?;
            }
            Stored::forget()?;
        }
        Command::Account => println!("{}", Account::open().await?.name),
        Command::Channels { json } => {
            let list = channels::fetch(&Account::open().await?).await?;
            if json {
                println!("{}", serde_json::to_string(&list)?);
            } else {
                for c in list {
                    println!("{}  {}", c.id, c.title);
                }
            }
        }
        Command::Queue(action) => queue::run(action).await?,
        Command::ImportCatch => println!("{}", queue::import_catch()?),
        Command::Send {
            files,
            channel,
            caption,
            album,
            photo_files,
            json,
        } => return send(files, &channel, &caption, album.into(), photo_files, json).await,
    }
    Ok(true)
}

/// True when every file is in the channel.
async fn send(
    files: Vec<PathBuf>,
    channel: &str,
    caption: &str,
    album: usize,
    photo_files: bool,
    json: bool,
) -> Result<bool> {
    let account = Account::open().await?;
    let channel = channels::find(&account, channel).await?;
    let (switch, stop) = stop::switch();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            switch.stop();
        }
        std::future::pending::<()>().await // the switch must outlive the work
    });

    let say = |event: Value| {
        if json {
            println!("{event}");
        } else if let Some(file) = event["file"].as_str() {
            let rest = [&event["link"], &event["error"]];
            let rest = rest.iter().find_map(|v| v.as_str()).unwrap_or("");
            if event["event"] != "progress" {
                println!("{}: {file} {rest}", event["event"].as_str().unwrap_or(""));
            }
        }
    };
    say(json!({"event": "ready", "channel": channel.title}));
    let work = std::env::temp_dir().join(format!("relay-{}", std::process::id()));
    let _cleanup = Folder(work.clone());
    let mut ready = Vec::new();
    let mut all = true;
    for (n, file) in files.iter().enumerate() {
        let dir = work.join(n.to_string());
        std::fs::create_dir_all(&dir)?;
        let full = std::path::absolute(file).context("read the path")?;
        ensure!(media::is_media(&full), "{} is not media", file.display());
        match stop
            .or(media::prepare(&full, &dir, account.limit, photo_files))
            .await
        {
            None => return Ok(false),
            Some(Ok(item)) => ready.push(item),
            Some(Err(e)) => {
                all = false;
                say(json!({"event": "failed", "file": file, "error": format!("{e:#}")}));
            }
        }
    }
    let mut line = telegram::line::Line::default();
    for (n, group) in media::groups(ready, album).into_iter().enumerate() {
        let caption = Caption::from(if n == 0 { caption } else { "" });
        let on = |event: Event| match event {
            Event::Progress { file, sent, total } => say(json!({
                "event": "progress", "file": group[file].source, "sent": sent, "total": total
            })),
            Event::Publishing => say(json!({"event": "publishing"})),
            Event::Wait(seconds) => say(json!({"event": "wait", "seconds": seconds})),
        };
        let outcome = account
            .send(&channel, &group, &caption, &stop, &mut line.join(), on)
            .await;
        for (n, item) in group.iter().enumerate() {
            let file = &item.source;
            say(match &outcome {
                Outcome::Sent(links) => {
                    json!({"event": "sent", "file": file, "link": links.get(n)})
                }
                Outcome::Failed(e) => json!({"event": "failed", "file": file, "error": e}),
                Outcome::Unsure(e) => json!({"event": "unsure", "file": file, "error": e}),
                Outcome::Stopped => json!({"event": "stopped", "file": file}),
            });
        }
        match outcome {
            Outcome::Sent(_) => {}
            Outcome::Stopped => return Ok(false),
            _ => all = false,
        }
    }
    Ok(all)
}

/// A work folder that goes away with the command.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
