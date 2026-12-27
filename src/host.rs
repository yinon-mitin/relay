//! What the browser extension talks to. Each message is a length in four
//! bytes and JSON, in both directions.
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{Read, Write};

const MOST: usize = 8 << 20;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    /// Repeated in the answer, so the extension can pair them up.
    req: u64,
    add: Option<crate::queue::Request>,
}

fn answer(body: &[u8]) -> Value {
    let message: Message = match serde_json::from_slice(body) {
        Ok(m) => m,
        Err(e) => return json!({"ok": false, "error": format!("Unreadable message: {e}")}),
    };
    let done = message.add.map(crate::queue::accept).transpose();
    match done {
        Ok(id) => json!({"req": message.req, "ok": true, "id": id}),
        Err(e) => json!({"req": message.req, "ok": false, "error": format!("{e:#}")}),
    }
}

pub fn run() -> Result<()> {
    let (mut from, mut to) = (std::io::stdin().lock(), std::io::stdout().lock());
    loop {
        let mut len = [0u8; 4];
        match from.read_exact(&mut len) {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            other => other.context("read a message")?,
        }
        let len = u32::from_le_bytes(len) as usize;
        if len > MOST {
            bail!("a message of {len} bytes"); // the next one cannot be found
        }
        let mut body = vec![0; len];
        from.read_exact(&mut body).context("read a message")?;
        let text = answer(&body).to_string();
        to.write_all(&(text.len() as u32).to_le_bytes())?;
        to.write_all(text.as_bytes())?;
        to.flush()?;
    }
}
