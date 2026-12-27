//! The channels the account can post to.
use super::Account;
use crate::files;
use anyhow::{Context, Result};
use grammers_client::peer::Peer;
use grammers_tl_types as tl;
use serde::{Deserialize, Serialize};

/// `id` is what Telegram apps and bots show, like -1001234567890.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub username: String,
    /// Telegram's pass to the channel, good for this account only.
    pub hash: i64,
}

impl Channel {
    fn bare(&self) -> i64 {
        -self.id.parse::<i64>().unwrap_or(0) - 1_000_000_000_000
    }

    pub fn peer(&self) -> tl::enums::InputPeer {
        tl::types::InputPeerChannel {
            channel_id: self.bare(),
            access_hash: self.hash,
        }
        .into()
    }

    pub fn link(&self, post: i32) -> String {
        if self.username.is_empty() {
            format!("https://t.me/c/{}/{post}", self.bare())
        } else {
            format!("https://t.me/{}/{post}", self.username)
        }
    }
}

/// A channel, not a group, that takes posts from this account.
fn open_for_posts(c: &tl::types::Channel) -> bool {
    let may = |r: &tl::enums::ChatAdminRights| {
        let tl::enums::ChatAdminRights::Rights(r) = r;
        r.post_messages
    };
    c.broadcast && !c.left && (c.creator || c.admin_rights.as_ref().is_some_and(may))
}

pub async fn fetch(account: &Account) -> Result<Vec<Channel>> {
    let mut found = Vec::new();
    let mut dialogs = account.client.iter_dialogs();
    while let Some(dialog) = dialogs.next().await? {
        let Peer::Channel(channel) = dialog.peer() else {
            continue;
        };
        let raw = &channel.raw;
        let Some(hash) = raw.access_hash.filter(|_| open_for_posts(raw)) else {
            continue;
        };
        found.push(Channel {
            id: (-1_000_000_000_000 - raw.id).to_string(),
            title: raw.title.clone(),
            username: raw.username.clone().unwrap_or_default(),
            hash,
        });
    }
    let path = files::state_dir()?.join("channels.json");
    files::write_private(&path, &serde_json::to_vec(&found)?)?;
    Ok(found)
}

pub fn remembered() -> Vec<Channel> {
    files::state_dir()
        .ok()
        .and_then(|dir| std::fs::read(dir.join("channels.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Ask Telegram only about a channel not seen before.
pub async fn find(account: &Account, id: &str) -> Result<Channel> {
    let pick = |list: Vec<Channel>| list.into_iter().find(|c| c.id == id);
    match pick(remembered()) {
        Some(channel) => Ok(channel),
        None => pick(fetch(account).await?).context("This account cannot post to that channel"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_links() {
        let mut c = Channel {
            id: "-1001234567890".into(),
            title: String::new(),
            username: String::new(),
            hash: 1,
        };
        assert_eq!(c.link(7), "https://t.me/c/1234567890/7");
        c.username = "news".into();
        assert_eq!(c.link(7), "https://t.me/news/7");
    }
}
