//! Makes a file fit for a Telegram post. The original is never changed; a
//! repaired or converted copy goes to a work folder.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;

const PHOTO_MAX: u64 = 10 << 20; // Telegram refuses larger photos
const PHOTO_SHOWN: u32 = 2560; // it reduces larger ones to this side
const PHOTO_SIDES_MAX: u32 = 10_000;
const PHOTO_RATIO_MAX: u32 = 20;
const ANIMATED: [&str; 2] = ["gif", "apng"];
const PHOTO: [&str; 10] = [
    "jpg", "jpeg", "png", "webp", "avif", "bmp", "jfif", "jxl", "heic", "tiff",
];
const VIDEO: [&str; 8] = ["mp4", "mkv", "mov", "m4v", "webm", "avi", "ts", "mpg"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Video,
    /// A silent looping clip, what Telegram calls a GIF.
    Animation,
    /// A photo that goes as a file, unchanged.
    File,
}

/// `path` is the original or its copy.
#[derive(Debug, Clone)]
pub struct Ready {
    pub source: PathBuf,
    pub path: PathBuf,
    pub kind: Kind,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub thumb: Option<PathBuf>,
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Width, height, and seconds, for showing. Zeros when it cannot be read.
pub async fn look(path: &Path) -> (u32, u32, f64) {
    match probe(path).await {
        Ok(info) => (info.width, info.height, info.duration),
        Err(_) => (0, 0, 0.0),
    }
}

/// Whether the name looks like something `prepare` can take.
pub fn is_media(path: &Path) -> bool {
    let ext = extension(path);
    [&ANIMATED[..], &PHOTO, &VIDEO].concat().contains(&&*ext)
}

/// Runs a tool and takes its children along when the work is dropped.
async fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<std::process::Output> {
    struct Group(Option<i32>);
    impl Drop for Group {
        fn drop(&mut self) {
            if let Some(pid) = self.0 {
                unsafe { libc::kill(-pid, libc::SIGKILL) };
            }
        }
    }
    let child = tokio::process::Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("{program} is not installed: omarchy pkg add ffmpeg"))?;
    let mut group = Group(child.id().map(|id| id as i32));
    let out = child.wait_with_output().await?;
    group.0 = None;
    Ok(out)
}

/// ffmpeg would read a name such as `concat:x` or `-y` as something else.
fn plain(path: &Path) -> std::ffi::OsString {
    let mut arg = std::ffi::OsString::from("file:");
    arg.push(path);
    arg
}

async fn ffmpeg(before: &[&str], from: &Path, after: &[&str], to: &Path) -> Result<()> {
    let (from, to) = (plain(from), plain(to));
    let mut args: Vec<&std::ffi::OsStr> = ["-y", "-nostdin", "-loglevel", "error"]
        .iter()
        .chain(before)
        .map(AsRef::as_ref)
        .collect();
    args.push("-i".as_ref());
    args.push(&from);
    args.extend(after.iter().map(|a| -> &std::ffi::OsStr { a.as_ref() }));
    args.push(&to);
    let out = run("ffmpeg", &args).await?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stderr);
        bail!("ffmpeg: {}", text.trim().lines().last().unwrap_or("failed"));
    }
    Ok(())
}

#[derive(Debug, Default)]
struct Info {
    width: u32,
    height: u32,
    duration: f64,
    video: String,
    pixels: String,
    audio: String,
}

async fn probe(path: &Path) -> Result<Info> {
    let arg = plain(path);
    let mut args: Vec<&std::ffi::OsStr> = "-v error -print_format json -show_format -show_streams"
        .split(' ')
        .map(AsRef::as_ref)
        .collect();
    args.push(&arg);
    let out = run("ffprobe", &args).await?;
    ensure!(out.status.success(), "This file cannot be read as media");
    let meta: Value = serde_json::from_slice(&out.stdout)?;
    let stream = |kind: &str| {
        meta["streams"]
            .as_array()
            .into_iter()
            .flatten()
            // A cover picture inside a video is not its video track.
            .find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1)
            .cloned()
            .unwrap_or_default()
    };
    let (v, a) = (stream("video"), stream("audio"));
    let text = |s: &Value, key: &str| s[key].as_str().unwrap_or("").to_string();
    let (mut width, mut height) = (
        v["width"].as_u64().unwrap_or(0) as u32,
        v["height"].as_u64().unwrap_or(0) as u32,
    );
    let turned = v["side_data_list"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| d["rotation"].as_i64())
        .any(|r| r.abs() % 180 == 90);
    if turned {
        std::mem::swap(&mut width, &mut height); // a phone video held upright
    }
    Ok(Info {
        width,
        height,
        duration: meta["format"]["duration"]
            .as_str()
            .and_then(|d| d.parse().ok())
            .unwrap_or(0.0),
        video: text(&v, "codec_name"),
        pixels: text(&v, "pix_fmt"),
        audio: text(&a, "codec_name"),
    })
}

