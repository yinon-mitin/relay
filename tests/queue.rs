// The queue end to end: real `relay` processes, a local web server, fake
// gallery-dl and yt-dlp, and a pretended Telegram. Nothing leaves the machine.
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const NO_TOOL: &str = "#!/bin/sh\necho 'ERROR: No suitable extractor' >&2\nexit 1\n";
const STATE: &str = "state/relay";

struct Rig {
    root: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Rig {
    fn new(mode: &str) -> Rig {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("relay-queue-{}-{n}", std::process::id()));
        for dir in ["bin", STATE, "home", "own"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let rig = Rig { root };
        rig.tool("gallery-dl", "#!/bin/sh\nexit 64\n");
        rig.tool("yt-dlp", NO_TOOL);
        rig.tool("omarchy-notification-send", "#!/bin/sh\n");
        rig.mode(mode);
        let channel = |id: &str, title: &str| json!({"id": id, "title": title, "hash": 1});
        let list = json!([channel("-1001", "One"), channel("-1002", "Two")]);
        std::fs::write(rig.root.join(STATE).join("channels.json"), list.to_string()).unwrap();
        rig.ok(&["config", "--channel", "-1001"]);
        rig
    }

    /// Installed by another process: a file this one has open for writing can
    /// leak into a child another test is starting, and then "text file busy"
    /// keeps the tool from running.
    fn tool(&self, name: &str, body: &str) {
        let draft = self.root.join(format!("{name}.draft"));
        std::fs::write(&draft, body).unwrap();
        let done = Command::new("install")
            .arg("-m755")
            .args([draft, self.root.join("bin").join(name)])
            .status();
        assert!(done.unwrap().success());
    }

    /// The language of the desktop.
    fn language(&self, code: &str) {
        let dir = self.root.join("home/.config/omarchy");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("language"), code).unwrap();
    }

    fn mode(&self, mode: &str) {
        std::fs::write(self.root.join("mode"), mode).unwrap();
    }

    /// A gallery-dl that lists these files.
    fn gallery(&self, urls: &[String]) {
        let mut messages = vec![json!([2, {"title": "Trip"}])];
        messages.extend(urls.iter().map(|u| json!([3, u, {}])));
        self.listing(&json!(messages));
    }

    fn listing(&self, messages: &Value) {
        std::fs::write(self.root.join("bin/list.json"), messages.to_string()).unwrap();
        self.tool(
            "gallery-dl",
            "#!/bin/sh\ncat \"$(dirname \"$0\")/list.json\"\n",
        );
    }

