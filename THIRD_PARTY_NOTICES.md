# Third-party notices

Hydra is licensed under the GNU General Public License v3.0 or later (see
[LICENSE](LICENSE)). It is built on, and release builds ship with, the
software below. Each keeps its own license.

## Shipped in release builds

### libmpv (`resources/libmpv-2.dll`)

- The `mpv-dev-x86_64` build from
  [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild), pinned in
  [libmpv.json](libmpv.json) (release, file and SHA-256), built from mpv commit
  [`ec87451370`](https://github.com/mpv-player/mpv/commit/ec87451370bfe19ad36976bc27658cce1648828d)
  with the [mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake)
  scripts. The exact archive is mirrored as this repository's
  `libmpv-2026-12-20-ec87451370` release.

mpv itself is LGPL-2.1-or-later, but this build also contains GPL-only
libraries (among them x264, x265, Xvid and Rubber Band) alongside FFmpeg,
OpenSSL 3 (Apache-2.0), dav1d, libaom, SVT-AV1 and LuaJIT, so the DLL as a
whole is distributed under the **GPL v3**. Its source is the mpv commit above
plus the sources the zhongfly build fetched (its build log, linked from the
mirror release, lists them); anyone receiving a Hydra release can get both from
those links.

### Compiled into `hydra.exe` (Rust crates)

| License | Crates |
|---|---|
| MIT OR Apache-2.0 | base64, itoa, proc-macro2, quote, serde, serde_core, serde_derive, serde_json, syn, windows, windows-collections, windows-core, windows-future, windows-implement, windows-interface, windows-link, windows-numerics, windows-result, windows-strings, windows-threading |
| MIT | webview2-com, webview2-com-macros, webview2-com-sys, zmij |
| ISC | libloading |
| Unlicense OR MIT | memchr |
| (MIT OR Apache-2.0) AND Unicode-3.0 | unicode-ident |

### Bundled into the UI (`ui/`)

| License | Package |
|---|---|
| MIT | Vue 3 (vue and its @vue/* runtime packages) |

## Used, not shipped

Hydra runs these if they are installed; they are not included in releases.

| Software | License | Used for |
|---|---|---|
| [Streamlink](https://streamlink.github.io/) | BSD-2-Clause | Resolving Twitch streams |
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) | Unlicense | YouTube streams (via mpv's ytdl hook) |
| [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) | Microsoft software license | Drawing the UI |
