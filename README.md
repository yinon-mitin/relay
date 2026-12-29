<p align="center"><a href="https://yinon-mitin.github.io/relay/"><img src="media/banner.en.png" alt="Relay: photos and videos to Telegram, as posts with previews"></a></p>

<p align="center"><a href="README.ru.md">Русский</a> · <a href="docs/guide.md">Full guide</a> · <a href="docs/development.md">For developers</a></p>

<p align="center"><img src="media/demo.en.webp" width="840" alt="Nine files are added, four become an album with a caption, and everything goes to the channel"></p>

Relay sends photos, videos and GIFs to your Telegram channels as posts with previews, not as files. It is an
[Omarchy](https://omarchy.org) plugin: a window with a grid of previews and a browser extension.

## What it does

- **Takes from the web.** Press `Alt+Shift+R` on a post, a gallery or a profile. Relay downloads what is there and sends it.
- **Takes from your computer.** Drop files on the window. They go out when you press Send, and are never changed or deleted.
- **Makes albums.** Collect files from anywhere, click them in the order you want, add a caption.
- **Fits files to Telegram.** Repairs or converts videos that would not play, and makes smaller copies of photos over the limits.
- **Asks before a repeat.** It remembers what is in which channel. If the connection breaks while publishing, it says so and does not post again by itself.
- **Keeps the history short.** Remove one post or everything shown; old ones leave by themselves, and it still knows what was sent.
- **Works on several at a time.** Downloads and uploads run side by side, and posts still come out in order.

## Install

You need Omarchy, `ffmpeg`, and for pages from the web `gallery-dl` and `yt-dlp`.

```bash
omarchy plugin add https://github.com/yinon-mitin/relay
omarchy bar put io.github.yinon-mitin.relay --section right
```

The program inside is built for ARM (aarch64). On other machines [build it once](docs/guide.md#other-processors).

1. Right-click the bar icon to open the window, and log in under Settings. The API ID and hash come from <https://my.telegram.org>.
2. Choose a channel at the top.
3. For the browser: open `chrome://extensions`, turn on Developer mode, press *Load unpacked* and choose the
   `extension` folder. Settings shows its path.

## Update

```bash
omarchy plugin update io.github.yinon-mitin.relay
omarchy-restart-shell
```

Then reload the extension in `chrome://extensions`.

## Remove

```bash
relay logout
~/.config/omarchy/plugins/io.github.yinon-mitin.relay/bin/uninstall
omarchy plugin remove io.github.yinon-mitin.relay
```

Take the extension out of the browser too. [What else is left behind](docs/guide.md#what-stays-after-removal).

## Your account

Relay signs in as you, straight to Telegram, with no server in between. The login opens your whole account. It stays
on your computer, in a file only you can read.

## License

[MIT](LICENSE)