    fn cmd_of(&self, program: &std::path::Path) -> Command {
        let path = std::env::var("PATH").unwrap_or_default();
        let mut cmd = Command::new(program);
        cmd.env(
            "PATH",
            format!("{}:{path}", self.root.join("bin").display()),
        )
        .env("HOME", self.root.join("home"))
        .env("XDG_STATE_HOME", self.root.join("state"))
        .env("XDG_DOWNLOAD_DIR", self.root.join("downloads"))
        .env_remove("RELAY_STATE")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("OMARCHY_LANGUAGE_FILE")
        .env("RELAY_PRETEND", &self.root)
        // The test runs the worker itself, so it knows when it has ended.
        .env("RELAY_NO_WORKER", "1")
        .env("RELAY_SPLIT", "40")
        .env("RELAY_FREE_MIN", "0");
        cmd
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = self.cmd_of(env!("CARGO_BIN_EXE_relay").as_ref());
        cmd.args(args);
        cmd
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.cmd(args).output().unwrap();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {errors}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn refused(&self, args: &[&str]) -> String {
        let out: Output = self.cmd(args).output().unwrap();
        assert!(!out.status.success(), "{args:?} was accepted");
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    fn feed(&self, args: &[&str], text: &str) -> String {
        let mut child = self
            .cmd(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {errors}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn state(&self, path: &str) -> PathBuf {
        self.root.join(STATE).join(path)
    }

    /// A preview that was made `hours` ago.
    fn thumb(&self, name: &str, hours: u64) -> String {
        let path = self.state("thumbs").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "x").unwrap();
        let made = std::time::SystemTime::now() - Duration::from_secs(hours * 3600);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(made).unwrap();
        path.to_string_lossy().into_owned()
    }

    /// A record of something sent `days` ago, with its preview.
    fn old_record(&self, name: &str, days: u64, post: &str) -> Value {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        json!({
            "at": now.as_secs() - days * 86400, "name": name, "sha256": format!("sum-{name}"),
            "keys": [format!("https://example.com/{name}")], "channel": "-1001",
            "thumb": self.thumb(&format!("{name}.jpg"), 48), "post": post,
        })
    }

    fn write_history(&self, records: &[Value], tail: &str) {
        let lines: String = records.iter().map(|r| format!("{r}\n")).collect();
        std::fs::write(self.state("history.jsonl"), lines + tail).unwrap();
    }

    fn names(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.state("history.jsonl")).unwrap_or_default();
        text.lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect()
    }

    fn work(&self) {
        self.ok(&["run"]);
    }

    fn jobs(&self) -> Vec<Value> {
        let all: Value = serde_json::from_str(&self.ok(&["list"])).unwrap();
        all["jobs"].as_array().unwrap().clone()
    }

    /// The newest job that is not the tray.
    fn job(&self) -> Value {
        let mut jobs = self.jobs().into_iter();
        jobs.find(|j| j["id"] != "tray").unwrap_or_default()
    }

    fn tray(&self) -> Vec<Value> {
        let mut jobs = self.jobs().into_iter();
        let tray = jobs.find(|j| j["id"] == "tray");
        tray.map_or(Vec::new(), |t| t["items"].as_array().unwrap().clone())
    }

    fn tray_ids(&self) -> Vec<String> {
        let id = |i: &Value| i["id"].as_str().unwrap().to_string();
        self.tray().iter().map(id).collect()
    }

    fn items(&self) -> Vec<String> {
        let status = |i: &Value| i["status"].as_str().unwrap().to_string();
        let job = self.job();
        job["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(status)
            .collect()
    }

    fn lines(&self, file: &str) -> Vec<Value> {
        let text = std::fs::read_to_string(self.root.join(file)).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn history(&self) -> Vec<Value> {
        self.lines(&format!("{STATE}/history.jsonl"))
    }

    fn posted(&self) -> Vec<Value> {
        self.lines("posted")
    }

    /// The names of the files in each post.
    fn posts(&self) -> Vec<Vec<String>> {
        let names = |p: &Value| serde_json::from_value(p["files"].clone()).unwrap();
        self.posted().iter().map(names).collect()
    }

    /// What is downloaded and waits.
    fn staged(&self) -> Vec<PathBuf> {
        fn walk(dir: PathBuf, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    walk(e.path(), out)
                } else {
                    out.push(e.path())
                }
            }
        }
        let mut out = Vec::new();
        walk(self.root.join(STATE).join("files"), &mut out);
        out
    }

    /// Files "from the computer", in the tray and ready.
    fn own(&self, names: &[&str], album: bool) -> Vec<String> {
        let mut args = vec!["put".to_string()];
        for name in names {
            let path = self.root.join("own").join(name);
            std::fs::write(&path, picture(name)).unwrap();
            args.push(path.to_string_lossy().into_owned());
        }
        if album {
            args.push("--album".into());
        }
        self.ok(&args.iter().map(String::as_str).collect::<Vec<_>>());
        self.work();
        self.tray_ids()
    }

    /// Start the worker and wait until the queue looks right.
    fn work_until(&self, what: &str, ready: impl Fn(&Value) -> bool) -> Child {
        let worker = self
            .cmd(&["run"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        wait(what, || ready(&self.job()));
        worker
    }

    fn browser(&self, request: Value) -> Value {
        let host = self.root.join("bin/relay-host");
        let _ = std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_relay"), &host);
        let mut child = self
            .cmd_of(&host)
            .arg("chrome-extension://x/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let text = json!({"req": 5, "add": request}).to_string();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(&(text.len() as u32).to_le_bytes()).unwrap();
        stdin.write_all(text.as_bytes()).unwrap();
        drop(stdin);
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        serde_json::from_slice(&out.stdout[4..]).unwrap()
    }
}

fn wait(what: &str, mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A small picture that is different for every name.
fn picture(name: &str) -> Vec<u8> {
    static PNG: OnceLock<Vec<u8>> = OnceLock::new();
    let png = PNG.get_or_init(|| {
        let args =
            "-loglevel error -f lavfi -i testsrc=s=64x48 -frames:v 1 -f image2pipe -c:v png -";
        let out = Command::new("ffmpeg").args(args.split(' ')).output();
        out.unwrap().stdout
    });
    [png, name.as_bytes()].concat()
}

/// `/x.png` is a picture with its own content, `/post` a page about `/x.png`,
/// `/wall` a page where a file should be. Counts requests.
struct Web {
    base: String,
    asked: Arc<AtomicUsize>,
}

impl Web {
    fn new() -> Web {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                count.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let mut head = [0; 4096];
                    let n = stream.read(&mut head).unwrap_or(0);
                    let head = String::from_utf8_lossy(&head[..n]).into_owned();
                    let path = head.split(' ').nth(1).unwrap_or("/");
                    if path.contains("slow") {
                        std::thread::sleep(Duration::from_millis(600));
                    }
                    // `/parts.png` can be had in parts, `/lame.png` only says so.
                    if path.contains("parts") || path.contains("lame") {
                        let body = picture(path);
                        let range = head.lines().find_map(|l| l.strip_prefix("range: bytes="));
                        let range = range.filter(|_| path.contains("parts")).map(|r| {
                            let (from, to) = r.trim().split_once('-').unwrap();
                            (from.parse::<usize>().unwrap(), to.parse::<usize>().unwrap())
                        });
                        let (from, to) = range.unwrap_or((0, body.len() - 1));
                        let status = match range {
                            Some(_) => format!(
                                "206 Partial Content\r\nContent-Range: bytes {from}-{to}/{}",
                                body.len()
                            ),
                            None => "200 OK".into(),
                        };
                        let head = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: image/png\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            to - from + 1
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body[from..=to]);
                        return;
                    }
                    let (kind, body) = if path.starts_with("/post") {
                        let page = b"<meta property='og:image' content='/x.png'>";
                        ("text/html", page.to_vec())
                    } else if path.starts_with("/wall") {
                        ("text/html", b"<html>sign in</html>".to_vec())
                    } else {
                        ("image/png", picture(path))
                    };
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                });
            }
        });
        Web { base, asked }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }

    fn urls(&self, n: usize) -> Vec<String> {
        (0..n).map(|n| self.url(&format!("{n}.png"))).collect()
    }
}

