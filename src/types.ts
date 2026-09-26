export type Platform = "twitch" | "youtube";

export interface TileState {
  id: string;
  platform: Platform;
  channel: string;
  muted: boolean;
  status: "loading" | "playing" | "reconnecting" | "error";
  errorMessage?: string;
}

export type MpvEventMsg =
  | { event: "FileLoaded" }
  | { event: "FileEnded" }
  | { event: "TimeUpdate"; data: { seconds: number } }
  | { event: "DurationChange"; data: { seconds: number } }
  | { event: "PauseChange"; data: { paused: boolean } };
