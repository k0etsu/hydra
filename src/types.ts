export type Platform = "twitch" | "youtube";

export interface TileState {
  id: string;
  platform: Platform;
  channel: string;
  muted: boolean;
  // 0-150, remembered per channel (see useTiles.ts).
  volume: number;
  // Quality cap chosen for this channel (quality.ts); null: the default.
  quality: number | null;
  // The heights the stream comes in, best first, and the one playing.
  qualities?: number[];
  height?: number;
  // Audio compressor on (C), remembered per channel.
  compressor: boolean;
  // Which renderer the host started for the tile: GPU, or software if that
  // couldn't start. Unknown for a moment after adding it.
  renderer?: "gpu" | "sw";
  // ended: a YouTube video link played to its end (a channel that stops
  // streaming goes "offline" instead, and is rechecked).
  status: "loading" | "playing" | "reconnecting" | "offline" | "ended" | "error";
  errorMessage?: string;
  // Channel display name and stream title, once known (PlayerEvent Metadata).
  author?: string;
  title?: string;
  // YouTube only: the channel behind a tile opened from a video link.
  channelUrl?: string;
  // YouTube only: the video playing, for its live chat.
  videoId?: string;
  // While it's offline: the picture to show (a Twitch channel's offline
  // image, a scheduled YouTube stream's thumbnail), else the channel's
  // avatar, and when a scheduled stream starts (ms since 1970): the tile's
  // own, or a channel's next one.
  thumbnail?: string;
  avatar?: string;
  scheduledAt?: number;
  // When an offline tile checks again, if not in a minute.
  nextCheckAt?: number;
  // A video's thumbnails, best first (see Tile.vue), shown until it first
  // plays or skips (started): until then, mpv may have nothing to show.
  poster?: string[];
  started?: boolean;
  // When a live stream began (ms since 1970), once known.
  startedAt?: number;
  // Live stream or video (VOD), once known (Metadata). mpv can't tell: it
  // reports a live stream's playlist window as its duration.
  live?: boolean;
  // Length in seconds, position, and whether it's paused (Space).
  duration?: number;
  position?: number;
  paused?: boolean;
  // Brief feedback in the middle of the tile ("+5 s"); n restarts it.
  flash?: { text: string; n: number };
  // A Twitch ad break, which Hydra skips: the stream stops until it's over.
  // seconds: its length, 0 if not known.
  adBreak?: { since: number; seconds: number };
  // Live streams: seconds mpv has that haven't played yet, and the speed it
  // plays at to stay close to live (CatchUp in player.rs).
  buffered?: number;
  speed?: number;
  // mpv's current decoder ("nvdec", "d3d11va-copy", ... or "no" for
  // software), shown with debug info on.
  decoder?: string;
}

/** A saved channel. `channel` is in the same form typing it would produce
 * (Twitch name, YouTube @handle or channel /live URL), so opening a
 * favorite is just adding it. */
export interface Favorite {
  platform: Platform;
  channel: string;
  name?: string;
}

export type PlayerEvent =
  | { event: "FileLoaded" }
  | { event: "Renderer"; data: { renderer: "gpu" | "sw" } }
  | { event: "FileEnded"; data: { error: string } }
  | { event: "TimeUpdate"; data: { seconds: number } }
  | { event: "DurationChange"; data: { seconds: number } }
  | { event: "PauseChange"; data: { paused: boolean } }
  | { event: "Ended" }
  | { event: "Qualities"; data: { heights: number[] } }
  | { event: "Height"; data: { lines: number } }
  | { event: "Decoder"; data: { hwdec: string } }
  | { event: "AdBreak"; data: { seconds: number } }
  | { event: "Buffer"; data: { seconds: number; speed: number } }
  | {
      event: "Metadata";
      data: {
        author: string | null;
        title: string | null;
        channel_url: string | null;
        live: boolean | null;
        started: number | null;
        video_id: string | null;
      };
    };

/** A video (VOD), rather than a live stream. */
export function isVod(tile: TileState): boolean {
  return tile.live === false && (tile.duration ?? 0) > 0;
}

const MINUTE = 60_000;
const SHORTLY_BEFORE = 30 * MINUTE;

/** How long an offline tile waits before checking again: a minute, or for a
 * scheduled video (`videoStartsAt`), every half hour until half an hour
 * before it starts. A channel can go live any time; a video it has scheduled
 * can't start much earlier than planned. */