// ---- From the web straight to the channel ----------------------------------

#[test]
fn a_post_is_sent_recorded_and_deleted() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["add", &web.url("post")]);
    rig.work();
    assert_eq!(rig.job()["status"], "done");
    assert_eq!(rig.items(), ["sent"]);
    assert_eq!(rig.history().len(), 1);
    assert_eq!(rig.history()[0]["channel_title"], "One");
    assert!(rig.staged().is_empty(), "{:?}", rig.staged());
    let thumb = rig.job()["items"][0]["thumb"].as_str().unwrap().to_string();
    assert!(PathBuf::from(thumb).is_file());
}

#[test]
fn a_refused_post_keeps_the_original_for_another_try() {
    let (rig, web) = (Rig::new("failed"), Web::new());
    let id = rig.ok(&["add", &web.url("post")]);
    rig.work();
    assert_eq!(rig.items(), ["error"]);
    assert_eq!((rig.staged().len(), rig.history().len()), (1, 0));
    rig.mode("ok");
    rig.ok(&["retry", &id]);
    rig.work();
    assert_eq!(rig.items(), ["sent"]);
}

#[test]
fn a_post_with_an_unknown_outcome_is_not_repeated_without_asking() {
    for mode in ["unsure", "crash"] {
        let (rig, web) = (Rig::new(mode), Web::new());
        let id = rig.ok(&["add", &web.url("post")]);
        let _ = rig.cmd(&["run"]).output(); // the worker dies in "crash"
        rig.mode("ok");
        rig.work();
        assert_eq!(rig.items(), ["unsure"], "{mode}");
        assert_eq!((rig.posted().len(), rig.staged().len()), (0, 1));
        rig.refused(&["retry", &id]);
        rig.ok(&["settle", &id, "0001"]);
        assert_eq!((rig.items(), rig.history().len()), (vec!["sent".into()], 1));
        assert!(rig.staged().is_empty());
    }
}

#[test]
fn without_a_login_or_a_channel_the_job_waits() {
    let (rig, web) = (Rig::new("login"), Web::new());
    let id = rig.ok(&["add", &web.url("post")]);
    rig.work();
    assert_eq!(rig.job()["status"], "paused");
    assert_eq!(rig.job()["error"], "Log in to Telegram first");
    assert_eq!(rig.items(), ["ready"]);
    rig.mode("ok");
    rig.ok(&["resume", &id]);
    rig.work();
    assert_eq!(rig.items(), ["sent"]);
}

#[test]
fn a_repeated_post_asks_first() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["add", &web.url("post")]);
    rig.work();
    // Another address, the same picture: known by its content.
    let id = rig.ok(&["add", &web.url("post?again")]);
    rig.work();
    assert_eq!(rig.job()["question"], "repeat");
    assert_eq!(rig.history().len(), 1);
    rig.ok(&["confirm", &id]);
    rig.work();
    assert_eq!((rig.items(), rig.history().len()), (vec!["sent".into()], 2));
}

#[test]
fn a_gallery_waits_for_consent_goes_out_in_tens_and_skips_what_was_sent() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.gallery(&web.urls(1));
    rig.ok(&["add", &web.url("first")]);
    rig.work();
    rig.gallery(&web.urls(13));
    let id = rig.ok(&["add", &web.url("album")]);
    rig.work();
    let job = rig.job();
    assert_eq!((&job["found"], &job["known"]), (&json!(13), &json!(1)));
    assert_eq!(rig.posts().len(), 1, "nothing is sent before the answer");
    rig.ok(&["confirm", &id]);
    rig.work();
    assert_eq!(rig.job()["status"], "done", "{:#}", rig.job());
    assert_eq!(rig.items().iter().filter(|s| *s == "sent").count(), 12);
    assert!(rig.posts().iter().all(|p| p.len() <= 10));
    assert!(rig.staged().is_empty());
}

#[test]
fn only_the_picked_part_of_a_gallery_is_sent() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.gallery(&web.urls(5));
    let id = rig.ok(&["add", &web.url("album")]);
    rig.work();
    rig.ok(&["confirm", &id, "0002", "0004"]);
    rig.work();
    assert_eq!(rig.posts(), [["1.png", "3.png"]]);
}

#[test]
fn a_full_staging_area_sends_before_it_downloads_more() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.gallery(&web.urls(6));
    let id = rig.ok(&["add", &web.url("album")]);
    rig.work();
    rig.ok(&["confirm", &id]);
    let done = rig.cmd(&["run"]).env("RELAY_STAGE_MAX", "1").status();
    assert!(done.unwrap().success());
    assert_eq!(rig.job()["status"], "done");
    assert!(rig.posts().len() > 1, "sent in parts: {:?}", rig.posts());
}

#[test]
fn no_free_space_pauses_instead_of_filling_the_disk() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["add", &web.url("post")]);
    let full = u64::MAX.to_string();
    let done = rig.cmd(&["run"]).env("RELAY_FREE_MIN", full).status();
    assert!(done.unwrap().success());
    assert_eq!(rig.job()["status"], "paused");
    assert!(rig.job()["error"].as_str().unwrap().contains("disk space"));
}

