//! Uploading and publishing.
//!
//! Uploading can be repeated freely: Telegram identifies each part by file and
//! number. Publishing cannot. A post carries a random number that Telegram
//! accepts once, so the same request may be repeated after a lost connection,
//! and when even that does not settle it, the outcome is `Unsure`.
use super::{Account, channels::Channel, line::Place};
use crate::caption::Caption;
use crate::media::{Kind, Ready};
use crate::stop::Stop;
use futures_util::{StreamExt, TryStreamExt, stream};
use grammers_client::Client;
use grammers_mtsender::InvocationError;
use grammers_tl_types as tl;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const PART: u64 = 512 * 1024;
const BIG: u64 = 10 << 20;
/// Parts of one file. Measured: more of them, or more connections, are not
/// faster, four already fill the line.
const AT_ONCE: usize = 4;
/// Files of one album. This saves the pauses between small files.
const FILES: usize = 3;
const TRIES: u32 = 5;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Bytes of file `n` of the group that are with Telegram.
    Progress { file: usize, sent: u64, total: u64 },
    /// From here on the post may exist.
    Publishing,
    /// Telegram asked for a pause.
    Wait(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// One link per file. Empty when Telegram confirmed the post without
    /// saying which one it is.
    Sent(Vec<String>),
    /// Nothing was posted; it is safe to try again.
    Failed(String),
    /// The post may be in the channel.
    Unsure(String),
    Stopped,
}

/// The four calls sending needs. Tests put a fake Telegram behind them.
pub trait Wire: Sync {
    fn part(
        &self,
        file: i64,
        n: i32,
        of: Option<i32>,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<bool, InvocationError>> + Send;
    fn store(
        &self,
        to: &Channel,
        media: tl::enums::InputMedia,
    ) -> impl Future<Output = Result<tl::enums::MessageMedia, InvocationError>> + Send;
    fn post(
        &self,
        to: &Channel,
        media: &[tl::types::InputSingleMedia],
    ) -> impl Future<Output = Result<tl::enums::Updates, InvocationError>> + Send;
}

/// The request for a post of one file: Telegram takes no albums of one.
fn single(to: &Channel, one: &tl::types::InputSingleMedia) -> tl::functions::messages::SendMedia {
    tl::functions::messages::SendMedia {
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer: to.peer(),
        reply_to: None,
        media: one.media.clone(),
        message: one.message.clone(),
        random_id: one.random_id,
        reply_markup: None,
        entities: one.entities.clone(),
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: None,
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars: None,
        suggested_post: None,
    }
}

impl Wire for Client {
    async fn part(
        &self,
        file_id: i64,
        file_part: i32,
        of: Option<i32>,
        bytes: Vec<u8>,
    ) -> Result<bool, InvocationError> {
        use tl::functions::upload::{SaveBigFilePart, SaveFilePart};
        match of {
            Some(file_total_parts) => {
                self.invoke(&SaveBigFilePart {
                    file_id,
                    file_part,
                    file_total_parts,
                    bytes,
                })
                .await
            }
            None => {
                self.invoke(&SaveFilePart {
                    file_id,
                    file_part,
                    bytes,
                })
                .await
            }
        }
    }

    async fn store(
        &self,
        to: &Channel,
        media: tl::enums::InputMedia,
    ) -> Result<tl::enums::MessageMedia, InvocationError> {
        self.invoke(&tl::functions::messages::UploadMedia {
            business_connection_id: None,
            peer: to.peer(),
            media,
        })
        .await
    }

