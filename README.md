# Hydra

Watch several live streams at once, Twitch and YouTube side by side, in one window. Each
stream gets its own tile in a grid that sizes itself to fit; pick the one you want to hear,
save your favorite channels, and Hydra remembers your layout for next time.

Every stream is played by its own [mpv](https://mpv.io/) instance and drawn straight onto
the screen by the GPU, so a wall of 1080p streams stays smooth.

**Windows 10/11, 64-bit.** · [Download the latest release](https://github.com/k0etsu/hydra/releases/latest)

- [Download and run](#download-and-run)
- [Using Hydra](#using-hydra)
- [Troubleshooting](#troubleshooting)
- [Building from source](#building-from-source)
- [How it works](#how-it-works)
- [License](#license)

## Download and run

1. Download `hydra-<version>-windows-x64.zip` from the
   [latest release](https://github.com/k0etsu/hydra/releases/latest).
2. Unzip it somewhere you can write to, like `Documents` or your desktop. Not `Program Files`:
   Hydra keeps its YouTube support up to date by updating files in its own folder.
3. Run `hydra.exe`.

Nothing else needs to be installed. Everything Hydra uses (the mpv video player, streamlink
for Twitch, yt-dlp and Deno for YouTube) is in the zip. The one exception is Microsoft's
WebView2 runtime, which draws Hydra's window and is already part of Windows 11 and up-to-date
Windows 10. If it's missing, Hydra tells you where to get it.

Hydra isn't code-signed, so the first time you run it Windows may show **"Windows protected
your PC"**. Click **More info → Run anyway**.

**Updating:** when a new version is out, a dot appears on the gear at the top right; Settings
has a link to it. Download the new zip and replace the old folder. Your channels and settings
are stored separately (see [Where Hydra keeps its data](#where-hydra-keeps-its-data)), so they
carry over.

**Uninstalling:** delete the folder, plus `%APPDATA%\hydra` and `%TEMP%\hydra-webview2` if you
want your settings gone too.

## Using Hydra

### Adding streams

Type into the box at the top of the window and press **Enter** (or click **+**). What you
type decides what plays:

| You type | Hydra plays |
|---|---|
| `name` | That Twitch channel |
| `@handle` | Whatever that YouTube channel is streaming right now |
| A Twitch link (`twitch.tv/name`) | That Twitch channel |
| A Twitch VOD or clip link (`twitch.tv/videos/…`, `clips.twitch.tv/…`) | That video |
| A YouTube channel link (`youtube.com/@handle`, `/channel/…`) | Same as `@handle` |
| A YouTube video link (`watch?v=…`, `youtu.be/…`) | That video, past stream or live stream |
| A Holodex link (`holodex.net/watch/…`) | That YouTube video |

To add several at once, separate them with spaces or commas: `xqc, shroud, @lofigirl`. As
you type, the box suggests your favorites and channels you've watched lately; pick one with
the arrow keys and **Enter**, or click it. `/` or `Ctrl`+`L` takes you to the box.

There are two quicker ways:

- **Paste.** Copy a Twitch or YouTube link (or an `@handle`) and press `Ctrl`+`V` anywhere in
  Hydra. A bare name goes into the box for you to confirm with **Enter**, since any copied
  word could look like one. Other text is ignored.
- **Drag.** Drag a link, or the icon at the left of your browser's address bar, into Hydra,
  and drop it anywhere to add it. To play it in a tile instead, drop it in the middle of that
  tile (a box shows where), or hold `Shift` as you drop it anywhere on the tile.

Each stream becomes a tile, and the grid rearranges itself to fit. Drag a tile onto another
to swap their places, or use `Ctrl`+`Shift`+arrows.

A channel that isn't live shows as **offline**. Hydra checks again every minute and starts
playing by itself as soon as the stream begins. When a live stream ends, its tile fades out
and goes back to waiting the same way. If a stream drops or stalls, Hydra reconnects on its
own. A YouTube link to a scheduled live stream or premiere waits the same way, showing its
thumbnail, title and channel, and when it starts; until half an hour before then, it checks
every half hour instead of every minute. An offline YouTube channel shows its next
scheduled stream the same way, if it has one, and otherwise its avatar. An offline Twitch
channel shows its offline image, or else its profile picture, and its last stream's title.

**Delay:** live streams play as close to live as they safely can. Twitch channels use Twitch's
low-latency mode, as the Twitch site does. A stream that's behind, right after it opens or
after a hiccup, plays a little faster (up to 8%, at the same pitch) until it's about a second
from the newest part of the stream it can have. One whose parts come in a little slower than
real time plays a little slower instead, so it doesn't freeze. Each time a stream runs out
anyway, Hydra keeps another 0.1 s in hand, and gives it back after each minute it doesn't. The
speed changes gradually, so you don't hear it jump.

**Twitch ads** are skipped. During an ad break the tile says so and holds the last picture;
the stream comes back by itself once it's over.

### Tiles

Hover a tile to see its channel name, stream title and controls. Left of the volume slider, a
video shows where you are and its length, and a live stream how long it has been live
(**1:02:03**, or **2d 4:05:06** past a day), counted from when the stream itself began, not
from when you opened it; point at it for the time it started. Controls, from left to right:

- **Volume slider**: click or drag it. It goes up to 150%; the tick marks 100%, and past it
  is a boost for quiet streams.
- **Mute**
- **♡**: save the channel to your favorites (not on videos).
- **Reload**: restart the stream, or start a video over.
- **✕**: remove the tile.

**Scrolling** the mouse wheel over a tile also changes its volume, 2% per notch.

**Right-click** a tile for a menu with all of this and more: fullscreen, the compressor, its video
quality, opening the stream in your browser (for its chat, say), copying its link, and opening the
live stream of a video's channel. A quality you choose is remembered for that channel.

Leave the mouse still over a playing tile for 3 seconds and the pointer and the hover bar fade
away, like in a video player; move it to bring them back. Resting on the hover bar keeps it up.

### Videos (VODs)

Past broadcasts, clips and YouTube videos load paused, showing their thumbnail (not clips)
until they first play or skip; click **▶** to play. Clicking a paused
video in another tile selects it and plays it, and clicking the selected video pauses or plays
it. The keyboard works on the selected video too: **Space** pauses or plays, **← / →** skip 5
seconds and **↓ / ↑** 60 seconds.

The line along the bottom of a tile marks it as a video and shows how far in you are; live
streams don't have one. Point at it to see times, and click or drag to jump. A paused video
shows its length in the corner, and the hover bar shows the position and length.

Some YouTube videos come with dubs YouTube made automatically. Hydra always plays the
original audio, as your browser does.

Hydra remembers where you were in a video. After a restart, or when you add the same video
again, it's back at that point, paused. One you watched for less than a minute, or to the end,
starts from the beginning. If the link you add has a time in it (`t=1h2m5s`), it starts there.

When a video ends, its tile says so; **reload** plays it again. On a video that's still playing,
**reload** starts it over. ♡ on a video saves the channel it belongs to.

Live streams can't be paused or skipped.

### Sound

**Click a tile** to select it. It gets an outline and becomes the only one you hear; the
others are muted. Click another tile to switch.

Each channel's **volume** and **compressor** setting is remembered, so they come back
whenever you open that channel again. Channels you haven't set a volume for use the
**default volume** from Settings.

The **compressor** (press **C** on a selected tile) is for streams whose audio is too quiet
overall: it lifts the quiet parts and keeps the loud parts in check, without delaying the
sound. Tiles using it show **COMP** in their hover bar.

Your keyboard's play/pause/next keys never control Hydra.

### Keyboard shortcuts

Shortcuts act on the selected tile, and do nothing while you're typing in the box at the top.
Press `?` in Hydra to see them all, mouse actions included.

| Key | Action |
|---|---|
| `M` | Mute or unmute the selected tile (it stays selected) |
| `C` | Turn the selected tile's audio compressor on or off |
| `Shift`+`T` | With **Chat from Chatterino** on (see [Chat](#chat)): show the selected tile's Twitch chat in Chatterino's own window, and each Twitch tile's you select after it; `Shift`+`T` again stops. If Chatterino isn't running, it starts with the channel's tab; once it is, a split you've set to `/watching` follows the tile you select. Stopping asks Chatterino to empty `/watching`, which only Chatterino builds that support it do; others keep the last channel |
| `F` | Fullscreen the selected tile (fills the monitor); `F` again to go back |
| `D` | The selected tile fills the window, below the title bar; `D` again to go back |
| `T` | Show or hide the chat panel (see [Chat](#chat)) |
| `S` | Switch between the grid and one big tile (the selected one) with the others in a strip along the bottom. Clicking a tile in the strip swaps it with the big one |
| `Ctrl`+arrow | Select the tile to the left, right, above or below (in fullscreen: show it). With one big tile, `Ctrl`+`←`/`→` bring the previous or next tile into the big spot |
| `Ctrl`+`Shift`+arrow | Move the selected tile that way, swapping places with the tile there |
| `/` or `Ctrl`+`L` | Go to the box at the top |
| `Ctrl`+`V` | Add the Twitch or YouTube link you copied (a name goes into the box) |
| `Space` | Pause or play a video |
| `←` / `→` | Skip a video back or forward 5 seconds |
| `↓` / `↑` | Skip a video back or forward 60 seconds |
| `?` | Show or hide the shortcuts panel (also under **Help** in Settings) |
| `Esc` | Close a dialog; otherwise leave fullscreen or the filled window; otherwise close the favorites panel; otherwise deselect and mute everything |

### Chat

`T` (or **Show chat** in a tile's right-click menu) opens a chat panel at the right of the
window, and the tiles make room for it. It shows the selected tile's live chat, the way Twitch
and YouTube show it on their own pages, and switches when you select another tile. Twitch
channels and YouTube live streams have one; videos don't. Drag its left edge to make it wider
or narrower; Hydra remembers the width, and whether it was open.

Twitch's and YouTube's chats are known to take more and more memory the longer they're open, so
Hydra keeps only one loaded, none while the panel is closed or a tile is fullscreen, and checks
the chat's memory every minute. Once it has twice what it took at first (and at least 500 MB),
the chat starts over in a fresh process, which takes a few seconds.

#### Chat from Chatterino

With **Chat from Chatterino** on in Settings, the panel shows a split from
[Chatterino](https://chatterino.com) instead, which starts if it isn't running, and `Shift`+`T`
works. It takes a Chatterino build that can embed a split in another window. Turning it on or off
closes the chat, and Chatterino stops following.

YouTube chat there comes from a Chatterino plugin that comes with Hydra. The first time the panel
shows a YouTube chat, Hydra puts the plugin in Chatterino's `Plugins` folder
(`%APPDATA%\Chatterino2\Plugins\hydra-youtube-chat`) and asks you to turn it on: in Chatterino's
settings, under **Plugins**, turn on plugins, then enable **Hydra YouTube chat** and allow what it
asks for: network access (to read the chat) and reading its own folder (where Hydra says which chat
to show). Close Chatterino's settings and come back to Hydra, and the chat shows. When a newer Hydra
brings a newer plugin, Hydra updates the files and the panel asks you to reload the plugin there. A
portable Chatterino keeps its plugins elsewhere: copy the `chatterino\hydra-youtube-chat` folder from
Hydra's folder into its `Plugins` folder.

The plugin's split is named `hydra_youtube_chat`, since Chatterino embeds only Twitch channels. While
the channel isn't live, the panel says so and the chat shows once it is; the chat of a finished stream
isn't shown.

### Favorites

Click **♡** on a tile to save its channel. Videos have no ♡; right-click one and choose **Open
channel's live stream** to save its channel from there. Open the favorites panel with **☰** (top left) to see who's live right now (a red
dot). The panel rechecks every 2 minutes while it's open, a few channels at a time. Click a channel to open it, or to
jump to it if it's already in a tile. Clicking anywhere outside the panel closes it.

### Settings

The **gear** at the top right opens Settings, in four tabs: **General** (volume, quality,
pausing, chat), **Updates**, **Troubleshooting** (debug info, the log, keyboard shortcuts) and
**Advanced** (decoding). A dot
on the Updates tab, as on the gear, means a new release is out.

- **Default volume**: the volume for every channel you haven't set one for, including ones
  already open. Channels you've adjusted keep their own volume.
- **Video quality**: the highest quality to play, 1080p unless you change it, for every channel
  you haven't chosen one for.
- **Pause when you select another tile**: off unless you turn it on. When it's on, a playing
  video pauses as soon as you click another tile or press **Esc**. Live streams never pause.
- **Updates**: Hydra looks for a new release every time it starts, and once a day while it
  stays open (one request to GitHub, in the background). When there is one, a dot appears on the
  gear, and Settings offers **Update**, **What's new** (the release page in your browser) or
  **Skip** for that version. **Update** downloads the release (about 200 MB) into an `update`
  folder next to `hydra.exe`, checks it against the SHA-256 GitHub lists for it, and unpacks it
  while you keep watching. Then **Restart to update** closes Hydra, puts the new version in its
  folder and opens it again, with your tiles as they were; if a file can't be replaced,
  everything stays as it was. Your settings and favorites are kept elsewhere
  (`%APPDATA%\hydra`), so they're untouched. Hydra never updates without you clicking. If its
  folder can't be written to (Program Files, say), get the update from the release page
  instead. Versions before 1.1.0 can't update themselves: download 1.1.0 by hand once.
  **Check now** checks right away, and **Check automatically** turns the automatic checks off. (yt-dlp is separate: see
  [Troubleshooting](#troubleshooting).)
- **Show debug info**: see [Troubleshooting](#troubleshooting).
- **Draw with ANGLE** and **Decoder**: see [Decoding](#decoding).

Press **Esc** or click outside the dialog to close it.

### The window

The bar along the top is also the window's title bar: drag its empty space to move the
window, double-click it to maximize, and use the buttons on the right to minimize, maximize
or close. Snapping to screen edges, resizing from the edges and Win+arrow keys work as usual.

Hydra reopens with the same streams, layout and window position you left it with, and videos
where you were in them.

## Troubleshooting

**A stream won't load.** The tile says why when Hydra knows. If the channel is offline, Hydra
keeps checking every minute; if the connection failed, it keeps trying, every 30 seconds at
most, and every 5 minutes once it has failed for a few minutes. If YouTube asks this connection
to sign in ("confirm you're not a bot") or a site says it's getting too many requests, Hydra
tries again only every 5 minutes, as asking more often keeps the block going. A VPN or proxy
makes this much more likely. Some videos can't be played at all, like private or
age-restricted ones, as Hydra doesn't sign in to YouTube.

**Something else is wrong.** Settings (the gear at the top right) has a button for the folder
with `hydra.log`. Please attach that file to a
[bug report](https://github.com/k0etsu/hydra/issues). It lists the channels you opened, but
links to the streams themselves are shortened, as they contain your IP address.

**YouTube streams stopped working.** YouTube changes often, and yt-dlp, the program Hydra uses
for YouTube, has to keep up. Hydra updates it from yt-dlp's official releases at most once a
day, so restarting Hydra usually fixes this. If it doesn't, make sure Hydra's folder isn't in
`Program Files` or anywhere else Windows won't let it write to.

**Video is choppy, or Hydra uses a lot of CPU.** Open Settings (the gear at the top right) and
tick **Show debug info**. Hovering a tile then shows how it's being
played, and the height of its picture:

- **GPU · nvdec** or **GPU · d3d11va-copy**: everything runs on your graphics card. This is
  what you want. NVIDIA cards use `nvdec` while video memory allows; everything else uses
  `d3d11va-copy`.
- **software decode**: your graphics card couldn't decode this stream, so the CPU does it.
- **software render**: Hydra couldn't use the graphics card to draw video, so it draws on the
  CPU, which gets slow with many or large tiles. Updating your graphics driver may help.

Live streams also show how many seconds Hydra has in hand (**buffered**), **catching up**
while one plays a little fast to get closer to live, and **holding back** while one plays a
little slow so it doesn't run out.

A lower **video quality** in Settings helps in every case, and hardly shows on small tiles.

Hydra has been tested on NVIDIA and AMD. If it misbehaves on your hardware, a
[bug report](https://github.com/k0etsu/hydra/issues) with what debug info says is very welcome.

**"Hydra couldn't start".** Only one copy of Hydra can run at a time; close the other one first.

### Where Hydra keeps its data

| What | Where |
|---|---|
| Open streams and their order | `%APPDATA%\hydra\layout.json` |
| Favorites | `%APPDATA%\hydra\favorites.json` |
| The last 30 channels you watched, for suggestions | `%APPDATA%\hydra\recent.json` |
| Per-channel volume | `%APPDATA%\hydra\volumes.json` |
| Per-channel quality | `%APPDATA%\hydra\qualities.json` |
| Where you were in the last 500 videos | `%APPDATA%\hydra\positions.json` |
| Per-channel compressor setting | `%APPDATA%\hydra\compressor.json` |
| Settings (default volume and quality, updates, debug info, decoding) | `%APPDATA%\hydra\settings.json` |
| Window size and position | `%APPDATA%\hydra\window.json` |
| Log, and the one before it once it gets big | `%APPDATA%\hydra\hydra.log`, `hydra.old.log` |
| Browser data for Hydra's window | `%TEMP%\hydra-webview2` |

## Building from source

### Requirements

- Windows 10/11, 64-bit
- [Rust](https://rustup.rs/) (rustup installs the version in `rust-toolchain.toml` by itself)
- [Node.js](https://nodejs.org/) 24

The binaries Hydra ships aren't stored in git. Two scripts download the exact versions this
repo pins, check their SHA-256 checksums, and put them in place:

| Command | Downloads | Pinned in |
|---|---|---|
| `npm run fetch-libmpv` | `libmpv-2.dll` (the mpv player library) → `host/resources/` | [libmpv.json](libmpv.json) |
| `npm run fetch-tools` | streamlink, yt-dlp, Deno and ANGLE → `host/tools/` | [tools.json](tools.json) |

### Run in development

```sh
npm install
npm run fetch-libmpv
npm run fetch-tools
npm start
```

`npm start` runs the Vite dev server (port 1420, with hot reload) and a debug build of the
app together. Debug builds load the UI from the dev server.

### Tests

| Command | What it does |
|---|---|
| `npm run check` | Type check, lint and unit tests. GitHub runs the same on every push. |
| `npm run smoke` | Builds a release exe and drives it through its main features on both renderers: playback, skipping, reload, fullscreen, menus, closing, catching up on live streams. Also puts it through streams that fail: offline, broken off, deleted, ad breaks; and checks that the window can be dragged and resized and comes back where it was, that videos continue where you left them, and the ways to add streams (pasting, dropping, suggestions). Works offline with generated videos, and leaves your own Hydra, its data and your mouse alone. |
| `npm run bench` | CPU, GPU and memory use with 1, 4 and 9 tiles, to compare before and after a change (`npm run bench -- sw` for the software renderer). |

### Build a release

```sh
npm run package
```

This builds the UI and a release `hydra.exe`, then assembles the same folder the release zip
contains:

```
release/hydra/
├── hydra.exe
├── ui/                     the built UI
├── resources/libmpv-2.dll
├── tools/                  streamlink, yt-dlp, Deno, ANGLE and their licenses
├── LICENSE.txt
├── THIRD_PARTY_LICENSES.txt
└── THIRD_PARTY_NOTICES.md
```

Pushing a tag like `v1.0.0` runs the [Release workflow](.github/workflows/release.yml), which
does the same on GitHub Actions and publishes `hydra-<tag>-windows-x64.zip` as a GitHub
release (a pre-release for tags like `v1.0.0-rc.1`, which the update notice ignores). Update the version in `package.json` and `host/Cargo.toml` first. Running the
workflow by hand (Actions → Release → Run workflow) builds the zip as a workflow artifact
without publishing anything.

### Updating the pinned binaries

- **libmpv** comes from [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild): the
  plain `mpv-dev-x86_64` archive, which runs on any 64-bit CPU. zhongfly only keeps about a
  month of builds, so the release workflow mirrors the pinned archive as a release of this
  repo the first time it runs. To move to a newer build, update every field in `libmpv.json`
  from the new zhongfly release (its `sha256.txt` has the checksum), then run
  `npm run fetch-libmpv` and test.
- **streamlink, yt-dlp and Deno**: update the `tag`, `asset` and `sha256` of an entry in
  `tools.json` (the checksum is the SHA-256 digest GitHub shows for the release asset), then
  run `npm run fetch-tools` and test. Releases also update the bundled yt-dlp by themselves at
  runtime.

### Environment variables

| Variable | Effect |
|---|---|
| `HYDRA_FORCE_SW=1` | Skip the GPU renderer and use the software renderer for every tile. |
| `HYDRA_TOOLS=<folder>` | Look for streamlink, yt-dlp, Deno and ANGLE in this folder instead of `tools/`. |
| `HYDRA_HWDEC=<value>` | Use this [mpv `hwdec`](https://mpv.io/manual/stable/#options-hwdec) setting instead of the default (see [Decoding](#decoding)), e.g. `d3d11va-copy` or `no`. |
| `HYDRA_VRAM_MB=<megabytes>` | Pretend this much video memory is available when choosing a decoder. |
| `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333` | Exposes the UI to Chrome DevTools at `localhost:9333`. |
| `HYDRA_VERSION_OVERRIDE=0.1.0` | At build time (`npm start`, `npm run package`): pretend to be that version, to try the update notice. Development builds only check for updates when you click **Check now**. |

## How it works

Hydra is a Rust program (`host/`) with a Vue 3 page as its UI (`src/`). It creates its own Win32
window and hosts WebView2 through a *composition controller*, which puts the page into a
DirectComposition visual tree that Hydra owns. That's what lets native video sit in the same tree as the page.

```
Vue UI (src/) ──postMessage──▶ ipc.rs ───▶ commands.rs ──▶ one mpv player per tile
      ▲                                                        │
      └──────────── PostWebMessageAsJson (ipc.rs) ◀────────────┘
```

### Renderers

Every tile tries the **GPU renderer** first and falls back to the **software renderer** by
itself if the GPU one can't start.

- **GPU** (`gpu_video.rs`, `GpuVideo.vue`): mpv renders through its OpenGL API into a texture
  that's shared with Direct3D 11 via `WGL_NV_DX_interop2` (supported by NVIDIA, AMD and Intel
  drivers), copied into a composition swap chain, and shown as a DirectComposition visual
  positioned under the tile's place in the page. Frames never touch the CPU or the IPC
  bridge, so the cost doesn't grow with tile size. With **Draw with ANGLE** on (Settings,
  Advanced; new, so off by default), tiles that don't get `nvdec` use
  [ANGLE](https://chromium.googlesource.com/angle/angle) (`angle.rs`, `tools/angle/`) for
  OpenGL instead: OpenGL ES drawn with Direct3D 11 on the tile's own device, into a texture
  that's copied into the swap chain the same way. mpv's `d3d11va` can then hand its frames
  to the renderer directly, on any GPU. If ANGLE doesn't start, the tile goes on as before.
- **Software** (`sw_video.rs`, `SwVideo.vue`): mpv renders raw pixels on the CPU, which are sent
  base64-encoded over IPC and painted onto a `<canvas>`. Slower, and choppier as tiles get
  bigger, but it works without the GPU interop.

The video visual sits *below* the page. WebView2's background is transparent and GPU tiles
paint nothing opaque over their video area, so the video shows through while the page's
status text and hover controls draw on top of it. Wherever neither draws, the window's own
dark background shows.

### Decoding

With the GPU renderer, each tile picks a decoder when it's added:

| | Works on | Video memory per tile | Frames go |
|---|---|---|---|
| `nvdec` | NVIDIA | about 580 MB | straight to the renderer |
| `d3d11va`, with ANGLE | any GPU | less than `d3d11va-copy` | straight to the renderer |
| `d3d11va-copy` | any GPU | about 200 MB | through regular memory, which takes more CPU |

NVIDIA cards use `nvdec` for as many tiles as comfortably fit (all of a 9-tile grid with 8 GB,
three tiles with 4 GB) and the others for the rest: `d3d11va` with ANGLE on (see
[Renderers](#renderers)), else `d3d11va-copy`. mpv loads NVIDIA's CUDA runtime again for every
`nvdec` tile, hence the size. mpv's direct `d3d11va` and `dxva2` modes don't work with the
regular OpenGL context, only with ANGLE's. With four 1080p tiles on one PC, ANGLE's `d3d11va`
took a fifth of the CPU and a quarter of the GPU's 3D work that `d3d11va-copy` did. The software
renderer uses `d3d11va-copy`.

To use ANGLE, turn on **Draw with ANGLE** in Settings, under Advanced. The tiles' debug info
shows `d3d11va` for the ones that got it.

To try another decoder, pick one under **Decoder** there: `nvdec` (NVIDIA only), `d3d11va`
(with ANGLE only), `d3d11va-copy`, `dxva2-copy`, `vulkan-copy`, or Software, where the CPU
decodes. Every tile then uses it, `nvdec` past the video memory budget too; **Automatic**
goes back to Hydra's choice. Tiles you add use the new setting right away, the open ones the
next time Hydra starts.
Any other [mpv `hwdec`](https://mpv.io/manual/stable/#options-hwdec) value, such as
`"nvdec-copy"`, can go in `"decoder"` in `%APPDATA%\hydra\settings.json` with Hydra closed (it
saves the file over your change otherwise); the list shows it too. The `HYDRA_HWDEC` environment
variable does the same and comes first.

### Turning a channel into a stream

- **Twitch:** `streamlink --json` finds whether a channel is live, its name, stream title and
  qualities. A live channel then plays through streamlink as a relay (`relay.rs`): it serves
  the stream to mpv over local HTTP, on `127.0.0.1` only, fetching the parts of the stream
  Twitch announces ahead of time (low-latency mode) and leaving out ads. Twitch videos and
  clips play from the URL streamlink finds.
- **YouTube:** `yt-dlp` (with Deno for YouTube's JavaScript challenges) finds what a channel is
  streaming and returns the stream's master HLS manifest, which mpv plays directly. YouTube
  live streams only offer audio and video as separate tracks; playing the master manifest
  keeps them on one timeline, so they stay in sync. Video links go to mpv as they are, and
  its built-in ytdl hook resolves them with the same yt-dlp.

The quality is a cap on the picture's height (`quality.rs`). streamlink lists Twitch's qualities
with a link each. For a YouTube channel, yt-dlp's list gives the bitrate that makes mpv pick the
right one from the manifest; for a video link, the cap goes into the format mpv asks yt-dlp for.

Release builds put their `tools/` folder first on Hydra's own `PATH`, so the bundled
streamlink, yt-dlp and Deno are what run; copies installed on the PC are the fallback.

### Source map

| Path | Role |
|---|---|
| `host/src/lib.rs` | Startup: bundled tools on `PATH`, yt-dlp updates, WebView2 check |
| `host/src/host.rs` | Runs the window: its layers, and what other threads want done with them |
| `host/src/window.rs` | The window: title bar, fullscreen, remembering its place |
| `host/src/webview.rs` | Hosting WebView2: mouse, cursor, focus, links dropped in |
| `host/src/ipc.rs`, `src/bridge.ts` | Messages between the page and the host; the list of commands |
| `host/src/commands.rs` | Commands for tiles |
| `host/src/chat.rs` | How much memory the chat takes |
| `host/src/chatterino.rs` | Opening a channel's chat in Chatterino, and putting its split in the chat panel |
| `chatterino-plugin/` | The Chatterino plugin that shows YouTube chat in the chat panel's split |
| `host/src/data.rs` | Hydra's files, and the commands for them |
| `host/src/player.rs` | A tile's player: mpv's settings, events and controls |
| `host/src/gpu_video.rs`, `host/src/gl.rs`, `host/src/angle.rs` | GPU renderer; its OpenGL context, or ANGLE's |
| `host/src/sw_video.rs` | Software renderer |
| `host/src/mpv.rs` | libmpv bindings |
| `host/src/streamlink.rs` | Channel → stream resolution (streamlink, yt-dlp), live checks |
| `host/src/relay.rs` | streamlink relaying a Twitch channel: low latency, no ads |
| `host/src/failure.rs`, `src/failure.ts` | Explaining why a stream won't load |
| `host/src/quality.rs`, `src/quality.ts` | Choosing a video quality |
| `host/src/log.rs`, `src/log.ts` | The log file |
| `src/useTiles.ts` | The open tiles: loading, reconnecting, and everything they can do |
| `src/video.ts` | Getting each tile's video into its place |
| `src/saved.ts` | What's remembered per channel and per video |
| `src/useTileMenu.ts`, `src/useShortcuts.ts` | Right-click menu; keyboard |
| `src/links.ts` | Web links for tiles |
| `src/useFavorites.ts` | Favorites and live checks |
| `src/useSettings.ts`, `src/useUpdates.ts` | App-wide settings; the update check and updating |
| `host/src/update.rs` | Updating in place: download, check, unpack, swap on restart |
| `src/components/` | Title bar (`AddStreamBar.vue`), tile grid, tiles (`Tile.vue`, with the video in `GpuVideo.vue` or `SwVideo.vue`), hover controls, favorites panel, chat panel (`ChatPanel.vue`, or `ChatterinoPanel.vue` for Chatterino's), settings dialog |
| `scripts/` | Fetching pinned binaries, packaging, smoke test and benchmark (`scripts/test/`) |

### Limitations

- Windows only, 64-bit only.
- Twitch and YouTube only.

## License

Copyright (C) 2026 k0etsu

Hydra is free software: you can redistribute it and/or modify it under the terms of the GNU
General Public License as published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version. See [LICENSE](LICENSE).

It's GPL because release builds ship a GPL build of libmpv. Third-party licenses are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