#[test]
fn a_sign_in_page_is_not_saved_as_a_picture() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.gallery(&[web.url("wall.png")]);
    let id = rig.ok(&["add", &web.url("post")]);
    rig.work();
    assert_eq!(rig.items(), ["error"]);
    let error = rig.job()["error"].as_str().unwrap().to_string();
    assert!(error.contains("page instead of a file"), "{error}");
    assert!(rig.staged().is_empty() && rig.posts().is_empty());
    rig.ok(&["remove", &id]);
    assert!(rig.job().is_null());
}

#[test]
fn a_broken_off_listing_asks_and_can_be_read_again() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.listing(&json!([[3, web.url("1.png"), {}], [-1, {"message": "404 Not Found"}]]));
    let id = rig.ok(&["add", &web.url("album")]);
    rig.work();
    assert_eq!(rig.job()["question"], "partial");
    assert!(rig.posts().is_empty());
    rig.gallery(&web.urls(2));
    rig.ok(&["retry", &id]);
    rig.work();
    assert_eq!(rig.job()["question"], "many");
    assert_eq!(rig.job()["found"], 2);
}

#[test]
fn the_channel_is_fixed_when_the_page_is_added() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["add", &web.url("post")]);
    rig.ok(&["config", "--channel", "-1002"]);
    rig.work();
    assert_eq!(rig.posted()[0]["channel"], "-1001");
    // The other channel does not have it yet.
    rig.ok(&["add", &web.url("post")]);
    rig.work();
    assert_eq!(rig.posted()[1]["channel"], "-1002");
    rig.refused(&["config", "--channel", "-5"]);
}

#[test]
fn the_source_goes_under_the_post_when_asked() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["config", "--caption-source", "on"]);
    rig.ok(&["add", &web.url("post")]);
    rig.work();
    assert_eq!(rig.posted()[0]["caption"], "Source");
    assert_eq!(rig.posted()[0]["links"], json!([web.url("post")]));
}

#[test]
fn an_album_from_several_pages_links_to_each() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["config", "--caption-source", "on"]);
    rig.language("ru\n");
    let posts = [web.url("post?1"), web.url("post?2")];
    rig.browser(json!({"page": web.url("listing"), "title": "Author", "posts": posts}));
    let id = rig.job()["id"].as_str().unwrap().to_string();
    rig.ok(&["confirm", &id]);
    rig.work();
    assert_eq!(rig.posted()[0]["caption"], "Фото 1 - Фото 2");
    assert_eq!(rig.posted()[0]["links"], json!(posts));
}

/// Once the codec was asked for first, and sites with many versions gave 360p.
#[test]
fn the_largest_version_of_a_video_is_asked_for() {
    let rig = Rig::new("ok");
    rig.tool(
        "yt-dlp",
        "#!/bin/sh\ncase \"$*\" in *--paths*) echo \"$*\" > \"$(dirname \"$0\")/asked\"; exit 1;; *) echo '{\"title\":\"Film\",\"id\":\"1\"}';; esac\n",
    );
    rig.ok(&["add", "http://127.0.0.1:9/v"]);
    rig.work();
    let asked = std::fs::read_to_string(rig.root.join("bin/asked")).unwrap();
    assert!(asked.contains("--format-sort res,"), "{asked}");
}

// ---- The browser -----------------------------------------------------------

#[test]
fn the_browser_hands_over_a_listing_with_previews() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    let reply = rig.browser(json!({
        "page": web.url("listing"), "title": "Author",
        "posts": [{"url": web.url("post?1"), "preview": web.url("small.png")},
            web.url("post?1"), "javascript:alert(1)", web.url("post?2")]}));
    assert_eq!((&reply["ok"], &reply["req"]), (&json!(true), &json!(5)));
    assert_eq!(rig.job()["found"], 2);
    assert_eq!(rig.job()["status"], "confirm");
    rig.work();
    let item = &rig.job()["items"][0];
    assert!(PathBuf::from(item["thumb"].as_str().unwrap()).is_file());
    assert_eq!(item["status"], "waiting", "a question is not an answer");
    assert_eq!(web.asked.load(Ordering::SeqCst), 1);
    let bad = rig.browser(json!({"page": "file:///etc/passwd"}));
    assert_eq!(bad["ok"], false);
}

#[test]
fn two_pictures_picked_on_one_page_are_not_a_repeat() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    for picture in ["a.png", "b.png"] {
        rig.browser(json!({
            "page": web.url("post"), "media": [web.url(picture)], "exact": true}));
        rig.work();
        assert_eq!(rig.items(), ["sent"], "{picture}");
    }
    assert_eq!(rig.history().len(), 2);
}

#[test]
fn a_worker_starts_on_its_own() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    let mut add = rig.cmd(&["add", &web.url("post")]);
    assert!(
        add.env_remove("RELAY_NO_WORKER")
            .status()
            .unwrap()
            .success()
    );
    wait("the worker finishes", || rig.job()["status"] == "done");
}

// ---- The tray --------------------------------------------------------------

#[test]
fn collected_pages_wait_until_albums_are_made_of_them() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["config", "--collect", "on"]);
    rig.ok(&["add", &web.url("post")]);
    rig.work();
    rig.gallery(&web.urls(3));
    let id = rig.ok(&["add", &web.url("album")]);
    rig.work();
    assert_eq!(rig.tray().len(), 1, "a gallery still asks");
    rig.ok(&["confirm", &id]);
    rig.work();
    assert!(rig.job().is_null() && rig.posts().is_empty());
    assert_eq!(rig.tray().len(), 4);
    assert_eq!(rig.staged().len(), 4);

    let ids = rig.tray_ids();
    // In the order they were picked, across sources.
    rig.ok(&["tray", "album", &ids[3], &ids[0]]);
    rig.ok(&["tray", "send"]);
    rig.work();
    assert_eq!(
        rig.posts(),
        [vec!["2.png", "x.png"], vec!["0.png"], vec!["1.png"]]
    );
    assert!(rig.tray().is_empty() && rig.staged().is_empty());
    let history = rig.history();
    assert_eq!(history[0]["post"], history[1]["post"]);
    assert_ne!(history[1]["post"], history[2]["post"]);
}

