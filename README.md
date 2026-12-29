# RustySearch

A light web browser for Windows, written in Rust. It can run on two web engines:

- **WebView2**, the engine that comes with Windows. Sites work as they do in Edge.
- **Servo**, an engine written in Rust. It is still young, so some sites do not work.

Only one engine runs at a time. Switching restarts the browser on the other one, and your tabs and
cookies come along.

## Installing

`RustySearchSetup.exe` installs for your Windows account and needs no administrator. Running a newer one
updates RustySearch and keeps your data. Uninstall it from Windows Settings, which also offers to delete
your data.

The first start opens a short setup: bring bookmarks and preferences from Brave, Chrome, Edge, Firefox,
Opera or Vivaldi, then pick a theme, a colour and an engine. Settings can open it again. Firefox writes
the copy that RustySearch reads about once a day, so its very latest bookmarks can be missing.

## What it does

- Tabs in the title bar that you can drag into any order, one address bar for addresses and searches, and
  a sidebar for bookmarks
- Pull a tab away from the others to give it a window of its own, and drop it on the tabs of another
  window to put it there. The page goes along without loading again
- Tabs across the top, or in a list at the side if you pick that in Settings
- Suggests open tabs, bookmarks and visited pages while you type an address, and finishes the names of
  sites you visit. The list of pages stays on your PC, and Settings can turn it off or clear it
- Remembers how far you zoomed each site. Ctrl with the wheel, plus or minus zooms, and a click on the
  number next to the address bar goes back
- Reading mode shows just the article of a page, in the colours of your theme. Escape brings the page back
- A right-click menu on tabs to pin, duplicate, mute or close them. Pinned tabs show only their icon
  and always come back, and a click on the speaker mutes a tab
- Middle-click or Ctrl+click opens a link in the background, next to its page
- Can be your default browser, so that links from other apps open in it. A bar below the address bar
  tells you when it isn't, until you dismiss it
- Opens where you left it, with the window at the same place and size
- A dark theme by default, and a light one, based on the Feishin music player, with five accent colours
- Seven app icons to choose from in Settings, for the taskbar, the desktop and the Start menu
- Background tabs stand still after 15 seconds, which leaves the processor and most of the memory to other
  programs, and go on as they were when you open them. After 15 minutes they go to sleep, which frees
  their memory for good. Tabs that play sound or download something stay awake
- The page in front gives memory back once you have not used its window for 3 minutes, or for one minute
  while you use another program. It goes on meanwhile. This leaves out a page that plays sound or fills
  the screen. 5 minutes after you minimise the window, the page stands still too
- A YouTube video whose tab you cannot see goes on in the smallest quality, as only its sound matters, and
  is back to yours when you return
- A memory limit, 2 GB unless you change it: above it, the background tabs you left first go to sleep early
- Low-end mode for weaker PCs, in Settings: background tabs sleep after 2 minutes, and tabs and pages
  leave out animations
- Blocks ads and trackers with uBlock Origin Lite, on YouTube too. Servo uses a short built-in list
- On YouTube, lets the graphics card decode the video where it can, instead of the processor
- Gets newer ad filters while it is open, and uses them right away
- Updates itself from this repository's releases when you open it. Settings can turn both off
- Settings for the default engine, search engine, theme, sleep time and reopening tabs

## Known limits

- **YouTube needs WebView2.** Servo 0.9 has no Media Source Extensions, which YouTube uses to play
  videos. Plain video files are a different matter and do not need them.
- Switching engine reloads every tab, so text typed into a form is lost.
- Some sites tie a sign-in to the browser it was made in, and will ask you to sign in again.
- Standing still, asking pages for no animations, muting tabs, site icons, more than one window
  and opening links in the background need WebView2.
- A sleeping tab loses its back and forward history.
- A page that stands still gets no new messages until you open it. Set sleeping to Never to let
  background tabs run.
- New ad filters come out every few days. YouTube changes often, so an ad can get through until then.

## Keys