    async fn post(
        &self,
        to: &Channel,
        media: &[tl::types::InputSingleMedia],
    ) -> Result<tl::enums::Updates, InvocationError> {
        if let [one] = media {
            return self.invoke(&single(to, one)).await;
        }
        self.invoke(&tl::functions::messages::SendMultiMedia {
            silent: false,
            background: false,
            clear_draft: false,
            noforwards: false,
            update_stickersets_order: false,
            invert_media: false,
            allow_paid_floodskip: false,
            peer: to.peer(),
            reply_to: None,
            multi_media: media.iter().cloned().map(Into::into).collect(),
            schedule_date: None,
            send_as: None,
            quick_reply_shortcut: None,
            effect: None,
            allow_paid_stars: None,
        })
        .await
    }
}

fn random() -> std::io::Result<i64> {
    let mut bytes = [0u8; 8];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut bytes)?;
    Ok(i64::from_le_bytes(bytes))
}

enum Trouble {
    Wait(u64),
    /// Telegram's own fault or the network's: worth repeating.
    Passing,
    Refused,
}

fn trouble(e: &InvocationError) -> Trouble {
    match e {
        InvocationError::Rpc(e) if e.code == 420 => Trouble::Wait(e.value.unwrap_or(30).into()),
        InvocationError::Rpc(e) if (400..500).contains(&e.code) => Trouble::Refused,
        InvocationError::Session(_) | InvocationError::InvalidDc => Trouble::Refused,
        _ => Trouble::Passing,
    }
}

fn say(e: &InvocationError) -> String {
    match e {
        InvocationError::Rpc(e) if e.is("CHAT_WRITE_FORBIDDEN") || e.is("CHAT_ADMIN_REQUIRED") => {
            "This account may not post to the channel".into()
        }
        InvocationError::Rpc(e) => format!("Telegram refused: {}", e.name),
        e => format!("Connection to Telegram lost: {e}"),
    }
}

/// Repeat a call that has no effect when it is made twice.
async fn patiently<T, F>(
    mut call: impl FnMut() -> F,
    on: &(impl Fn(Event) + Sync),
) -> Result<T, String>
where
    F: Future<Output = Result<T, InvocationError>>,
{
    let mut tries = 0;
    loop {
        let e = match call().await {
            Ok(out) => return Ok(out),
            Err(e) => e,
        };
        match trouble(&e) {
            Trouble::Wait(seconds) => {
                on(Event::Wait(seconds));
                tokio::time::sleep(Duration::from_secs(seconds + 1)).await;
            }
            Trouble::Passing if tries < TRIES => {
                tokio::time::sleep(Duration::from_secs((2u64 << tries).min(60))).await;
                tries += 1;
            }
            _ => return Err(say(&e)),
        }
    }
}

