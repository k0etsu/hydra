# Hydra

Watch several live streams (Twitch, YouTube) at once in one window, laid out in an
auto-sizing grid. Each stream is decoded by its own [mpv](https://mpv.io/) instance and
composited straight into the UI on the GPU.

Windows only. A personal project.

## Features

- Near-square auto grid; drag tiles to reorder.
- Built-in title bar: the add bar doubles as the window's title bar (drag its empty space,
  double-click to maximize), with the input centered and the window buttons on the right.
  Snapping, edge resizing and Win+arrow keys work as usual.
- Click a tile to focus it: it's the only one with audio, and muted tiles skip audio
  decoding entirely.
- Per-tile mute, reload and remove; each tile shows the channel name and current stream
  title.
- Per-tile volume, 0-150%: drag the slider in the tile's hover bar, or scroll over the
  tile (2% per notch). The tick on the slider marks 100%; past it is a boost.
  Remembered per channel, so re-adding a channel brings its volume back.
- Per-tile audio compressor (`C`) for streams whose mix is too quiet: lifts the overall
  level and tames peaks, with no added delay. Shown as COMP in the hover bar;
  remembered per channel.
  Media keys (play/pause/next) never control Hydra.
- Favorites: ♡ on a tile saves its channel (a YouTube video link saves the channel
  behind it). ☰ opens the favorites panel, which shows who's live (checked on open and
  every 2 minutes while open); click one to open it, or focus it if it's already open.
- Automatic reconnect with exponential backoff (3s → 30s) when a stream drops, fails to
  start, or stalls for 10s.
- The layout is saved and restored on the next launch.

## Requirements

