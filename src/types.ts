export type Platform = "twitch" | "youtube";

export interface TileState {
  id: string;
  platform: Platform;
  channel: string;
  muted: boolean;
  // Which renderer the backend actually started (see add_stream in
  // commands.rs): GPU by default, SW if the GPU pipeline couldn't start.
  // Unknown until add_stream returns.
  renderer?: "gpu" | "sw";
  status: "loading" | "playing" | "reconnecting" | "offline" | "error";
  errorMessage?: string;
}

export type MpvEventMsg =
  | { event: "FileLoaded" }
  | { event: "FileEnded" }
  | { event: "TimeUpdate"; data: { seconds: number } }
  | { event: "DurationChange"; data: { seconds: number } }
  | { event: "PauseChange"; data: { paused: boolean } };

/** Short display name: YouTube tiles can hold a full URL as their channel. */
export function tileLabel(tile: TileState): string {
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
