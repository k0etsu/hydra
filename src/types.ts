export type Platform = "twitch" | "youtube";

export interface TileState {
  id: string;
  platform: Platform;
  channel: string;
  muted: boolean;
  // 0-150, remembered per channel (see useTiles.ts).
  volume: number;
  // Audio compressor on (C), remembered per channel.
  compressor: boolean;
  // Which renderer the backend actually started (see add_stream in
  // commands.rs): GPU by default, SW if the GPU pipeline couldn't start.
  // Unknown until add_stream returns.
  renderer?: "gpu" | "sw";
  // ended: a YouTube video link played to its end (a channel that stops
  // streaming goes "offline" instead, and is rechecked).
  status: "loading" | "playing" | "reconnecting" | "offline" | "ended" | "error";
  errorMessage?: string;
  // Channel display name and stream title, once known (MpvEventMsg Metadata).
  author?: string;
  title?: string;
  // YouTube only: the channel behind a tile opened from a video link.
  channelUrl?: string;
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

export type MpvEventMsg =
  | { event: "FileLoaded" }
  | { event: "FileEnded" }
  | { event: "TimeUpdate"; data: { seconds: number } }
  | { event: "DurationChange"; data: { seconds: number } }
  | { event: "PauseChange"; data: { paused: boolean } }
  | { event: "Ended" }
  | { event: "Decoder"; data: { hwdec: string } }
  | { event: "Metadata"; data: { author: string | null; title: string | null; channel_url: string | null } };

/** Debug info line: which renderer draws the tile and which decoder mpv uses. */
export function debugText(tile: TileState): string {
  const renderer = tile.renderer === "gpu" ? "GPU" : tile.renderer === "sw" ? "software render" : "renderer ?";
  const decoder =
    tile.decoder === undefined
      ? tile.status === "playing" ? "decoder ?" : "not playing"
      : tile.decoder === "no" ? "software decode" : tile.decoder;
  return `${renderer} · ${decoder}`;
}

/** Short display name: the channel's own name once known, otherwise what
 * was typed (YouTube tiles can hold a full URL, shortened here). */
export function tileLabel(tile: TileState): string {
  if (tile.author) return tile.author;
  if (tile.platform !== "youtube" || !tile.channel.startsWith("http")) return tile.channel;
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
