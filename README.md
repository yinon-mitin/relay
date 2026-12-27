# Relay

Sends photos, videos, and GIFs to your Telegram channels as posts with
previews, not as files. One Rust program, and soon an
[Omarchy](https://omarchy.org) plugin with a window around it.

> **Early stage.** Sending works from the command line. The window, the browser
> extension, and downloading from web pages come next: see the
> [design](docs/design.md).

## What it does

- **Fits files to Telegram.** Videos that would not play while loading are
  repaired without quality loss or converted to H.264. Photos over the limits
  get a smaller copy. GIFs become silent animations, and a video without sound
  stays a video. Your files are never changed.
- **Albums** of up to 10 photos and videos, in your order.
- **Careful when the connection breaks.** Uploads continue from the part that
  failed. A post is never made twice: if its outcome cannot be known, Relay
  says so.
- **Stops at once,** except in the moment a post is being published.

## Use

Needs `ffmpeg` and Rust to build:

```bash
cargo build --release
relay login                  # API ID and hash come from https://my.telegram.org
relay channels               # channels you can post to, with their IDs
relay send --channel -1001234567890 --caption 'Summer' *.jpg clip.mp4
```

`--album 1` makes every file a post of its own. `--json` reports each step as a
line, for other programs. The exit code is 0 when every file was sent.

## Your account

The login opens your whole Telegram account. It stays in
`~/.local/state/relay/account.json`, readable by you only. `relay logout` ends
it here and at Telegram.

## License

MIT
