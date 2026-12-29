# Full guide

[Русский](guide.ru.md) · [Back to the main page](../README.md)

## From the web

`Alt+Shift+R` or a click on the extension's button takes the open page. The right mouse button has more:

| Menu | What it takes |
|---|---|
| Send to Telegram, Collect in Relay | the one link, picture or video under the pointer |
| Send this page, Collect this page | the open page |
| Send this and all following pages, Collect… | the open page of a numbered list and all after it |

- A long list waits for your answer first: send all that is new, or pick just the ones you want.
- With *Collect* switched on at the top of the window, pages wait in the grid next to your own files until you send them.
- What Relay downloaded is deleted from disk once the post is in the channel.
- If a site checks for a browser, open the page there and press the shortcut: a pasted link will not work.

## From your computer

Drop files on the window: on the left half they become separate posts, on the right half one album. `Ctrl+V` adds
copied files, `Ctrl+O` lets you choose them. Nothing goes out until you press Send.

An album holds 2 to 10 files, in the order you clicked them. Telegram does not take GIFs into albums, so they go out
one by one.

## Channels

The list at the top has the channels you can post to. Lists that wait for your answer go to the channel chosen now.
What is already being sent stays with the old one.

## History

*Sent* lists what went out. Point at a post and press *Remove*, or press *Clear* to remove everything the search and
the filters show. Posts also leave by themselves after 30 days; Settings has 7 days, 90 days, or for good.

A removed post takes its preview with it. Relay keeps only checksums, with no name or address to read, so it still
asks before sending the same thing again. *Forget everything* in Settings removes those too. Neither touches the posts
in Telegram or your files.

## Keys

| | |
|---|---|
| Click | select, in the order of the album |
| `Shift` + click | select up to here |
| Double click, `Space` | open |
| `Ctrl+Enter` | send what is selected, or everything collected |
| `Ctrl+A` | select the whole list |
| `A` | make an album of the selection |
| `Delete` | remove the selection |
| `Ctrl+V` | add copied files or a link |
| `Ctrl+O` | choose files |
| `+`, `-`, `Ctrl` + wheel | thumbnail size |
| `Ctrl+,` | settings |
| `Ctrl+1`, `Ctrl+2` | queue, sent posts |
| `Ctrl+F` | search sent posts |
| `Ctrl+K` | choose the channel |
| `Ctrl+P` | pause or resume everything |
| `Esc` | back |
| `Ctrl+W` | close the window |

A left click on the bar icon shows what is being sent, a right click opens the window. To bind a key to the window,
use `omarchy-shell io.github.yinon-mitin.relay window`.

## Settings

| Setting | What it does |
|---|---|
| Collect instead of sending at once | pages from the browser wait in the grid |
| Link to the source under each post | a link behind a word, in the language of the system; an album made of several pages gets one for each |
| History | how long a post stays on the *Sent* page: 7, 30 (the start), or 90 days, or for good |
| Send large photos as files | Telegram reduces photos over 2560 px. As files they arrive unchanged, but with a small preview and in a post of their own |

## Command line

```bash
relay add https://example.com/post/1      # --collect or --now override the setting
relay put --album *.jpg                   # into the grid
relay tray send
relay list                                # the queue as JSON
relay channels                            # with their IDs
relay send --channel -1001234567890 clip.mp4   # at once, past the queue
relay history clear                       # --everything forgets also what was sent
relay config --keep-days 90               # 0 keeps the history for good
```

`relay --help` lists the rest.

## When something goes wrong

- **Check the channel.** The connection broke while a post was being published, so nobody knows whether it is there.
  Look in the channel, then press *The post is in the channel* or *Retry*.
- **Telegram asks to wait.** Relay waits and goes on by itself.
- **Not enough disk space.** Free some and press Continue.
- **Stop** ends downloads and uploads at once. Only a post that is being published at that moment still goes out.

## Other processors

The shipped program is for ARM (aarch64). On any other machine install [Rust](https://rustup.rs) and build it:

```bash
~/.config/omarchy/plugins/io.github.yinon-mitin.relay/bin/refresh-dist
omarchy-restart-shell
```

This changes a file that belongs to the plugin, so do it again after each update.

## What stays after removal

The queue, the history, thumbnails and downloaded files that were not sent yet stay in `~/.local/state/relay`. So
does the login, unless you ran `relay logout`. Delete the folder when you no longer need them.
