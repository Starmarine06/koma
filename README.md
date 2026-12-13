# Koma

A fast Windows and Linux app for tracking, watching and reading. AniList sync, an mpv-powered player, a manga reader, offline downloads, and a UI you can restyle.

**Koma includes no anime or manga and links to none.** You add sources yourself, from repos you choose to trust, and you are responsible for what they show and for following the rules where you live.

## Features
- AniList sign-in, your lists, progress sync
- Sources: Mangayomi-style JS and Sora-style JS extensions, sandboxed, plus Mihon (manga) and Aniyomi (anime) Android extensions through an optional Java engine
- Player built into the app: HLS, DASH and direct streams, ASS and SRT/VTT subtitles, quality, audio and subtitle menus, speed, picture-in-picture, resume, next-episode countdown. mpv stays available as an optional external player
- Skip intro/outro/recap from several sources: markers the extension supplies, AniSkip (via MAL ids from ani.zip), a per-show estimate learned from your own skips, and a manual +85 s button
- Source preference per kind, automatic linking (searches your sources in order until one has the title) and fallback to another source when a stream is missing
- Extension settings screen for every source type (switches, lists, text, multi-select)
- Discover: browse anime by season, with format, genre, status and sort filters; see what aired recently; a 7-day airing schedule
- Release notifications: mark a title with the bell and get a desktop notification when it is fully released, or for every new episode
- Films: a Letterboxd-style diary for movies and series (ratings in half stars, likes, watchlist, reviews, lists, stats), metadata from Cinemeta, Letterboxd profile sync from your public feed (read-only, no password) and CSV import and export
- Reader: paged and webtoon modes, keyboard control, preloading
- Downloads: episodes and chapters, playable and readable offline
- Customisable: theme (dark, light, AMOLED), accent colour, density, poster size, corner radius, sidebar, text size

## Install
Download from the Releases page (portable zip or installer). The build is unsigned, so Windows SmartScreen may warn: choose **More info**, then **Run anyway**.
Playback needs [mpv](https://mpv.io) on your PATH (for example `scoop install mpv`) or its path set in Settings, Playback.

## Install on Linux
Pick the file for your distribution and install it. Dependencies come in with it.

| Distribution | File | Command |
|---|---|---|
| Fedora, openSUSE | `.rpm` | `sudo dnf install ./koma-*.rpm` (openSUSE: `sudo zypper install ./koma-*.rpm`) |
| Debian 12+, Ubuntu 22.04+, Mint 21+ | `.deb` | `sudo apt install ./koma_*.deb` |
| Anything else with glibc 2.35+ | `.AppImage` | `chmod +x koma_*.AppImage`, then run it |

Not supported: distributions without WebKitGTK 4.1 or with a glibc older than 2.35 (RHEL 9, Debian 11, Ubuntu 20.04) and musl distributions such as Alpine.
On Wayland the desktop decides where windows go, so the mini player may not stay on top.

## Build
Needs Rust, Node 20+ and the WebView2 runtime.

    cd web && npm install && npx tauri build

On Linux, build on Ubuntu 22.04 so the packages run on newer systems. It needs `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`, `libssl-dev` and `rpm`.

Tests: `cargo test --workspace` and `cd web && npm run check`.

## Privacy
Your AniList token is stored on this PC only. Koma contacts AniList, AniSkip and the sources you install, nothing else.
Crashes are written to `%APPDATA%\app.koma.desktop\crash.log` (Linux: `~/.local/share/app.koma.desktop/crash.log`). Nothing is sent anywhere.

## Android (Mihon and Aniyomi) extensions
Koma reads Mihon and Aniyomi repo indexes (`index.pb` or JSON), downloads the APK you pick, converts it, and runs it on a Java host that Koma starts only when needed, hidden and bound to 127.0.0.1. Set it up in Settings, Sources. It downloads the host once (about 180 MB, checked against a pinned checksum) and needs Java 21+ and Python 3 (Koma downloads both if missing). Extensions are third-party code that runs on your PC with network access: add only repos you trust.

## Third-party notices
- hls.js (Apache-2.0), dash.js (BSD-3-Clause) and JASSUB (LGPL-2.1 with bundled libass and other components), bundled in the app for playback and subtitles.
- Cinemeta (Stremio's open metadata service) provides film and series details; AniList provides anime data, seasons and schedules; AniSkip and ani.zip provide skip times and id mapping. Koma is not affiliated with any of them.
- Enjarify (Google, Apache-2.0), unmodified, in `web/src-tauri/engine/enjarify`, used to convert extensions.
- Suwayomi-Server (MPL-2.0), downloaded unmodified at runtime from its official release, used as the extension host.
- Aniyomi source API (`animesource` package, Apache-2.0), compiled into `web/src-tauri/engine/koma-anime.jar` together with Koma's own small host; sources and build script in `web/src-tauri/engine/anime`.

Limits: extension settings (for example a login token some sources ask for) can't be edited yet, sources that need a browser to pass a Cloudflare check may fail, and extensions that run a local web server (torrent sources) don't work.

## Disclaimer
Koma is a neutral client. It contains no media, hosts no media and links to no sources. Sources, extensions and addons are third-party code you choose to install; you are responsible for what you use them for and for following the laws where you live. Koma is not affiliated with AniList, Aniyomi, Mihon, Mangayomi, Stremio or Letterboxd.

## License
MIT, see `LICENSE`. Third-party components are listed in `NOTICE`.
