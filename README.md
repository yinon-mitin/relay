# Relay

Sends photos, videos, and GIFs to your Telegram channels as posts with
previews, not as files. An [Omarchy](https://omarchy.org) plugin: a window with
a grid of previews, a browser extension, and one Rust program that does the
work.

## What it does

- **From the web.** Press `Alt+Shift+R` on a post, a gallery, or a profile.
  Relay downloads what is there, sends it, and deletes the original. From a
  long list you can pick just the ones you want. Where a list has numbered
  pages, the key takes the open page; *Send this and all following pages* in the
  menu of the right mouse button takes the rest too.
- **From your computer.** Drop files on the window. Nothing goes out until you
  press Send, and your files are never changed or deleted.
- **Collect first, sort later.** Switch to *Collect*, and pages from the browser
  wait in the grid next to your files. Click them in the order you want and
  make albums.
- **Fits files to Telegram.** Videos that would not play while loading are
  repaired without quality loss or converted to H.264. Photos over the limits
  get a smaller copy, or go as files, unchanged, if you turn that on. GIFs become silent animations.
- **Says where it is from,** if you turn that on: a link behind a word under the
  post, and one for each page when an album is made of several. The words are
  in the language of the system.
- **Never posts twice by accident.** It remembers what is in which channel and
  asks before a repeat. If the connection breaks at the moment of publishing,
  it says so instead of trying again.
- **Several at a time.** Four files download at once, large ones in four parts
  where the site allows it. Two posts upload side by side, but they are published
  one by one, in the order of the list.
- **Stops at once,** except in the moment a post is being published.

## Install

The shipped program is for **aarch64** (ARM). On other machines install Rust
and run `bin/refresh-dist` in the plugin folder.

```bash
omarchy plugin add https://github.com/yinon-mitin/relay
omarchy bar put io.github.yinon-mitin.relay --section right
```

It needs `ffmpeg`, and `gallery-dl` and `yt-dlp` for pages from the web.

1. Open the window with a right click on the bar icon and log in under
   Settings. The API ID and hash come from <https://my.telegram.org>.
2. Choose a channel at the top.
3. For the browser: open `chrome://extensions`, turn on Developer mode, press
   *Load unpacked*, and choose the `extension` folder. Settings has its path.

`bin/uninstall` removes what the plugin has put outside its folder.

## The window

| | |
| --- | --- |
| Click | select, in the order of the album |
| `Shift` + click | select up to here |
| Double click, `Space` | open |
| `Ctrl+Enter` | send what is selected, or everything collected |
| `Ctrl+A` | select the whole list |
| `A` | make an album of the selection |
| `Ctrl+V` | add copied files or a link |
| `Ctrl+O` | choose files |
| `+`, `-`, `Ctrl` + wheel | thumbnail size |
| `Ctrl+,` | settings, with a list of all keys |
| `Ctrl+1`, `Ctrl+2` | queue, sent posts |
| `Ctrl+F` | search sent posts |
| `Ctrl+K` | choose the channel |
| `Ctrl+P` | pause or resume everything |
| `Ctrl+W` | close the window |

A left click on the bar icon shows what is being sent. To bind a key to the
window: `omarchy-shell io.github.yinon-mitin.relay window`.

## The command line

```bash
relay add https://example.com/post/1      # --collect or --now override the setting
relay put --album *.jpg                   # into the grid
relay tray send
relay list                                # the queue as JSON
relay send --channel -1001234567890 clip.mp4   # at once, past the queue
```

## Your account

The login opens your whole Telegram account. It stays in
`~/.local/state/relay/account.json`, readable by you only. `relay logout` ends
it here and at Telegram.

## Development

```bash
cargo test && cargo build
node tests/ui.test.js && node tests/extension.test.js
bin/lint-qml
bin/refresh-dist      # before committing a change in src/
```

The tests use a pretended Telegram that release builds do not contain. The
[design](docs/design.md) explains the parts.

## License

MIT