/// Whether an MP4 has its index before its data, so it plays while it loads.
fn starts_fast(path: &Path) -> Result<bool> {
    let mut file = std::fs::File::open(path)?;
    let end = file.metadata()?.len();
    let mut at = 0u64;
    for _ in 0..64 {
        if at + 8 > end {
            break;
        }
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8])?;
        let mut size = u64::from(u32::from_be_bytes(head[..4].try_into()?));
        match &head[4..8] {
            b"moov" => return Ok(true),
            b"mdat" => return Ok(false),
            _ => {}
        }
        if size == 1 {
            file.read_exact(&mut head[8..])?;
            size = u64::from_be_bytes(head[8..].try_into()?);
        }
        if size < 8 {
            break;
        }
        at = at.saturating_add(size);
    }
    Ok(false)
}

fn is_animated_webp(path: &Path) -> Result<bool> {
    let mut head = Vec::new();
    std::fs::File::open(path)?.take(32).read_to_end(&mut head)?;
    Ok(head.len() > 20
        && head.starts_with(b"RIFF")
        && &head[8..16] == b"WEBPVP8X"
        && head[20] & 2 != 0)
}

const H264: [&str; 12] = [
    "-c:v",
    "libx264",
    "-preset",
    "veryfast",
    "-crf",
    "18",
    "-pix_fmt",
    "yuv420p",
    "-vf",
    "scale=trunc(iw/2)*2:trunc(ih/2)*2",
    "-movflags",
    "+faststart",
];
const TRACKS: [&str; 4] = ["-map", "0:V:0", "-map", "0:a:0?"];

/// `work` must be a folder of this file's own. `limit` is the largest upload.
/// With `whole`, photos that Telegram would reduce become files.
pub async fn prepare(source: &Path, work: &Path, limit: u64, whole: bool) -> Result<Ready> {
    let size = std::fs::metadata(source)
        .with_context(|| format!("open {}", source.display()))?
        .len();
    ensure!(size > 0, "The file is empty");
    let ext = extension(source);
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let copy = |ext: &str| work.join(format!("{stem}.{ext}"));

    if ext == "webp" && is_animated_webp(source)? {
        bail!("Animated WebP is not supported");
    }
    if PHOTO.contains(&&*ext) {
        if whole && let Some(file) = whole_photo(source, work, size).await? {
            ensure!(size <= limit, "The file is larger than Telegram allows");
            return Ok(file);
        }
        return photo(source, size, &ext, copy("jpg")).await;
    }

    let info = probe(source).await?;
    ensure!(!info.video.is_empty(), "There is no picture in this file");
    let animated = ANIMATED.contains(&&*ext);
    let mut path = source.to_path_buf();
    let playable = matches!(&*info.video, "h264" | "hevc")
        && matches!(&*info.pixels, "yuv420p" | "yuvj420p" | "");
    let heard = matches!(&*info.audio, "aac" | "mp3" | "");
    if animated {
        path = copy("mp4");
        ffmpeg(&[], source, &[&["-an"][..], &H264].concat(), &path).await?;
    } else if !(playable && heard && ext == "mp4" && starts_fast(source)?) {
        ensure!(size <= limit, "The file is larger than Telegram allows");
        path = copy("mp4");
        let sound: &[&str] = if heard {
            &["-c:a", "copy"]
        } else {
            &["-c:a", "aac", "-b:a", "160k"]
        };
        let picture: &[&str] = if playable {
            &["-c:v", "copy", "-movflags", "+faststart"]
        } else {
            &H264
        };
        ffmpeg(&[], source, &[&TRACKS, picture, sound].concat(), &path).await?;
    }
    let done = if path == source {
        info
    } else {
        probe(&path).await?
    };
    ensure!(
        std::fs::metadata(&path)?.len() <= limit,
        "The file is larger than Telegram allows"
    );
    let thumb = cover(&path, done.duration, &work.join("cover.jpg")).await;
    Ok(Ready {
        source: source.to_path_buf(),
        path,
        kind: if animated {
            Kind::Animation
        } else {
            Kind::Video
        },
        width: done.width,
        height: done.height,
        duration: done.duration,
        thumb,
    })
}

/// The photo as a file, if Telegram would not show all of it as a photo.
async fn whole_photo(source: &Path, work: &Path, size: u64) -> Result<Option<Ready>> {
    let info = probe(source).await?;
    let (w, h) = (info.width, info.height);
    ensure!(w > 0 && h > 0, "This file cannot be read as media");
    let (long, short) = (w.max(h), w.min(h));
    if long <= PHOTO_SHOWN && size <= PHOTO_MAX && long <= PHOTO_RATIO_MAX * short {
        return Ok(None);
    }
    Ok(Some(Ready {
        source: source.to_path_buf(),
        path: source.to_path_buf(),
        kind: Kind::File,
        width: w,
        height: h,
        duration: 0.0,
        thumb: cover(source, 0.0, &work.join("cover.jpg")).await,
    }))
}