#[test]
fn own_files_are_sent_and_never_deleted() {
    let rig = Rig::new("ok");
    let ids = rig.own(&["a.png", "b.png"], false);
    assert_eq!(rig.tray()[0]["status"], "ready");
    assert_eq!(rig.tray()[0]["width"], 64);
    rig.ok(&["tray", "send", &ids[1]]);
    rig.work();
    assert_eq!(rig.posts(), [["b.png"]]);
    rig.ok(&["tray", "drop", &ids[0]]);
    assert!(rig.tray().is_empty());
    for name in ["a.png", "b.png"] {
        assert!(rig.root.join("own").join(name).is_file(), "{name}");
    }
    let text = rig.root.join("own/notes.txt");
    std::fs::write(&text, "x").unwrap();
    rig.refused(&["put", text.to_str().unwrap()]);
    // A folder with something else in it.
    let folder = rig.root.join("own");
    assert_eq!(
        rig.ok(&["put", folder.to_str().unwrap()]),
        r#"{"added":2,"skipped":1}"#
    );
}

#[test]
fn dropped_files_become_albums_of_ten_and_the_same_file_is_taken_once() {
    let rig = Rig::new("ok");
    let names: Vec<String> = (0..11).map(|n| format!("{n:02}.png")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    rig.own(&names, true);
    assert_eq!(rig.own(&names[..2], false).len(), 11);
    rig.ok(&["tray", "send"]);
    rig.work();
    let sizes: Vec<usize> = rig.posts().iter().map(Vec::len).collect();
    assert_eq!(sizes, [10, 1]);
}

#[test]
fn large_photos_go_as_files_of_their_own_when_asked() {
    let rig = Rig::new("ok");
    let ids = rig.own(&["a.png", "b.png"], false);
    let large = rig.root.join("own/large.png");
    let made = Command::new("ffmpeg")
        .args("-y -nostdin -loglevel error -f lavfi -i testsrc=s=3000x2000 -frames:v 1".split(' '))
        .arg(&large)
        .status();
    assert!(made.unwrap().success());
    rig.ok(&["put", large.to_str().unwrap()]);
    rig.work();
    let big = rig.tray_ids()[2].clone();
    rig.ok(&["tray", "album", &ids[0], &big, &ids[1]]);
    rig.ok(&["config", "--photo-files", "on"]);
    rig.ok(&["tray", "send"]);
    rig.work();
    assert_eq!(rig.posts(), [vec!["a.png", "b.png"], vec!["large.png"]]);
    let as_files: Vec<Value> = rig.posted().iter().map(|p| p["as_files"].clone()).collect();
    assert_eq!(as_files, [json!(false), json!(true)]);
    assert!(large.is_file());
}

#[test]
fn an_album_has_one_text_and_can_be_taken_apart() {
    let rig = Rig::new("ok");
    let ids = rig.own(&["a.png", "b.png", "c.png"], false);
    let caption = |item: &str, text: &str| {
        let mut cmd = rig.cmd(&["tray", "caption", item]);
        let mut child = cmd.stdin(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(text.as_bytes()).unwrap();
        drop(stdin);
        assert!(child.wait().unwrap().success());
    };
    rig.ok(&["tray", "album", &ids[2], &ids[0]]);
    assert_eq!(rig.tray_ids(), [&*ids[2], &*ids[0], &*ids[1]]);
    caption(&ids[0], "Two\nlines\n");
    rig.ok(&["tray", "send", &ids[0]]);
    rig.work();
    assert_eq!(rig.posts(), [["c.png", "a.png"]], "the whole album goes");
    assert_eq!(rig.posted()[0]["caption"], "Two\nlines");

    let ids = rig.own(&["a.png", "b.png", "c.png"], false);
    rig.refused(&["tray", "album", &ids[0]]);
    rig.ok(&["tray", "album", &ids[0], &ids[1]]);
    rig.ok(&["tray", "drop", &ids[0]]);
    assert_eq!(rig.tray()[0]["album"], "", "one file is no album");
}

#[test]
fn a_broken_file_holds_back_its_album_but_not_the_others() {
    let rig = Rig::new("ok");
    let ids = rig.own(&["a.png", "b.png", "c.png"], false);
    rig.ok(&["tray", "album", &ids[0], &ids[1]]);
    std::fs::write(rig.root.join("own/b.png"), "").unwrap();
    rig.ok(&["tray", "send"]);
    rig.work();
    assert_eq!(rig.posts(), [["c.png"]]);
    assert_eq!(rig.items(), ["error", "error", "sent"]);
    let job = rig.job();
    let id = job["id"].as_str().unwrap();
    std::fs::write(rig.root.join("own/b.png"), picture("again")).unwrap();
    rig.ok(&["retry", id, "0001"]);
    rig.work();
    assert_eq!(rig.posts()[1], ["a.png", "b.png"]);
}

#[test]
fn saving_from_the_tray_puts_the_file_in_downloads() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["add", "--collect", &web.url("post")]);
    rig.work();
    rig.ok(&["tray", "save", &rig.tray_ids()[0]]);
    assert!(rig.root.join("downloads/Relay/x.png").is_file());
    assert!(rig.tray().is_empty() && rig.staged().is_empty());
}

