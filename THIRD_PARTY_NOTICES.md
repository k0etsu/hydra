# Third-party notices

Hydra is licensed under the GNU General Public License v3.0 or later (see
[LICENSE](LICENSE)). It is built on, and release builds ship with, the
software below. Each keeps its own license. The full texts for what's inside
`hydra.exe` and `ui/` are in `THIRD_PARTY_LICENSES.txt` in every release
([scripts/licenses.mjs](scripts/licenses.mjs) collects them).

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

### Compiled into `hydra.exe`

| License | Rust crates |
|---|---|
| MIT OR Apache-2.0 | base64, itoa, proc-macro2, quote, serde, serde_core, serde_derive, serde_json, syn, windows, windows-collections, windows-core, windows-future, windows-implement, windows-interface, windows-link, windows-numerics, windows-result, windows-strings, windows-threading |
| MIT | webview2-com, webview2-com-macros, webview2-com-sys, zmij |
| ISC | libloading |
| Unlicense OR MIT | memchr |
| (MIT OR Apache-2.0) AND Unicode-3.0 | unicode-ident |

Also the Rust standard library (MIT OR Apache-2.0) and Microsoft's WebView2
loader (BSD-3-Clause), which comes with webview2-com-sys.

### Bundled programs (`tools/`)

Pinned in [tools.json](tools.json). Hydra runs these as separate programs.

| Software | License | Used for | License files in the release |
|---|---|---|---|
| [Streamlink](https://streamlink.github.io/) 8.6.3, [portable Windows build](https://github.com/streamlink/windows-builds) | BSD-2-Clause | Resolving Twitch streams | `tools/streamlink/LICENSE.txt`; the build's own Python (PSF-2.0), FFmpeg (GPL-3.0) and Python packages carry theirs under `tools/streamlink/` |
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) 2026.12.12 | Unlicense | YouTube streams (via mpv's ytdl hook) | `tools/licenses/yt-dlp-LICENSE`, `tools/licenses/yt-dlp-THIRD_PARTY_LICENSES.txt` (what's packed into yt-dlp.exe) |
| [Deno](https://deno.com/) 2.9.9 | MIT | JavaScript runtime yt-dlp needs for YouTube | `tools/licenses/deno-LICENSE.md` |
| [ANGLE](https://chromium.googlesource.com/angle/angle) (`libEGL.dll`, `libGLESv2.dll`), Chromium's build as shipped in [Electron](https://github.com/electron/electron) 43.10.1 | BSD-3-Clause | OpenGL ES on Direct3D 11, for the GPU renderer's ANGLE route | `tools/licenses/angle-LICENSE` |

Hydra updates the bundled yt-dlp from yt-dlp's official releases at most once a day.

### Bundled into the UI (`ui/`)

| License | Package |
|---|---|
| MIT | Vue 3 (vue and its @vue/* runtime packages) |

## Used, not shipped

| Software | License | Used for |
|---|---|---|
| [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) | Microsoft software license | Drawing the UI. Part of Windows 11 and current Windows 10; Hydra says so if it's missing. |