/// The type of a photo that goes as a file.
pub fn mime(path: &Path) -> &'static str {
    match &*extension(path) {
        "png" => "image/png",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "jxl" => "image/jxl",
        "heic" => "image/heic",
        "tiff" => "image/tiff",
        _ => "image/jpeg",
    }
}

async fn photo(source: &Path, size: u64, ext: &str, copy: PathBuf) -> Result<Ready> {
    let info = probe(source).await?;
    let (w, h) = (info.width, info.height);
    ensure!(w > 0 && h > 0, "This file cannot be read as media");
    ensure!(
        w.max(h) <= PHOTO_RATIO_MAX * w.min(h),
        "Telegram does not show pictures this long and narrow"
    );
    let fits = size <= PHOTO_MAX && w + h <= PHOTO_SIDES_MAX;
    let ready = |path: PathBuf, w, h| Ready {
        source: source.to_path_buf(),
        path,
        kind: Kind::Photo,
        width: w,
        height: h,
        duration: 0.0,
        thumb: None,
    };
    if fits && matches!(ext, "jpg" | "jpeg" | "png") {
        return Ok(ready(source.to_path_buf(), w, h));
    }
    // Telegram reduces photos to 2560 px anyway, so the copy loses nothing.
    let fit = "scale=w='min(2560,iw)':h='min(2560,ih)':force_original_aspect_ratio=decrease";
    for quality in ["2", "4", "7"] {
        let args = ["-frames:v", "1", "-vf", fit, "-q:v", quality];
        ffmpeg(&[], source, &args, &copy).await?;
        if std::fs::metadata(&copy)?.len() <= PHOTO_MAX {
            break;
        }
    }
    let info = probe(&copy).await?;
    Ok(ready(copy, info.width, info.height))
}

/// Telegram wants a JPEG of at most 320 px and 200 KB. A video without one is
/// still a video, so failing here is not an error.
async fn cover(video: &Path, duration: f64, out: &Path) -> Option<PathBuf> {
    let at = format!("{:.2}", duration * 0.1);
    let fit = "scale=320:320:force_original_aspect_ratio=decrease";
    for quality in ["4", "10", "20"] {
        let args = ["-frames:v", "1", "-vf", fit, "-q:v", quality];
        ffmpeg(&["-ss", &at], video, &args, out).await.ok()?;
        let size = std::fs::metadata(out).ok()?.len();
        if (1..=200_000).contains(&size) {
            return Some(out.to_path_buf());
        }
    }
    None
}

