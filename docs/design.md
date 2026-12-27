# Relay: design

Status: approved on 2026-12-27. The look of the window is still open.

Relay sends photos, videos, and GIFs to your Telegram channels as posts with
previews, not as files. It is an Omarchy plugin with one Rust program behind it.

## Sources

- **The web.** A key press on a page downloads what is behind it, sends it, and
  deletes the original. This part moves here from the Catch fork.
- **The computer.** Dropped or picked files. They are never deleted unless the
  user asks for that for one sending. Before sending, the user picks the
  channel, the caption, and how files are grouped into albums.

## Rules

- An original from the web is deleted only after Telegram has returned the post
  and the history is on disk.
- A post whose outcome is unknown is never repeated without asking.
- Stop ends a download or an upload at once. Only a post that is being
  published at that moment still goes out.
- API keys and the login stay in the user's state folder, readable by the owner
  only. They never appear in arguments, logs, or this repository.

## Parts

| Part | Job |
| --- | --- |
| `src/telegram/` | login, channels, sending |
| `src/media.rs` | makes a file fit for a Telegram post, on a copy |
| queue, resolver, worker | from Catch, stage 2 |
| window, browser extension | stage 2 |

Sending is built on [grammers](https://codeberg.org/Lonami/grammers). It is
used through raw API calls where its helpers are too coarse: progress, silent
videos that must not turn into GIFs, and telling "refused" from "unknown".

## Stages

1. Sending: login, channels, photos, videos, GIFs, albums, stop.
2. The plugin: window, queue, extension, history, and settings from Catch.
3. Files from the computer.
4. Reupload leaves Catch once Relay works for the user.
