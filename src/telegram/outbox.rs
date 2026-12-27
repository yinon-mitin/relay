//! One connection for the whole life of the worker, opened at the first post.
use super::channels::{self, Channel};
use super::send::{Event, Outcome};
use super::{Account, account};
use crate::media::Ready;
use crate::stop::Stop;
use anyhow::Result;
use std::sync::Arc;
use tokio::sync::Mutex;

/// The user has to do something before anything can be sent.
#[derive(Debug)]
pub struct NotSetUp(pub &'static str);

impl std::fmt::Display for NotSetUp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for NotSetUp {}

#[derive(Default)]
pub struct Outbox(Mutex<Option<Arc<Account>>>);

/// An open way into one channel.
pub enum Desk {
    Real(Arc<Account>, Channel),
    #[cfg(debug_assertions)]
    Pretend(pretend::Desk),
}

impl Outbox {
    pub async fn open(&self, channel: &str) -> Result<Desk> {
        #[cfg(debug_assertions)]
        if let Some(dir) = std::env::var_os("RELAY_PRETEND") {
            return pretend::open(dir.into(), channel).map(Desk::Pretend);
        }
        if account::Stored::load()?.is_none() {
            return Err(NotSetUp(account::NOT_LOGGED_IN).into());
        }
        let mut held = self.0.lock().await;
        let account = match &*held {
            Some(account) => Arc::clone(account),
            None => {
                let opened = Account::open().await.map_err(|e| {
                    if e.to_string() == account::NOT_LOGGED_IN {
                        NotSetUp(account::NOT_LOGGED_IN).into()
                    } else {
                        e
                    }
                })?;
                Arc::clone(held.insert(Arc::new(opened)))
            }
        };
        let channel = channels::find(&account, channel).await?;
        Ok(Desk::Real(account, channel))
    }
}

impl Desk {
    pub fn limit(&self) -> u64 {
        match self {
            Desk::Real(account, _) => account.limit,
            #[cfg(debug_assertions)]
            Desk::Pretend(_) => 2 << 30,
        }
    }

    pub async fn send(
        &self,
        group: &[Ready],
        caption: &crate::caption::Caption,
        stop: &Stop,
        on: impl Fn(Event) + Sync,
    ) -> Outcome {
        match self {
            Desk::Real(account, to) => account.send(to, group, caption, stop, on).await,
            #[cfg(debug_assertions)]
            Desk::Pretend(desk) => desk.send(group, caption, stop, on).await,
        }
    }
}

/// A Telegram for the tests of the queue, absent from release builds. The file
/// `mode` in its folder says how it behaves; posts are lines in `posted`.
#[cfg(debug_assertions)]
mod pretend {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::Duration;

    pub struct Desk {
        dir: PathBuf,
        channel: String,
        mode: String,
    }

    pub fn open(dir: PathBuf, channel: &str) -> Result<Desk> {
        let mode = std::fs::read_to_string(dir.join("mode"))?;
        if mode == "login" {
            return Err(NotSetUp(account::NOT_LOGGED_IN).into());
        }
        Ok(Desk {
            dir,
            channel: channel.into(),
            mode,
        })
    }

    impl Desk {
        fn line(&self, file: &str, value: &serde_json::Value) -> usize {
            let path = self.dir.join(file);
            let mut out = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .unwrap();
            writeln!(out, "{value}").unwrap();
            std::fs::read_to_string(path).unwrap().lines().count()
        }

        pub async fn send(
            &self,
            group: &[Ready],
            caption: &crate::caption::Caption,
            stop: &Stop,
            on: impl Fn(Event) + Sync,
        ) -> Outcome {
            let names: Vec<_> = group
                .iter()
                .map(|r| r.source.file_name().unwrap().to_string_lossy())
                .collect();
            let post = serde_json::json!({
                "files": names, "caption": caption.text,
                "links": caption.links.iter().map(|l| &l.url).collect::<Vec<_>>(),
                "channel": self.channel,
                "as_files": group[0].kind == crate::media::Kind::File
            });
            let calls = self.line("calls", &post);
            on(Event::Progress {
                file: 0,
                sent: 1,
                total: 9,
            });
            match self.mode.as_str() {
                "failed" => return Outcome::Failed("refused".into()),
                "unsure" => return Outcome::Unsure("no answer".into()),
                mode if mode == "upload" || (mode == "second" && calls > 1) => {
                    let work = tokio::time::sleep(Duration::from_secs(20));
                    if stop.or(work).await.is_none() {
                        return Outcome::Stopped;
                    }
                }
                _ => {}
            }
            on(Event::Publishing);
            match self.mode.as_str() {
                "crash" => std::process::exit(9),
                "second" => tokio::time::sleep(Duration::from_secs(2)).await,
                "flood" => {
                    on(Event::Wait(60));
                    let work = tokio::time::sleep(Duration::from_secs(60));
                    if stop.or(work).await.is_none() {
                        return Outcome::Stopped;
                    }
                }
                _ => {}
            }
            self.line("posted", &post);
            let link = |n| format!("https://t.me/c/1/{}", calls * 10 + n);
            Outcome::Sent((0..group.len()).map(link).collect())
        }
    }
}