/// Albums in the given order, of at most `most` items. Telegram takes no
/// animations into albums, so they stand alone, and files only among files.
pub fn groups(items: Vec<Ready>, most: usize) -> Vec<Vec<Ready>> {
    let most = most.clamp(1, 10);
    let mut groups: Vec<Vec<Ready>> = Vec::new();
    let mut open: [Option<usize>; 2] = [None; 2]; // for media and for files
    for item in items {
        if item.kind == Kind::Animation {
            groups.push(vec![item]);
            continue;
        }
        let open = &mut open[usize::from(item.kind == Kind::File)];
        match *open {
            Some(n) if groups[n].len() < most => groups[n].push(item),
            _ => {
                *open = Some(groups.len());
                groups.push(vec![item]);
            }
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A test picture or clip made by ffmpeg.
    fn make(name: &str, args: &str) -> (Dir, PathBuf) {
        let id = format!("relay-media-{}-{name}", std::process::id());
        let dir = Dir(std::env::temp_dir().join(id));
        std::fs::create_dir_all(dir.0.join("work")).unwrap();
        let path = dir.0.join(name);
        let done = std::process::Command::new("ffmpeg")
            .args("-y -nostdin -loglevel error -f lavfi -i".split(' '))
            .args(args.split(' '))
            .arg(&path)
            .status();
        assert!(done.unwrap().success());
        (dir, path)
    }

    async fn ready(dir: &Dir, path: &Path) -> Result<Ready> {
        prepare(path, &dir.0.join("work"), 1 << 30, false).await
    }

    #[tokio::test]
    async fn only_photos_telegram_would_reduce_go_as_files() {
        for (name, size, kind) in [
            ("fits.png", "2560x1000", Kind::Photo),
            ("broad.png", "2562x1000", Kind::File),
            ("tall.webp", "1000x3000", Kind::File),
            ("narrow.png", "2100x100", Kind::File),
        ] {
            let (dir, path) = make(name, &format!("testsrc=s={size} -frames:v 1"));
            let work = dir.0.join("work");
            let r = prepare(&path, &work, 1 << 30, true).await.unwrap();
            assert_eq!(r.kind, kind, "{name}");
            assert_eq!(r.path, path, "unchanged");
            assert_eq!(r.thumb.is_some(), kind == Kind::File, "{name}");
        }
        let (dir, path) = make("heavy.png", "testsrc=s=2562x1000 -frames:v 1");
        assert!(prepare(&path, &dir.0.join("work"), 9, true).await.is_err());
    }

    const CLIP: &str = "testsrc=s=321x240:d=1:r=10";

    #[tokio::test]
    async fn a_gif_becomes_a_clip_that_is_marked_as_animation() {
        let (dir, path) = make("a.gif", CLIP);
        let r = ready(&dir, &path).await.unwrap();
        assert_eq!((r.kind, r.width, r.height), (Kind::Animation, 320, 240));
        assert!(path.exists() && r.path != path && r.thumb.is_some());
    }

    #[tokio::test]
    async fn a_good_photo_goes_as_it_is_and_an_odd_one_as_jpeg() {
        let (dir, path) = make("a.png", "testsrc=s=300x200 -frames:v 1");
        assert_eq!(ready(&dir, &path).await.unwrap().path, path);
        let (dir, path) = make("a.webp", "testsrc=s=300x200 -frames:v 1");
        let r = ready(&dir, &path).await.unwrap();
        assert_eq!((r.kind, r.width, r.height), (Kind::Photo, 300, 200));
        assert_eq!(r.path.extension().unwrap(), "jpg");
        let (dir, path) = make("wide.png", "testsrc=s=9000x3000 -frames:v 1");
        let r = ready(&dir, &path).await.unwrap();
        assert_eq!(r.width, 2560, "{}x{}", r.width, r.height);
        let (dir, path) = make("strip.png", "testsrc=s=2100x100 -frames:v 1");
        assert!(ready(&dir, &path).await.is_err());
    }

    #[tokio::test]
    async fn a_video_is_repaired_or_converted_only_when_needed() {
        let x264 = format!("{CLIP} -c:v libx264 -pix_fmt yuv420p -vf scale=320:240");
        let (dir, path) = make("good.mp4", &format!("{x264} -movflags +faststart"));
        assert_eq!(ready(&dir, &path).await.unwrap().path, path);
        // The index at the end, another container, another codec.
        for (name, args) in [
            ("slow.mp4", x264.clone()),
            ("box.mkv", x264.clone()),
            ("v.webm", format!("{CLIP} -c:v libvpx")),
        ] {
            let (dir, path) = make(name, &args);
            let r = ready(&dir, &path).await.unwrap();
            assert_eq!(r.kind, Kind::Video);
            assert!(r.path != path && starts_fast(&r.path).unwrap(), "{name}");
            assert_eq!(probe(&r.path).await.unwrap().video, "h264");
        }
    }

    #[tokio::test]
    async fn names_are_not_read_as_options_and_junk_is_refused() {
        let (dir, path) = make("a.png", "testsrc=s=300x200 -frames:v 1");
        let odd = dir.0.join("-y concat:x|y.webp");
        std::fs::copy(&path, &odd).unwrap();
        assert!(ready(&dir, &odd).await.is_ok());
        let junk = dir.0.join("junk.mp4");
        std::fs::write(&junk, "hello").unwrap();
        assert!(ready(&dir, &junk).await.is_err());
        std::fs::write(&junk, "").unwrap();
        assert!(ready(&dir, &junk).await.is_err());
    }

    #[test]
    fn albums_hold_ten_and_leave_animations_alone() {
        let item = |kind| Ready {
            source: PathBuf::new(),
            path: PathBuf::new(),
            kind,
            width: 1,
            height: 1,
            duration: 0.0,
            thumb: None,
        };
        let mut items = vec![item(Kind::Photo); 5];
        items.push(item(Kind::Animation));
        items.extend(vec![item(Kind::Video); 7]);
        let sizes =
            |most| -> Vec<usize> { groups(items.clone(), most).iter().map(Vec::len).collect() };
        assert_eq!(sizes(10), [10, 1, 2]);
        assert_eq!(sizes(1), [1; 13]);

        let mut items = vec![item(Kind::File), item(Kind::Photo)];
        items.extend([item(Kind::File), item(Kind::Video)]);
        let kinds: Vec<Vec<Kind>> = groups(items, 10)
            .iter()
            .map(|g| g.iter().map(|r| r.kind).collect())
            .collect();
        assert_eq!(
            kinds,
            [[Kind::File, Kind::File], [Kind::Photo, Kind::Video]]
        );
    }
}
