use super::super::line::Line;
use super::*;
use grammers_mtsender::RpcError;
use std::path::PathBuf;
use std::sync::Mutex;

/// Telegram that answers `post` by a script and remembers what it was given.
#[derive(Default)]
struct Fake {
    script: Mutex<Vec<&'static str>>,
    parts: Mutex<Vec<(i32, Option<i32>, usize)>>,
    posted: Mutex<Vec<Vec<i64>>>,
    broken_parts: Mutex<u32>,
}

fn rpc(code: i32, name: &str, value: Option<u32>) -> InvocationError {
    InvocationError::Rpc(RpcError {
        code,
        name: name.into(),
        value,
        caused_by: None,
    })
}

impl Wire for Fake {
    async fn part(
        &self,
        _: i64,
        n: i32,
        of: Option<i32>,
        bytes: Vec<u8>,
    ) -> Result<bool, InvocationError> {
        tokio::time::sleep(Duration::from_millis(10)).await;
        let mut broken = self.broken_parts.lock().unwrap();
        if *broken > 0 {
            *broken -= 1;
            return Err(rpc(500, "INTERNAL", None));
        }
        self.parts.lock().unwrap().push((n, of, bytes.len()));
        Ok(true)
    }

    async fn store(
        &self,
        _: &Channel,
        _: tl::enums::InputMedia,
    ) -> Result<tl::enums::MessageMedia, InvocationError> {
        Ok(tl::types::MessageMediaPhoto {
            spoiler: false,
            live_photo: false,
            photo: Some(
                tl::types::Photo {
                    has_stickers: false,
                    id: 1,
                    access_hash: 2,
                    file_reference: vec![],
                    date: 0,
                    sizes: vec![],
                    video_sizes: None,
                    dc_id: 2,
                }
                .into(),
            ),
            ttl_seconds: None,
            video: None,
        }
        .into())
    }

    async fn post(
        &self,
        _: &Channel,
        media: &[tl::types::InputSingleMedia],
    ) -> Result<tl::enums::Updates, InvocationError> {
        let randoms: Vec<i64> = media.iter().map(|m| m.random_id).collect();
        self.posted.lock().unwrap().push(randoms.clone());
        let mut script = self.script.lock().unwrap();
        match if script.is_empty() {
            "ok"
        } else {
            script.remove(0)
        } {
            "lost" => return Err(InvocationError::Dropped("lost")),
            "refused" => return Err(rpc(403, "CHAT_WRITE_FORBIDDEN", None)),
            "duplicate" => return Err(rpc(400, "RANDOM_ID_DUPLICATE", None)),
            "flood" => return Err(rpc(420, "FLOOD_WAIT", Some(60))),
            _ => {}
        }
        // Telegram does not promise the order.
        let updates = randoms.iter().enumerate().rev().map(|(n, random_id)| {
            tl::types::UpdateMessageId {
                id: 10 + n as i32,
                random_id: *random_id,
            }
            .into()
        });
        Ok(tl::types::Updates {
            updates: updates.collect(),
            users: vec![],
            chats: vec![],
            date: 0,
            seq: 0,
        }
        .into())
    }
}

fn channel() -> Channel {
    Channel {
        id: "-1000000000042".into(),
        title: "Test".into(),
        username: String::new(),
        hash: 0,
    }
}

struct File(PathBuf);
impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn file(size: u64) -> File {
    let path = std::env::temp_dir().join(format!("relay-test-{:x}", random().unwrap()));
    std::fs::File::create(&path).unwrap().set_len(size).unwrap();
    File(path)
}

fn photo(file: &File) -> Ready {
    Ready {
        source: file.0.clone(),
        path: file.0.clone(),
        kind: Kind::Photo,
        width: 1,
        height: 1,
        duration: 0.0,
        thumb: None,
    }
}

