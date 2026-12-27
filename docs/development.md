# Development

[Back to the project](../README.md) · [Design](design.md)

## Build and test

```bash
cargo test && cargo build
node tests/ui.test.js && node tests/extension.test.js
bin/lint-qml
bin/refresh-dist      # before committing a change in src/
```

The tests need neither an account nor a network. They use a pretended Telegram (`RELAY_PRETEND`) that release builds
do not contain. The [design](design.md) explains the parts and the rules they keep.

The program in `bin/dist` is built for aarch64 and committed, so that installing the plugin needs no Rust.

## Layout

| Path | What it is |
|---|---|
| `src/` | the `relay` program: queue, downloads, sending; as `relay-host` it answers the browser |
| `BarWidget.qml`, `ui/` | bar icon, card and window |
| `extension/` | the browser extension |
| `i18n/` | texts of the window, the same keys in every language |
| `bin/configure` | links the program and registers it with the browsers, at every start of the widget |
| `index.html` | the website, served by GitHub Pages from the root |

## README pictures

```bash
cargo build && media/src/render.py           # `render.py banner` for the banners only
```

The demo is the real window and the real program, run in a sway without a screen and with a home folder of its own.
Only Telegram is pretended, and the landscapes are generated. The script lists what it needs.

Every change to the README or the guide goes into both languages.
