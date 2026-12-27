//! The stored login and a connection made with it.
use crate::files;
use anyhow::{Context, Result, bail};
use grammers_client::Client;
use grammers_mtsender::{ConnectionParams, InvocationError, NoRetries, SenderPool};
use grammers_session::{Session, SessionData, storages::MemorySession};
use grammers_tl_types as tl;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const NOT_LOGGED_IN: &str = "Log in to Telegram first";
const GIB: u64 = 1 << 30;

/// The app's own keys from my.telegram.org.
#[derive(Clone, Serialize, Deserialize)]
pub struct Api {
    pub id: i32,
    pub hash: String,
}

/// `account.json`. The key opens the whole Telegram account.
#[derive(Clone, Serialize, Deserialize)]
pub struct Stored {
    pub api: Api,
    pub dc: i32,
    pub key: String,
}

impl Stored {
    fn path() -> Result<std::path::PathBuf> {
        Ok(files::state_dir()?.join("account.json"))
    }

    pub fn load() -> Result<Option<Stored>> {
        match std::fs::read(Self::path()?) {
            Ok(bytes) => Ok(Some(
                serde_json::from_slice(&bytes).context("account.json is damaged; log in again")?,
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).context("read account.json"),
        }
    }

    pub fn save(&self) -> Result<()> {
        files::write_private(&Self::path()?, &serde_json::to_vec(self)?)
    }

    pub fn forget() -> Result<()> {
        match std::fs::remove_file(Self::path()?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

pub fn key_to_text(key: &[u8; 256]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn key_from_text(text: &str) -> Result<[u8; 256]> {
    let bytes = text.as_bytes();
    let mut key = [0u8; 256];
    if bytes.len() != 512 || !bytes.iter().all(u8::is_ascii_hexdigit) {
        bail!("the stored login is damaged; log in again");
    }
    for (n, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * n..2 * n + 2], 16)?;
    }
    Ok(key)
}

/// A connection. It keeps the login in memory: nothing but a login writes
/// `account.json`, so several Relay processes can run side by side.
pub struct Link {
    pub client: Client,
    pub session: Arc<MemorySession>,
}

pub fn connect(api_id: i32, login: Option<(i32, [u8; 256])>) -> Result<Link> {
    let mut data = SessionData::default();
    if let Some((dc, key)) = login {
        data.home_dc = dc;
        let option = data.dc_options.get_mut(&dc);
        option
            .context("the stored login is damaged; log in again")?
            .auth_key = Some(key);
    }
    let session = Arc::new(MemorySession::from(data));
    let params = ConnectionParams {
        device_model: "Relay".into(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        // Repeating is decided in `send`, which knows what is safe to repeat.
        retry_policy: Box::new(NoRetries),
        ..Default::default()
    };
    let SenderPool { runner, handle, .. } =
        SenderPool::with_configuration(Arc::clone(&session), api_id, params);
    tokio::spawn(runner.run());
    Ok(Link {
        client: Client::new(handle),
        session,
    })
}

impl Link {
    /// What to store after a login.
    pub fn login(&self) -> Result<(i32, [u8; 256])> {
        let dc = self.session.home_dc_id()?;
        let key = self.session.dc_option(dc)?.and_then(|o| o.auth_key);
        Ok((dc, key.context("Telegram gave no key")?))
    }
}

pub struct Account {
    pub client: Client,
    /// The largest file this account can upload.
    pub limit: u64,
    pub name: String,
}

impl Account {
    pub async fn open() -> Result<Account> {
        let stored = Stored::load()?.context(NOT_LOGGED_IN)?;
        let link = connect(
            stored.api.id,
            Some((stored.dc, key_from_text(&stored.key)?)),
        )?;
        Self::check(&link).await
    }

    /// Ask Telegram who this is.
    pub async fn check(link: &Link) -> Result<Account> {
        let request = tl::functions::users::GetUsers {
            id: vec![tl::enums::InputUser::UserSelf],
        };
        let users = match link.client.invoke(&request).await {
            Err(InvocationError::Rpc(e)) if e.code == 401 => bail!(NOT_LOGGED_IN),
            Err(e) => bail!("Telegram is not reachable: {e}"),
            Ok(users) => users,
        };
        let Some(tl::enums::User::User(me)) = users.into_iter().next() else {
            bail!(NOT_LOGGED_IN);
        };
        let name = [me.first_name, me.last_name].into_iter().flatten();
        Ok(Account {
            client: link.client.clone(),
            limit: if me.premium { 4 * GIB } else { 2 * GIB },
            name: name.collect::<Vec<_>>().join(" "),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_survives_being_stored() {
        let mut key = [0u8; 256];
        for (n, b) in key.iter_mut().enumerate() {
            *b = n as u8;
        }
        assert_eq!(key_from_text(&key_to_text(&key)).unwrap(), key);
        assert!(key_from_text("abc").is_err());
        assert!(key_from_text(&"é".repeat(256)).is_err());
    }
}
