# Relay: design

[Development](development.md) · [Back to the project](../README.md)

Status: approved on 2026-12-27, window included.

Relay sends photos, videos, and GIFs to your Telegram channels as posts with
previews, not as files. It is an Omarchy plugin with one Rust program behind it.

## Sources

- **The web.** A key press on a page downloads what is behind it, sends it, and
  deletes the original.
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

## Queue and tray

A *job* is one page or one sending. Pages go straight to the channel or, in
collecting mode, into the *tray*: a job that never sends. Files from the
computer always go to the tray. Sending from the tray takes items out into a
new job, so what is on its way no longer changes. Items that stand side by side
with the same album mark are one post; an album goes out whole or not at all.

The channel is fixed when a job is made. Choosing another one later does not
redirect it.

One worker process does the work and ends when nothing is left. The window only
reads `queue.json` and `history.jsonl` and calls the program.

## Parts

| Part | Job |
| --- | --- |
| `src/telegram/` | login, channels, sending |
| `src/media.rs` | makes a file fit for a Telegram post, on a copy |
| `src/queue/` | queue file, finding media on pages, downloading, the worker |
| `src/host.rs` | answers the browser extension |
| `extension/` | reads the page the user is on, walks lists and feeds |
| `BarWidget.qml`, `ui/` | bar icon, card, window; `Relay.js` holds the logic |

Sending is built on [grammers](https://codeberg.org/Lonami/grammers). It is
used through raw API calls where its helpers are too coarse: progress, silent
videos that must not turn into GIFs, and telling "refused" from "unknown".

## Stages

1. Done: sending.
2. Done: the plugin with window, queue, extension, and history.
3. Done: files from the computer.
4. Done: Reupload has left the Catch fork, where this began.

## History

The history is what the window lists under *Sent*, and what tells Relay that a post is in a channel already. The user
wants to clear it, and wants old records to go by themselves, without Relay posting anything twice for that.

- A record that is removed, by hand or by age, leaves the list together with its preview. What stays, in
  `seen.jsonl`, is the checksum of the file, a checksum of each of its addresses, and the channel. No name, link, or
  address can be read there.
- By hand: one post, or everything the *Sent* page shows with its search and filters.
- By age: 30 days unless the user says 7, 90, or never. This happens when the window opens and when the worker ends;
  there is no timer in the background.
- *Forget everything* removes the history and these checksums, after a second press.
- With the records go finished jobs in the queue file and previews that nothing shows.
- Posts in Telegram and the user's files are never touched.

Considered: removing records completely (simpler, but the next send of an old page posts it again without asking),
and only hiding old records (nothing gets smaller, addresses stay readable). The checksums were chosen.
