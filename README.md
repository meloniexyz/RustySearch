# RustySearch

A light web browser for Windows, written in Rust. It can run on two web engines:

- **WebView2**, the engine that comes with Windows. Sites work as they do in Edge.
- **Servo**, an engine written in Rust. It is still young, so some sites do not work.

Only one engine runs at a time. Switching restarts the browser on the other one, and your tabs and
cookies come along.

## What it does

- Tabs and bookmarks in a sidebar, and one address bar for addresses and searches
- A dark theme by default, and a light one, with the colours of the Feishin music player
- Background tabs go to sleep after 15 minutes, which frees their memory
- Blocks common ad and tracking hosts, except on YouTube
- Settings for the default engine, search engine, theme, sleep time and reopening tabs

## Known limits

- **YouTube needs WebView2.** Servo 0.9 has no Media Source Extensions, which YouTube uses to play
  videos. Plain video files are a different matter and do not need them.
- Switching engine reloads every tab, so text typed into a form is lost.
- Some sites tie a sign-in to the browser it was made in, and will ask you to sign in again.
- A sleeping tab loses its back and forward history.

## Keys

| Keys | Action |
| --- | --- |
| Ctrl+T, Ctrl+W, Ctrl+Shift+T | New tab, close tab, reopen closed tab |
| Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+1 to 9 | Move between tabs |
| Ctrl+L or Alt+D | Go to the address bar |
| Ctrl+R or F5 | Reload |
| Alt+Left, Alt+Right | Back, forward |
| Ctrl+D | Bookmark the page |
| Ctrl+B | Show or hide the sidebar |
| Ctrl+, | Settings |
| F11 | Full screen |

## Building

The WebView2 program needs only Rust and the Visual Studio C++ build tools:

```
cargo run --release
```

Servo is a separate program in its own folder, because it is large and brings many libraries. It also
needs LLVM and GStreamer, and the first build takes an hour or more. The steps are in
[`build.yml`](.github/workflows/build.yml), which builds both and puts them together as
`RustySearch-windows`.

## How it fits together

| Folder | Contents |
| --- | --- |
| `crates/core` | The window, interface, tabs, settings, and the `Engine` trait both engines implement |
| `crates/webview2` | `rustysearch.exe`, the program you start |
| `crates/servo` | `rustysearch-servo.exe`, started by the other one when you pick Servo |

Everything is saved in `%LOCALAPPDATA%\RustySearch`. When you switch engine, cookies pass through a file
that is encrypted for your Windows account and deleted as soon as it has been read. Servo itself keeps
its cookies in a plain file in that folder.

`crates/servo/src/keyutils.rs` comes from Servo and is under the Mozilla Public License 2.0.
