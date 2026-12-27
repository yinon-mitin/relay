//! Logging in, as questions and answers. In a terminal they are prompts; with
//! `--json` each question is a line on stdout and each answer a line on stdin,
//! so secrets never appear among the arguments of a process.
use super::account::{Account, Api, Stored, connect, key_from_text, key_to_text};
use anyhow::{Context, Result, bail};
use grammers_client::SignInError;
use serde::Deserialize;
use serde_json::json;
use std::io::{BufRead, Write};

pub struct Asker {
    pub json: bool,
}

impl Asker {
    fn ask(&self, what: &str, prompt: &str, note: &str) -> Result<String> {
        let answer = if self.json {
            println!("{}", json!({"ask": what, "note": note}));
            std::io::stdout().flush()?;
            line()?
        } else if what == "password" {
            rpassword::prompt_password(format!("{prompt}: "))?
        } else {
            eprint!("{prompt}: ");
            line()?
        };
        let answer = answer.trim().to_string();
        if answer.is_empty() {
            bail!("Login cancelled");
        }
        Ok(answer)
    }
}

fn line() -> Result<String> {
    let mut text = String::new();
    std::io::stdin().lock().read_line(&mut text)?;
    Ok(text)
}

/// Returns the name of the account.
pub async fn run(asker: &Asker) -> Result<String> {
    // Keys entered before are kept: logging in again should not need them.
    let api = match Stored::load().ok().flatten() {
        Some(stored) => stored.api,
        None => Api {
            id: asker
                .ask("api_id", "API ID from my.telegram.org", "")?
                .parse()
                .context("The API ID is a number")?,
            hash: asker.ask("api_hash", "API hash", "")?,
        },
    };
    let link = connect(api.id, None)?;
    let phone = asker.ask("phone", "Phone number, like +1 555 0100", "")?;
    let token = link.client.request_login_code(&phone, &api.hash).await?;
    let mut note = "";
    let mut signed = loop {
        let code = asker.ask("code", "Code from Telegram", note)?;
        match link.client.sign_in(&token, &code).await {
            Err(SignInError::InvalidCode) => note = "wrong",
            other => break other,
        }
    };
    let mut note = String::new();
    while let Err(
        SignInError::PasswordRequired(password) | SignInError::InvalidPassword(password),
    ) = signed
    {
        if note.is_empty() {
            note = password.hint().unwrap_or("").to_string();
        }
        let answer = asker.ask("password", "Password of two-step verification", &note)?;
        signed = link.client.check_password(password, answer).await;
        note = "wrong".into();
    }
    match signed {
        Ok(_) => {}
        Err(SignInError::SignUpRequired) => bail!("There is no Telegram account with this number"),
        Err(e) => return Err(e.into()),
    }
    finish(&link, api).await
}

async fn finish(link: &super::account::Link, api: Api) -> Result<String> {
    let account = Account::check(link).await?;
    let (dc, key) = link.login()?;
    let key = key_to_text(&key);
    Stored { api, dc, key }.save()?;
    Ok(account.name)
}

/// A login made by another program, as JSON on stdin.
#[derive(Deserialize)]
struct Import {
    api_id: i32,
    api_hash: String,
    dc: i32,
    key: String,
}

pub async fn import() -> Result<String> {
    let Import {
        api_id,
        api_hash,
        dc,
        key,
    } = serde_json::from_reader(std::io::stdin().lock()).context("this is not a login")?;
    let link = connect(api_id, Some((dc, key_from_text(&key)?)))?;
    let api = Api {
        id: api_id,
        hash: api_hash,
    };
    finish(&link, api).await
}
