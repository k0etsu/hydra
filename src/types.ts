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