| Keys | Action |
| --- | --- |
| Ctrl+T, Ctrl+W, Ctrl+Shift+T | New tab, close tab, reopen closed tab |
| Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+1 to 9 | Move between tabs |
| Ctrl+L or Alt+D | Go to the address bar |
| Ctrl+R or F5 | Reload |
| Alt+Left, Alt+Right | Back, forward |
| Ctrl+D | Bookmark the page |
| Ctrl+B | Show or hide the bookmarks sidebar |
| Ctrl+, | Settings |
| Ctrl+F | Find text in the page (WebView2) |
| Ctrl+J | Downloads (WebView2) |
| Ctrl+Plus, Ctrl+Minus, Ctrl+0 | Zoom in, zoom out, usual size |
| F9 | Reading mode on or off |
| F11 | Full screen |

## Building

The WebView2 program needs only Rust and the Visual Studio C++ build tools:

```
cargo run --release
```

It blocks ads once uBlock Origin Lite is next to it:

```
scripts\get-ublock.ps1 -Output target\release\ublock
```

Servo is a separate program in its own folder, because it is large and brings many libraries. It also
needs LLVM and GStreamer, and the first build takes an hour or more. The steps are in
[`build.yml`](.github/workflows/build.yml), which builds both and packs them as
`RustySearch-installer`, with [Inno Setup](https://jrsoftware.org/isinfo.php).

## Measuring

`scripts/measure-speed.ps1` compares browsers: how fast they open, and the memory and processor time they
use with many tabs. The [Speed workflow](.github/workflows/speed.yml) runs it for this version, the newest
release and Brave on GitHub's machines, and puts a table in its summary.

`scripts/measure-memory.ps1` looks closer at memory: while someone reads, a while after that, and with the
window minimised. The same workflow runs it.

`scripts/measure-opening.ps1` looks closer at the opening alone: how long it takes until the first page is
really on the screen. Differences of a few hundredths of a second only show with 15 openings or more.

`scripts/measure-sound.ps1` shows what a YouTube tab costs in view and while it is hidden. It needs a normal PC
too. `scripts/try-hidden-video.mjs` checks the change of quality with a stand-in for YouTube's player.

`scripts/try-ads.ps1` visits real sites and YouTube videos with ad blocking on and off, and counts the ads that
get through. Run it on a normal PC, because YouTube asks GitHub's machines to sign in.

## Releasing

Raise `version` in [`Cargo.toml`](Cargo.toml) and merge to `main`. The build then publishes the installer
as a release, and installed copies download it within six hours of use. They check its SHA-256 and install
it the next time RustySearch is opened. A merge that leaves the version alone publishes nothing.

### Ad filters

They have versions of their own, and reach installed copies without a new RustySearch. Every six hours, the
[Ad filters workflow](.github/workflows/filters.yml) looks for a new uBlock Origin Lite. It tries it in
the newest RustySearch, and puts it in the release named `filters` only if ads are blocked on YouTube and
the addresses of real videos are not. It cannot play a video, because YouTube asks GitHub's machines to sign
in. For filters that break something anyway, Settings has a button to go back to the ones before. RustySearch looks there half a minute after it is opened and every six hours after that,
checks the SHA-256, and runs the new copy next to the old one for a minute before the old one goes.

GitHub turns such timed workflows off when nothing has happened in a repository for 60 days. A button on
the workflow's page turns it on again.

## How it fits together

| Folder | Contents |
| --- | --- |
| `crates/core` | The window, interface, tabs, settings, and the `Engine` trait both engines implement |
| `crates/webview2` | `rustysearch.exe`, the program you start |
| `crates/servo` | `rustysearch-servo.exe`, started by the other one when you pick Servo |
| `installer` | The installer and its pictures |

[uBlock Origin Lite](https://github.com/uBlockOrigin/uBOL-home) is a separate program by Raymond Hill,
under the GPLv3. The installer puts a copy of it, with its licence, in the `ublock` folder. One rule is changed,
in `scripts/get-ublock.ps1`, so that it does not block YouTube's videos from 15 January 2027.

Everything is saved in `%LOCALAPPDATA%\RustySearch`. When you switch engine, cookies pass through a file
that is encrypted for your Windows account and deleted as soon as it has been read. Servo itself keeps
its cookies in a plain file in that folder.

Reading mode finds the article with Mozilla's
[Readability](https://github.com/mozilla/readability), in `crates/core/src/reading`, which is under the
Apache License 2.0.

`crates/servo/src/keyutils.rs` comes from Servo and is under the Mozilla Public License 2.0.