async fn play(script: &[&'static str], count: usize) -> (Outcome, Fake) {
    let fake = Fake {
        script: Mutex::new(script.to_vec()),
        ..Fake::default()
    };
    let file = file(10);
    let (_switch, stop) = crate::stop::switch();
    let group = vec![photo(&file); count];
    let outcome = send(
        &fake,
        &channel(),
        &group,
        &Caption::default(),
        &stop,
        &mut Line::default().join(),
        |_| {},
    )
    .await;
    (outcome, fake)
}

#[tokio::test(start_paused = true)]
async fn an_album_gets_a_link_for_each_file_in_order() {
    let links = ["https://t.me/c/42/10", "https://t.me/c/42/11"].map(String::from);
    assert_eq!(play(&[], 2).await.0, Outcome::Sent(links.to_vec()));
}

/// The second post is uploaded while the first waits, and published after it.
#[tokio::test(start_paused = true)]
async fn a_post_uploads_ahead_and_waits_for_its_turn() {
    let fake = Fake::default();
    let small = file(10);
    let (_switch, stop) = crate::stop::switch();
    let mut line = Line::default();
    let (ahead, mut place) = (line.join(), line.join());
    let (to, group) = (channel(), [photo(&small)]);
    let caption = Caption::default();
    let sending = send(&fake, &to, &group, &caption, &stop, &mut place, |_| {});
    let watching = async {
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert_eq!(fake.parts.lock().unwrap().len(), 1);
        assert!(fake.posted.lock().unwrap().is_empty());
        drop(ahead);
    };
    let (outcome, ()) = tokio::join!(sending, watching);
    assert!(matches!(outcome, Outcome::Sent(_)));
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_asked_again_with_the_same_number() {
    let (outcome, fake) = play(&["lost", "lost"], 1).await;
    assert!(matches!(outcome, Outcome::Sent(links) if links.len() == 1));
    let posted = fake.posted.lock().unwrap();
    assert_eq!(posted.len(), 3);
    assert!(posted.iter().all(|p| *p == posted[0]));
}

#[tokio::test(start_paused = true)]
async fn a_post_that_got_through_is_not_made_twice() {
    let (outcome, _) = play(&["lost", "duplicate"], 1).await;
    assert_eq!(outcome, Outcome::Sent(vec![]));
}

#[tokio::test(start_paused = true)]
async fn refused_and_unknown_are_told_apart() {
    assert!(matches!(play(&["refused"], 1).await.0, Outcome::Failed(_)));
    assert!(matches!(
        play(&["lost", "refused"], 1).await.0,
        Outcome::Unsure(_)
    ));
    assert!(matches!(play(&["lost"; 9], 1).await.0, Outcome::Unsure(_)));
}

#[tokio::test(start_paused = true)]
async fn a_large_file_goes_in_parts_and_survives_trouble() {
    let fake = Fake::default();
    *fake.broken_parts.lock().unwrap() = 3;
    let file = file(BIG + 1);
    let (_switch, stop) = crate::stop::switch();
    let last = Mutex::new((0, 0));
    let on = |e| {
        if let Event::Progress { sent, total, .. } = e {
            *last.lock().unwrap() = (sent, total);
        }
    };
    let outcome = send(
        &fake,
        &channel(),
        &[photo(&file)],
        &Caption::default(),
        &stop,
        &mut Line::default().join(),
        on,
    )
    .await;
    assert!(matches!(outcome, Outcome::Sent(_)));
    assert_eq!(*last.lock().unwrap(), (BIG + 1, BIG + 1));
    let mut parts = fake.parts.lock().unwrap().clone();
    parts.sort();
    assert_eq!(parts.len(), 21);
    assert_eq!(parts[20], (20, Some(21), 1));
}

#[tokio::test(start_paused = true)]
async fn stopping_an_upload_posts_nothing() {
    let fake = Fake::default();
    let file = file(BIG);
    let (switch, stop) = crate::stop::switch();
    let on = |e| {
        if matches!(e, Event::Progress { sent, .. } if sent > 0) {
            switch.stop();
        }
    };
    let outcome = send(
        &fake,
        &channel(),
        &[photo(&file)],
        &Caption::default(),
        &stop,
        &mut Line::default().join(),
        on,
    )
    .await;
    assert_eq!(outcome, Outcome::Stopped);
    assert!(fake.posted.lock().unwrap().is_empty());
    assert!(fake.parts.lock().unwrap().len() < 20);
}

#[tokio::test(start_paused = true)]
async fn stopping_does_not_wait_out_a_pause_but_lets_a_post_finish() {
    for (script, posts, stopped) in [(vec!["flood"], 1, true), (vec![], 1, false)] {
        let fake = Fake {
            script: Mutex::new(script),
            ..Fake::default()
        };
        let file = file(10);
        let (switch, stop) = crate::stop::switch();
        let on = |e| {
            if matches!(e, Event::Publishing) {
                switch.stop();
            }
        };
        let outcome = send(
            &fake,
            &channel(),
            &[photo(&file)],
            &Caption::default(),
            &stop,
            &mut Line::default().join(),
            on,
        )
        .await;
        assert_eq!(outcome == Outcome::Stopped, stopped);
        assert_eq!(fake.posted.lock().unwrap().len(), posts);
    }
}

#[tokio::test(start_paused = true)]
async fn a_whole_photo_is_a_file_with_its_name_and_type() {
    let file = file(10);
    let path = File(file.0.with_extension("png"));
    std::fs::rename(&file.0, &path.0).unwrap();
    let item = Ready {
        kind: Kind::File,
        ..photo(&path)
    };
    let sent = media(&Fake::default(), &item, &|_| {}, |_, _| {}).await;
    let Ok(tl::enums::InputMedia::UploadedDocument(doc)) = sent else {
        panic!("not a file");
    };
    assert!(doc.force_file);
    assert_eq!(doc.mime_type, "image/png");
    let name = path.0.file_name().unwrap().to_string_lossy().into_owned();
    let name = tl::types::DocumentAttributeFilename { file_name: name };
    assert!(doc.attributes.contains(&name.into()));
}

/// A post of one file is another request than an album; it once lost the links.
#[tokio::test(start_paused = true)]
async fn the_links_are_in_both_kinds_of_posts() {
    let mut caption = Caption::default();
    caption.sources(&[(Kind::Photo, "https://example.com/1")], "en");
    let one = tl::types::InputSingleMedia {
        media: tl::enums::InputMedia::Empty,
        random_id: 1,
        message: caption.text.clone(),
        entities: Some(links(&caption)),
    };
    let sent = single(&channel(), &one);
    assert_eq!(sent.message, "Source");
    let Some([tl::enums::MessageEntity::TextUrl(link)]) = sent.entities.as_deref() else {
        panic!("no link");
    };
    assert_eq!((link.offset, link.length), (0, 6));
    assert_eq!(link.url, "https://example.com/1");
}