async fn upload<W: Wire>(
    wire: &W,
    path: &Path,
    on: &(impl Fn(Event) + Sync),
    progress: impl Fn(u64, u64) + Sync,
) -> Result<tl::enums::InputFile, String> {
    let text = |e: std::io::Error| format!("The file cannot be read: {e}");
    let file = Arc::new(std::fs::File::open(path).map_err(text)?);
    let size = file.metadata().map_err(text)?.len();
    let id = random().map_err(text)?;
    let parts = size.div_ceil(PART) as i32;
    let big = (size > BIG).then_some(parts);
    let sent = AtomicU64::new(0);

    let read = |n: i32| {
        let mut bytes = vec![0; PART.min(size - n as u64 * PART) as usize];
        file.read_exact_at(&mut bytes, n as u64 * PART)
            .map(|()| bytes)
            .map_err(text)
    };
    progress(0, size);
    let mut work = stream::iter(0..parts)
        .map(|n| {
            let (read, sent, progress) = (&read, &sent, &progress);
            async move {
                let bytes = read(n)?;
                let len = bytes.len() as u64;
                if !patiently(|| wire.part(id, n, big, bytes.clone()), on).await? {
                    return Err("Telegram did not store the file".to_string());
                }
                progress(sent.fetch_add(len, Ordering::Relaxed) + len, size);
                Ok(())
            }
        })
        .buffer_unordered(AT_ONCE);
    while let Some(done) = work.next().await {
        done?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.into_owned();
    if big.is_some() {
        return Ok(tl::types::InputFileBig { id, parts, name }.into());
    }
    let md5 = md5::compute(std::fs::read(path).map_err(text)?);
    Ok(tl::types::InputFile {
        id,
        parts,
        name,
        md5_checksum: format!("{md5:x}"),
    }
    .into())
}

async fn media<W: Wire>(
    wire: &W,
    item: &Ready,
    on: &(impl Fn(Event) + Sync),
    progress: impl Fn(u64, u64) + Sync,
) -> Result<tl::enums::InputMedia, String> {
    let file = upload(wire, &item.path, on, progress).await?;
    if item.kind == Kind::Photo {
        return Ok(tl::types::InputMediaUploadedPhoto {
            spoiler: false,
            live_photo: false,
            file,
            stickers: None,
            ttl_seconds: None,
            video: None,
        }
        .into());
    }
    let thumb = match &item.thumb {
        Some(path) => Some(upload(wire, path, on, |_, _| {}).await?),
        None => None,
    };
    let name = item.path.file_name().unwrap_or_default().to_string_lossy();
    if item.kind == Kind::File {
        return Ok(tl::types::InputMediaUploadedDocument {
            nosound_video: false,
            force_file: true,
            spoiler: false,
            file,
            thumb,
            mime_type: crate::media::mime(&item.path).into(),
            attributes: vec![
                tl::types::DocumentAttributeImageSize {
                    w: item.width as i32,
                    h: item.height as i32,
                }
                .into(),
                tl::types::DocumentAttributeFilename {
                    file_name: name.into_owned(),
                }
                .into(),
            ],
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        }
        .into());
    }
    let mut attributes = vec![
        tl::types::DocumentAttributeVideo {
            round_message: false,
            supports_streaming: true,
            nosound: false,
            duration: item.duration,
            w: item.width as i32,
            h: item.height as i32,
            preload_prefix_size: None,
            video_start_ts: None,
            video_codec: None,
        }
        .into(),
        tl::types::DocumentAttributeFilename {
            file_name: name.into_owned(),
        }
        .into(),
    ];
    if item.kind == Kind::Animation {
        attributes.push(tl::enums::DocumentAttribute::Animated);
    }
    Ok(tl::types::InputMediaUploadedDocument {
        // Without this Telegram turns a video that has no sound into a GIF.
        nosound_video: item.kind == Kind::Video,
        force_file: false,
        spoiler: false,
        file,
        thumb,
        mime_type: "video/mp4".into(),
        attributes,
        stickers: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }
    .into())
}

/// An album is made of files Telegram has already taken in.
fn stored(media: tl::enums::MessageMedia) -> Option<tl::enums::InputMedia> {
    use tl::enums::{Document, MessageMedia, Photo};
    match media {
        MessageMedia::Photo(m) => match m.photo? {
            Photo::Photo(p) => Some(
                tl::types::InputMediaPhoto {
                    spoiler: false,
                    live_photo: false,
                    id: tl::types::InputPhoto {
                        id: p.id,
                        access_hash: p.access_hash,
                        file_reference: p.file_reference,
                    }
                    .into(),
                    ttl_seconds: None,
                    video: None,
                }
                .into(),
            ),
            Photo::Empty(_) => None,
        },
        MessageMedia::Document(m) => match m.document? {
            Document::Document(d) => Some(
                tl::types::InputMediaDocument {
                    spoiler: false,
                    id: tl::types::InputDocument {
                        id: d.id,
                        access_hash: d.access_hash,
                        file_reference: d.file_reference,
                    }
                    .into(),
                    video_cover: None,
                    video_timestamp: None,
                    ttl_seconds: None,
                    query: None,
                }
                .into(),
            ),
            Document::Empty(_) => None,
        },
        _ => None,
    }
}

/// The number of each post, in the order of the random numbers.
fn posts(updates: &tl::enums::Updates, sent: &[i64]) -> Option<Vec<i32>> {
    let list = match updates {
        tl::enums::Updates::Updates(u) => &u.updates,
        tl::enums::Updates::Combined(u) => &u.updates,
        _ => return None,
    };
    let find = |random: &i64| {
        list.iter().find_map(|u| match u {
            tl::enums::Update::MessageId(m) if m.random_id == *random => Some(m.id),
            _ => None,
        })
    };
    sent.iter().map(find).collect()
}

fn links(caption: &Caption) -> Vec<tl::enums::MessageEntity> {
    let entity = |l: &crate::caption::Link| {
        tl::types::MessageEntityTextUrl {
            offset: l.start as i32,
            length: l.length as i32,
            url: l.url.clone(),
        }
        .into()
    };
    caption.links.iter().map(entity).collect()
}

/// Send one post: a single file or an album. It uploads at once and publishes
/// when its turn has come. `stop` works until the post is
/// being published, and again while Telegram makes us wait with that.
pub async fn send<W: Wire>(
    wire: &W,
    to: &Channel,
    group: &[Ready],
    caption: &Caption,
    stop: &Stop,
    place: &mut Place,
    on: impl Fn(Event) + Sync,
) -> Outcome {
    let one = |file: usize| {
        let on = &on;
        async move {
            let progress = |sent, total| on(Event::Progress { file, sent, total });
            let mut media = media(wire, &group[file], on, progress).await?;
            if group.len() > 1 {
                let taken = patiently(|| wire.store(to, media.clone()), on).await?;
                media = stored(taken).ok_or("Telegram did not take the file")?;
            }
            Ok::<_, String>(tl::types::InputSingleMedia {
                media,
                random_id: random().map_err(|e| e.to_string())?,
                message: if file == 0 { &caption.text } else { "" }.to_string(),
                entities: (file == 0 && !caption.links.is_empty()).then(|| links(caption)),
            })
        }
    };
    // In the order of the album, whichever is done first.
    let uploads = stream::iter(0..group.len()).map(one).buffered(FILES);
    let album: Vec<_> = match stop.or(place.upload(uploads.try_collect())).await {
        None => return Outcome::Stopped,
        Some(Err(e)) => return Outcome::Failed(e),
        Some(Ok(album)) => album,
    };
    let randoms: Vec<i64> = album.iter().map(|m| m.random_id).collect();

    // The last chance to stop before the post may exist.
    if stop.or(place.turn()).await.is_none() {
        return Outcome::Stopped;
    }
    on(Event::Publishing);
    let mut lost = 0; // answers that never came; one of them may have been "yes"
    loop {
        let e = match wire.post(to, &album).await {
            Ok(updates) => {
                let links = posts(&updates, &randoms).unwrap_or_default();
                return Outcome::Sent(links.into_iter().map(|id| to.link(id)).collect());
            }
            // An earlier attempt got through and only its answer was lost.
            Err(e) if e.is("RANDOM_ID_DUPLICATE") => return Outcome::Sent(Vec::new()),
            Err(e) => e,
        };
        let pause = match trouble(&e) {
            Trouble::Refused if lost == 0 => return Outcome::Failed(say(&e)),
            Trouble::Refused => return Outcome::Unsure(say(&e)),
            Trouble::Wait(seconds) => {
                on(Event::Wait(seconds));
                seconds + 1
            }
            Trouble::Passing => {
                lost += 1;
                if lost > TRIES {
                    return Outcome::Unsure(say(&e));
                }
                1 << lost
            }
        };
        let sleep = tokio::time::sleep(Duration::from_secs(pause));
        if stop.or(sleep).await.is_none() {
            return if lost == 0 {
                Outcome::Stopped
            } else {
                Outcome::Unsure(say(&e))
            };
        }
    }
}

impl Account {
    pub async fn send(
        &self,
        to: &Channel,
        group: &[Ready],
        caption: &Caption,
        stop: &Stop,
        place: &mut Place,
        on: impl Fn(Event) + Sync,
    ) -> Outcome {
        send(&self.client, to, group, caption, stop, place, on).await
    }
}

#[cfg(test)]
#[path = "send_tests.rs"]
mod tests;