export function recheckDelay(videoStartsAt: number | undefined, now: number): number {
  if (videoStartsAt === undefined) return MINUTE;
  return Math.min(SHORTLY_BEFORE, Math.max(MINUTE, videoStartsAt - SHORTLY_BEFORE - now));
}

// As long as the last skip's flash shows (PlaybackOverlay.vue).
const SKIP_RUN_MS = 800;

export interface SkipRun {
  /** Where the video was when the skips began, and how far they've gone. */
  from: number;
  total: number;
  at: number;
}

/** Skips in a row add up, so their flash shows how far they went in all
 * ("+5 s", "+10 s"...), which stops at the video's start and end. A skip
 * after the last one's flash is gone starts over, from `position`. */
export function addSkip(run: SkipRun | undefined, seconds: number, now: number, position: number, duration?: number): SkipRun {
  const going = run && now - run.at < SKIP_RUN_MS ? run : { from: position, total: 0 };
  const to = Math.min(Math.max(going.from + going.total + seconds, 0), duration || Infinity);
  return { from: going.from, total: to - going.from, at: now };
}

const RECONNECT_BASE = 3000;
const RECONNECT_MAX = 30_000;
// After this many failures in a row (about 4 minutes), it isn't coming back
// soon: trying every 30 s would only be noise for the site.
const QUICK_TRIES = 10;
const SLOW_RECONNECT = 5 * MINUTE;

/** How long to wait before reconnecting, the `attempt`th time in a row: 3 s,
 * 6 s, 12 s... up to 30 s, then 5 minutes. Always 5 minutes when the site
 * asked for fewer requests (`slowDown`). */
export function reconnectDelay(attempt: number, slowDown: boolean): number {
  if (slowDown || attempt > QUICK_TRIES) return SLOW_RECONNECT;
  return Math.min(RECONNECT_BASE * 2 ** (attempt - 1), RECONNECT_MAX);
}

/** Whether a video left here continues here next time, rather than from the
 * beginning: not when it was barely started, or is over. */
export function worthResuming(position: number, duration: number): boolean {
  return position >= 60 && position < duration - 15;
}

/** 75 -> "1:15", 3725 -> "1:02:05". */
export function formatTime(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** Debug info line: which renderer draws the tile and which decoder mpv uses. */
export function debugText(tile: TileState): string {
  const renderer = tile.renderer === "gpu" ? "GPU" : tile.renderer === "sw" ? "software render" : "renderer ?";
  const decoder =
    tile.decoder === undefined
      ? tile.status === "playing" ? "decoder ?" : "not playing"
      : tile.decoder === "no" ? "software decode" : tile.decoder;
  const buffer =
    tile.live && tile.buffered !== undefined
      ? ` · ${tile.buffered.toFixed(1)} s buffered${speedText(tile.speed ?? 1)}`
      : "";
  return `${renderer} · ${decoder}${tile.height ? ` · ${tile.height}p` : ""}${buffer}`;
}

/** ", catching up (+5%)", ", holding back (−2%)", or nothing at normal speed. */
function speedText(speed: number): string {
  const percent = Math.round((speed - 1) * 100);
  if (percent > 0) return `, catching up (+${percent}%)`;
  if (percent < 0) return `, holding back (−${-percent}%)`;
  return "";
}

/** Whether a tile is in an ad break (adBreak) that should be over by now,
 * with some time to spare, or one of unknown length. */
export function inAdBreak(tile: TileState, now = Date.now()): boolean {
  if (!tile.adBreak) return false;
  return now < tile.adBreak.since + ((tile.adBreak.seconds || 180) + 30) * 1000;
}

/** Short display name: the channel's own name once known, otherwise what
 * was typed (YouTube tiles can hold a full URL, shortened here). */
export function tileLabel(tile: TileState): string {
  if (tile.author) return tile.author;
  if (!tile.channel.startsWith("http")) return tile.channel;
  if (tile.platform === "twitch") return /\/clip\/|clips\.twitch\.tv/.test(tile.channel) ? "Twitch clip" : "Twitch VOD";
  try {
    const url = new URL(tile.channel);
    const handle = url.pathname.match(/\/(@[^/]+)/)?.[1];
    if (handle) return handle;
    const id = url.searchParams.get("v") ?? (url.hostname === "youtu.be" ? url.pathname.slice(1) : "");
    return id ? `YouTube ${id}` : tile.channel;
  } catch {
    return tile.channel;
  }
}