To run a release: Windows 10/11 (64-bit) with the
[WebView2 runtime](https://developer.microsoft.com/microsoft-edge/webview2/), which current Windows
already has. Everything else ships in the zip.

To build it:

- [Rust](https://rustup.rs/) and [Node.js](https://nodejs.org/) (v24 used in development).
- `libmpv-2.dll`, which isn't in git (~120 MB). `npm run fetch-libmpv` downloads the pinned
  build (see [libmpv.json](libmpv.json)), checks its SHA-256 and puts it at
  `src-tauri/resources/libmpv-2.dll`.
- The bundled programs, also not in git: `npm run fetch-tools` downloads the versions pinned in
  [tools.json](tools.json) into `src-tauri/tools/`:
  - [streamlink](https://streamlink.github.io/) resolves Twitch channels to playable stream URLs.
  - [yt-dlp](https://github.com/yt-dlp/yt-dlp), for YouTube. YouTube links go to mpv as-is and
    its built-in ytdl hook resolves them (streamlink's YouTube support is unreliable).
  - [Deno](https://deno.com/), the JavaScript runtime yt-dlp needs for YouTube.

  Hydra puts its `tools/` folder first on its own `PATH`, so these are what it runs; copies
  installed on the PC are the fallback. It updates the bundled yt-dlp at most once a day.

## Running

```sh
npm install
npm run fetch-libmpv
npm run fetch-tools
npm start
```

`npm start` runs the Vite dev server (port 1420, with hot reload) and `cargo run`
together. Debug builds load the UI from the dev server.

Type into the bar at the top and press **Enter** (or **+**). What you type decides the
platform:

| Input | Plays |
|---|---|
| `name` | that Twitch channel |
| `@handle` | whatever that YouTube channel is currently streaming |
| a Twitch link | that Twitch channel |
| a YouTube channel link (`/@handle`, `/channel/…`) | same as `@handle` |
| a YouTube video link (`watch?v=…`, `youtu.be/…`) | that video |

A channel that isn't live shows as offline (checked every minute) and starts by itself
once a stream begins. When a stream ends, its tile fades out its last frame and goes
offline the same way; a YouTube video link that plays to its end says so and waits for
reload.

### Keyboard shortcuts

Click a tile to select it (outlined, and the only one with sound). Shortcuts are ignored
while typing in the input bar.

| Key | Action |
|---|---|
| `M` | Mute/unmute the selected tile (it stays selected) |
| `C` | Toggle the selected tile's audio compressor |
| `F` | Fullscreen the selected tile (fills the monitor, nothing else shown); `F` again to exit |
| `Esc` | Exit fullscreen; otherwise close the favorites panel; otherwise deselect and mute everything |

### Building the executable

```sh
npm run package
```

This builds the frontend and a release exe, then assembles a self-contained folder:

```
release/hydra/
├── hydra.exe
├── ui/                     built frontend
├── resources/libmpv-2.dll
├── tools/                  streamlink, yt-dlp, Deno and their licenses
├── LICENSE.txt
└── THIRD_PARTY_NOTICES.md
```

Copy the whole folder anywhere and run `hydra.exe`; it needs nothing else installed.
Release builds serve `ui/` to the page as `https://hydra.example/` through WebView2's
virtual host mapping, so no dev server is needed.

Pushing a `v*` tag (e.g. `v0.2.0`) runs the [Release workflow](.github/workflows/release.yml), which
does the same on GitHub Actions and publishes `hydra-<tag>-windows-x64.zip` as a GitHub release.

### Updating libmpv

The build comes from [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild) (the plain
`mpv-dev-x86_64` archive, which runs on any 64-bit CPU). zhongfly only keeps about a month of
builds, so the release workflow mirrors the pinned archive as a release of this repo the first
time it runs. To move to a newer build, update every field in `libmpv.json` from the new
zhongfly release (its `sha256.txt` has the checksum), run `npm run fetch-libmpv`, and test.

### Debug info

**Show debug info** at the bottom of the favorites sidebar adds a line to each tile, shown on
hover: which renderer draws it (GPU or software) and which decoder mpv uses (`nvdec`,
`d3d11va-copy`, or "software decode" when nothing on the GPU could decode it). It's remembered
between launches.

### Environment variables

| Variable | Effect |
|---|---|
| `HYDRA_FORCE_SW=1` | Skip the GPU renderer and use software rendering for every tile. |
| `HYDRA_HWDEC=<mpv hwdec value>` | Use this decoder setting instead of the default (`nvdec,d3d11va-copy` for the GPU renderer, `nvdec-copy,d3d11va-copy,dxva2-copy` for software rendering), e.g. `d3d11va-copy` or `no`. |
| `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333` | Exposes the page to Chrome DevTools at `localhost:9333`. Handy for debugging. |

## How it works

The app isn't Tauri anymore, despite the `src-tauri/` folder name. It creates its own
Win32 window and hosts WebView2 through a *composition controller*. That puts the page
into a DirectComposition visual tree the app owns, so native video can be layered into
the same tree as the page.

```
Vue UI (src/) ──postMessage──▶ host.rs ──▶ commands.rs ──▶ one player per tile
      ▲                                                        │
      └──────────── PostWebMessageAsJson (bridge.rs) ◀─────────┘
```

### Renderers

Every tile tries the **GPU renderer** first and falls back to the **software renderer**
by itself if the GPU one can't start.

- **GPU** (`gpu_video.rs`, `GpuTile.vue`): mpv decodes on the GPU and renders through its
  OpenGL API into a texture. That texture is shared with Direct3D 11 via
  `WGL_NV_DX_interop2`, copied into a composition swap chain, and shown as a
  DirectComposition visual positioned over the tile's DOM placeholder. Frames never
  touch the CPU or the IPC bridge, so cost doesn't grow with tile size.
- **Software** (`mpv.rs`, `Tile.vue`): mpv renders raw pixels on the CPU, which are sent
  base64-encoded over IPC and painted onto a `<canvas>`. Slower, and it gets choppier as
  tiles get bigger, but it works without the GPU interop extension.

The video visual sits *below* the page in the composition tree. WebView2's background is
transparent and GPU tiles paint nothing opaque over their video area, so the video shows
through and the page's status text and hover controls draw on top of it, just like
software tiles. Wherever neither the page nor a video draws, the window's own dark
background shows.

### Source map

| Path | Role |
|---|---|
| `src-tauri/src/host.rs` | Main window, WebView2 composition hosting (transparent background), input forwarding, IPC dispatch, DirectComposition task queue |
| `src-tauri/src/bridge.rs`, `src/bridge.ts` | Custom IPC transport (replaces Tauri's `invoke`/`Channel`) |
| `src-tauri/src/commands.rs` | IPC commands; the tile map and GPU → SW fallback |
| `src-tauri/src/gpu_video.rs` | GPU renderer |
| `src-tauri/src/mpv.rs` | Software renderer |
| `src-tauri/src/streamlink.rs` | Channel → stream URL resolution |
| `src/useTiles.ts` | Tile state, playback lifecycle, reconnect, GPU tile bounds tracking |
| `src/components/` | Add-stream bar, tile grid, `Tile.vue` (SW), `GpuTile.vue` (GPU) |

The saved layout lives at `%APPDATA%\hydra\layout.json`, favorites at
`%APPDATA%\hydra\favorites.json`, volumes at `%APPDATA%\hydra\volumes.json`, compressor settings at
`%APPDATA%\hydra\compressor.json`, and the
WebView2 profile at
`%TEMP%\hydra-webview2`.

## Limitations

- No automated tests.

## License

Copyright (C) 2026 k0etsu

Hydra is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version. See [LICENSE](LICENSE).

It's GPL because release builds ship a GPL build of libmpv. Third-party licenses are listed
in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
