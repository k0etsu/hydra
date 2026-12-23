export type Platform = "twitch" | "youtube";

/** A subtitle track of a tile's stream (SubtitleTrack in player.rs). */
export interface SubtitleTrack {
  id: number;
  title: string | null;
  lang: string | null;
  // Closed captions carried in the picture: every video has such a track.
  captions: boolean;
}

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
  // The subtitle tracks there are, and the one showing (a tile's menu).
  subtitles?: { tracks: SubtitleTrack[]; selected: number | null };
  // Who chose what's showing, until the next file: the tile's menu, or the
  // default language (Settings).
  subtitlesBy?: "menu" | "default";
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
  | { event: "Subtitles"; data: { tracks: SubtitleTrack[]; selected: number | null } }
  | { event: "Height"; data: { lines: number } }
  | { event: "Decoder"; data: { hwdec: string } }
  | { event: "AdBreak"; data: { seconds: number } }
  | { event: "Buffer"; data: { seconds: number; speed: number } }
  | {
      event: "Metadata";
      data: { author: string | null; title: string | null; channel_url: string | null; live: boolean | null; started: number | null };
    };

/** A video (VOD), rather than a live stream. */
export function isVod(tile: TileState): boolean {
  return tile.live === false && (tile.duration ?? 0) > 0;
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