// ---- Stopping --------------------------------------------------------------

/// The address of a file that never ends, and how much of it was taken.
fn endless() -> (String, Arc<AtomicUsize>) {
    let taken = Arc::new(AtomicUsize::new(0));
    let count = taken.clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/film.mp4", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let count = count.clone();
            std::thread::spawn(move || {
                let _ = stream.read(&mut [0; 4096]);
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 900000000\r\n\r\n",
                );
                while stream.write_all(&[7; 4096]).is_ok() {
                    count.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
        }
    });
    (url, taken)
}

fn quiet(taken: &AtomicUsize) -> bool {
    // The write under way when the connection closed still counts.
    std::thread::sleep(Duration::from_millis(200));
    let after = taken.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(500));
    taken.load(Ordering::SeqCst) == after
}

#[test]
fn stopping_a_download_closes_the_connection_and_leaves_nothing() {
    let rig = Rig::new("ok");
    let (url, taken) = endless();
    rig.gallery(std::slice::from_ref(&url));
    let id = rig.ok(&["add", "http://127.0.0.1:9/film"]);
    let some = |i: &Value| i["bytes"].as_u64().unwrap_or(0) > 0;
    let mut worker = rig.work_until("bytes arrive", |j| some(&j["items"][0]));
    rig.ok(&["stop", &id]);
    worker.wait().unwrap();
    assert!(quiet(&taken), "still downloading");
    assert_eq!(rig.job()["status"], "stopped");
    assert_eq!(rig.items(), ["waiting"]);
    assert!(rig.staged().is_empty() && rig.posts().is_empty());

    // The same for a file taken out of the tray.
    rig.ok(&["remove", &id]);
    rig.ok(&["add", "--collect", "http://127.0.0.1:9/film"]);
    let mut worker = rig.work_until("in the tray", |_| rig.tray().first().is_some_and(some));
    rig.ok(&["tray", "drop", &rig.tray_ids()[0]]);
    worker.wait().unwrap();
    assert!(quiet(&taken), "still downloading");
    assert!(rig.tray().is_empty() && rig.staged().is_empty());
}

#[test]
fn stopping_a_download_kills_the_tool_and_its_children() {
    let rig = Rig::new("ok");
    // Like yt-dlp with ffmpeg: a child that goes on by itself.
    rig.tool(
        "yt-dlp",
        "#!/bin/sh\nhere=$(dirname \"$0\")\ncase \"$*\" in *--paths*) ;; *) echo '{\"title\":\"Film\",\"id\":\"1\"}'; exit;; esac\n(sleep 3; touch \"$here/survived\") &\nprintf 'P\\t5\\t9\\n'\nwait\n",
    );
    let id = rig.ok(&["add", "http://127.0.0.1:9/v"]);
    let mut worker = rig.work_until("the tool runs", |j| j["items"][0]["bytes"] == 5);
    rig.ok(&["stop", &id]);
    worker.wait().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert!(!rig.root.join("bin/survived").exists());
    assert_eq!(rig.job()["status"], "stopped");
}

#[test]
fn stopping_an_upload_posts_nothing_and_deletes_the_file() {
    let (rig, web) = (Rig::new("upload"), Web::new());
    let id = rig.ok(&["add", &web.url("post")]);
    let mut worker = rig.work_until("the upload runs", |j| j["items"][0]["total"] == 9);
    rig.ok(&["stop", &id]);
    worker.wait().unwrap();
    assert_eq!((rig.posted().len(), rig.history().len()), (0, 0));
    assert_eq!(rig.items(), ["waiting"]);
    assert!(rig.staged().is_empty(), "{:?}", rig.staged());

    rig.mode("ok");
    rig.ok(&["resume", &id]);
    rig.work();
    assert_eq!(rig.items(), ["sent"]);
}

#[test]
fn pausing_an_upload_keeps_the_file_for_later() {
    let (rig, web) = (Rig::new("upload"), Web::new());
    rig.ok(&["add", &web.url("post")]);
    let mut worker = rig.work_until("the upload runs", |j| j["items"][0]["total"] == 9);
    rig.ok(&["pause"]);
    worker.wait().unwrap();
    assert_eq!(rig.items(), ["ready"]);
    assert_eq!((rig.posted().len(), rig.staged().len()), (0, 1));
}

/// Cutting a post off in the middle would leave its outcome unknown.
#[test]
fn stopping_lets_the_post_being_published_finish_and_returns_the_rest() {
    let rig = Rig::new("second");
    rig.own(&["a.png", "b.png"], false);
    rig.ok(&["tray", "send"]);
    let mut worker = rig.work_until("publishing", |j| j["items"][0]["publishing"] == true);
    rig.ok(&["stop", rig.job()["id"].as_str().unwrap()]);
    worker.wait().unwrap();
    assert_eq!(rig.posts(), [["a.png"]]);
    assert_eq!(
        (rig.items(), rig.job()["status"].clone()),
        (vec!["sent".into()], json!("done"))
    );
    assert_eq!(rig.tray().len(), 1);
    assert_eq!(rig.tray()[0]["name"], "b.png");
    assert_eq!(rig.tray()[0]["status"], "ready");
}

#[test]
fn stopping_does_not_wait_out_a_pause_telegram_asked_for() {
    let (rig, web) = (Rig::new("flood"), Web::new());
    let id = rig.ok(&["add", &web.url("post")]);
    let waits = |j: &Value| j["wait_until"].as_u64().unwrap_or(0) > 0;
    let mut worker = rig.work_until("Telegram asks to wait", waits);
    let begun = Instant::now();
    rig.ok(&["stop", &id]);
    worker.wait().unwrap();
    assert!(begun.elapsed() < Duration::from_secs(10));
    assert_eq!(
        (rig.items(), rig.posted().len()),
        (vec!["waiting".into()], 0)
    );
}

/// The key pressed on a list, then "all following pages": the first request
/// must not swallow the second.
#[test]
fn the_rest_of_a_list_can_follow_its_open_page() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    let posts: Vec<String> = (1..=4).map(|n| web.url(&format!("post?{n}"))).collect();
    let ask = |posts: &[String]| {
        rig.browser(json!({"page": web.url("listing"), "title": "Author", "posts": posts}));
        let jobs: Value = serde_json::from_str(&rig.ok(&["list"])).unwrap();
        let found = |j: &Value| j["found"].as_u64().unwrap_or(0);
        let mut counts: Vec<u64> = jobs["jobs"].as_array().unwrap().iter().map(found).collect();
        counts.retain(|n| *n > 0);
        counts
    };
    assert_eq!(ask(&posts[..2]), [2]);
    assert_eq!(ask(&posts[..2]), [2], "pressed twice is one request");
    assert_eq!(ask(&posts), [4, 2]);
}

#[test]
fn a_list_that_waits_for_an_answer_follows_the_chosen_channel() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.gallery(&web.urls(1));
    rig.ok(&["add", &web.url("first")]);
    rig.work();
    rig.gallery(&web.urls(3));
    // Changed while the question is open, and while the page is being read.
    for (page, late) in [("album", true), ("again", false)] {
        rig.ok(&["config", "--channel", "-1001"]);
        let id = rig.ok(&["add", &web.url(page)]);
        if late {
            rig.work();
            assert_eq!(rig.job()["known"], 1);
        }
        rig.ok(&["config", "--channel", "-1002"]);
        rig.work();
        let job = rig.job();
        assert_eq!(job["channel_title"], "Two");
        assert_eq!(job["known"], if late { 0 } else { 3 }, "asked anew");
        if late {
            rig.ok(&["confirm", &id]);
            rig.work();
            let post = rig.posted().pop().unwrap();
            assert_eq!(post["channel"], "-1002");
            assert_eq!(post["files"].as_array().unwrap().len(), 3);
        }
    }
}

/// Asked about a repeat, the user chooses a channel that does not have it.
#[test]
fn a_repeat_in_one_channel_is_new_in_another() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["add", &web.url("post")]);
    rig.work();
    let id = rig.ok(&["add", &web.url("post")]);
    rig.work();
    assert_eq!(rig.job()["question"], "repeat");
    rig.ok(&["config", "--channel", "-1002"]);
    assert_eq!(
        (&rig.job()["question"], &rig.job()["known"]),
        (&json!("many"), &json!(0))
    );
    rig.ok(&["confirm", &id]);
    rig.work();
    assert_eq!(rig.posted()[1]["channel"], "-1002");
}

// ---- Several at a time -----------------------------------------------------

#[test]
fn a_large_file_comes_in_parts_when_the_site_can_do_that() {
    for (name, requests) in [("parts.png", 4), ("lame.png", 4)] {
        let (rig, web) = (Rig::new("ok"), Web::new());
        rig.gallery(&[web.url(name)]);
        rig.ok(&["add", "--collect", &web.url("album")]);
        rig.work();
        let staged = rig.staged();
        assert_eq!(staged.len(), 1, "{name}");
        assert_eq!(
            std::fs::read(&staged[0]).unwrap(),
            picture(&format!("/{name}"))
        );
        assert_eq!(web.asked.load(Ordering::SeqCst), requests, "{name}");
    }
}

/// The first file is the last to arrive, and the first post takes the longest
/// to upload; the channel shows them as the list does.
#[test]
fn posts_keep_the_order_of_the_list() {
    let (rig, web) = (Rig::new("backwards"), Web::new());
    let mut urls = web.urls(23);
    urls[0] = web.url("slow.png");
    rig.gallery(&urls);
    let id = rig.ok(&["add", &web.url("album")]);
    rig.work();
    rig.ok(&["confirm", &id]);
    rig.work();
    let names: Vec<String> = rig.posts().concat();
    let wanted: Vec<_> = urls.iter().map(|u| u.rsplit('/').next().unwrap()).collect();
    assert_eq!(names, wanted);
    assert!(rig.items().iter().all(|s| s == "sent"));
    assert_eq!(rig.history().len(), 23);
}

#[test]
fn separate_posts_from_the_grid_keep_their_order() {
    let rig = Rig::new("backwards");
    let names = ["a.png", "b.png", "c.png", "d.png", "e.png"];
    rig.own(&names, false);
    rig.ok(&["tray", "send"]);
    rig.work();
    assert_eq!(rig.posts(), names.map(|n| [n]));
}

/// Two posts are uploading; both go back, neither is published.
#[test]
fn stopping_ends_every_upload_under_way() {
    let rig = Rig::new("upload");
    rig.own(&["a.png", "b.png", "c.png"], false);
    rig.ok(&["tray", "send"]);
    let mut worker = rig.work_until("two uploads", |j| {
        (0..2).all(|n| j["items"][n]["total"] == 9)
    });
    rig.ok(&["stop", rig.job()["id"].as_str().unwrap()]);
    worker.wait().unwrap();
    assert_eq!((rig.posted().len(), rig.tray().len()), (0, 3));
    assert!(rig.tray().iter().all(|i| i["status"] == "ready"));
}

// ---- The history -----------------------------------------------------------

#[test]
fn a_removed_record_leaves_no_address_and_still_stops_a_repeat() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.ok(&["add", &web.url("post")]);
    rig.work();
    let record = rig.history().remove(0);
    let thumb = PathBuf::from(record["thumb"].as_str().unwrap());
    assert!(thumb.is_file());

    let removed = rig.feed(&["history", "forget"], record["post"].as_str().unwrap());

    assert_eq!(removed, "1");
    assert!(rig.names().is_empty());
    assert!(!thumb.exists());
    assert!(
        rig.jobs().is_empty(),
        "the finished job goes with its record"
    );
    let kept = std::fs::read_to_string(rig.state("seen.jsonl")).unwrap();
    assert!(!kept.contains("http") && !kept.contains("x.png"), "{kept}");

    rig.ok(&["add", &web.url("post")]);
    rig.work();
    assert_eq!(rig.job()["question"], "repeat");
    assert_eq!(rig.posted().len(), 1);
}

#[test]
fn clearing_keeps_what_was_sent_known_unless_everything_is_forgotten() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    let again = |rig: &Rig| {
        rig.ok(&["add", &web.url("post")]);
        rig.work();
        rig.job()["question"].clone()
    };
    again(&rig);
    assert_eq!(rig.ok(&["history", "clear"]), "1");
    assert_eq!(again(&rig), "repeat");
    // The job that waits for an answer is still the first on the list.
    rig.ok(&["remove", rig.job()["id"].as_str().unwrap()]);

    rig.ok(&["history", "clear", "--everything"]);
    assert_eq!(std::fs::read(rig.state("seen.jsonl")).unwrap(), b"");
    assert_eq!(again(&rig), "");
    assert_eq!(rig.posted().len(), 2);
}

#[test]
fn a_post_goes_as_a_whole_also_one_without_an_id() {
    let rig = Rig::new("ok");
    let records = [
        rig.old_record("1.jpg", 1, "album"),
        rig.old_record("2.jpg", 1, "album"),
        rig.old_record("imported.jpg", 1, ""),
        rig.old_record("stays.jpg", 1, "other"),
    ];
    rig.write_history(&records, "");
    let loose = format!("{}-sum-imported.jpg", records[2]["at"]);

    let removed = rig.feed(&["history", "forget"], &format!("album\n{loose}\n"));

    assert_eq!(removed, "3");
    assert_eq!(rig.names(), ["stays.jpg"]);
}

#[test]
fn old_records_go_by_themselves_after_thirty_days_unless_kept() {
    let rig = Rig::new("ok");
    let config: Value = serde_json::from_str(&rig.ok(&["config"])).unwrap();
    assert_eq!(config["keep_days"], 30);
    let old = rig.old_record("old.jpg", 31, "a");
    let fresh = rig.old_record("fresh.jpg", 29, "b");
    rig.write_history(&[old.clone(), fresh.clone()], "{broken\n");

    rig.ok(&["config", "--keep-days", "0"]);
    rig.ok(&["history", "tidy"]);
    assert_eq!(rig.names(), ["old.jpg", "fresh.jpg"]);

    rig.ok(&["config", "--keep-days", "30"]);
    assert_eq!(rig.ok(&["history", "tidy"]), "1");
    assert_eq!(rig.names(), ["fresh.jpg"]);
    let text = std::fs::read_to_string(rig.state("history.jsonl")).unwrap();
    assert!(
        text.contains("{broken"),
        "what cannot be read is not thrown away"
    );
    assert!(!PathBuf::from(old["thumb"].as_str().unwrap()).exists());
    assert!(PathBuf::from(fresh["thumb"].as_str().unwrap()).exists());
}

#[test]
fn previews_that_nothing_shows_are_swept_away() {
    let rig = Rig::new("ok");
    rig.own(&["mine.png"], false);
    let in_tray = PathBuf::from(rig.tray()[0]["thumb"].as_str().unwrap());
    let file = std::fs::File::options().write(true).open(&in_tray).unwrap();
    file.set_modified(std::time::UNIX_EPOCH).unwrap();
    let stray = PathBuf::from(rig.thumb("stray.jpg", 2));
    let making = PathBuf::from(rig.thumb("making.jpg", 0));

    rig.ok(&["history", "tidy"]);

    assert!(in_tray.exists());
    assert!(!stray.exists());
    assert!(
        making.exists(),
        "one that was just made may not be written down yet"
    );
}

#[test]
fn the_worker_tidies_when_it_has_sent() {
    let (rig, web) = (Rig::new("ok"), Web::new());
    rig.write_history(&[rig.old_record("old.jpg", 90, "a")], "");
    rig.ok(&["add", &web.url("post")]);
    rig.work();
    assert_eq!(rig.names(), ["x.png"]);
}
