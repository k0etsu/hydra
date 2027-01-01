import { logError } from "./log";
import { reactive } from "vue";
import { invoke } from "./bridge";
import { serializedSave } from "./saved";

/** App-wide settings (the gear in the title bar), kept in
 * %APPDATA%\hydra\settings.json — see Settings in data.rs. */
export interface Settings {
  /** Volume (0-150) for channels you haven't set one for. */
  defaultVolume: number;
  /** Quality cap (quality.ts) for channels you haven't chosen one for. */
  maxHeight: number;
  /** Renderer/decoder info on tiles. */
  debugInfo: boolean;
  /** A playing video pauses when another tile is selected (or none). */
  pauseOnLeave: boolean;
  /** The first tile big, the others in a strip below it (S). */
  spotlight: boolean;
  /** The chat panel (T) and its width in pixels. */
  chatOpen: boolean;
  /** The chat panel shows Chatterino's split, not the sites' own chat. */
  chatInChatterino: boolean;
  chatWidth: number;
  /** Look for a newer release once a day (useUpdates.ts). */
  checkUpdates: boolean;
  /** A release the user chose to skip: no update dot for it. */
  skippedVersion: string | null;
  /** Last update check (ms since the epoch) and what it found. */
  lastUpdateCheck: number | null;
  latestVersion: string | null;
  latestUrl: string | null;
  /** An mpv hwdec value instead of Hydra's choice, set by hand in
   * settings.json (data.rs). */
  decoder: string | null;
  /** Tiles without nvdec draw with ANGLE (gpu_video.rs), set by hand in
   * settings.json while it's new. */
  angle: boolean;
}

export function useSettings() {
  const settings = reactive<Settings>({
    defaultVolume: 100,
    maxHeight: 1080,
    debugInfo: false,
    pauseOnLeave: false,
    spotlight: false,
    chatOpen: false,
    chatInChatterino: false,
    chatWidth: 340,
    checkUpdates: true,
    skippedVersion: null,
    lastUpdateCheck: null,
    latestVersion: null,
    latestUrl: null,
    decoder: null,
    angle: false,
  });
  const save = serializedSave(() => invoke("save_settings", { settings: { ...settings } }));

  const loaded = invoke<{ exists: boolean; settings: Settings }>("load_settings")
    .then((r) => {
      Object.assign(settings, r.settings);
      // Debug info used to be a checkbox kept in the WebView's
      // localStorage; carry it over once.
      const legacyDebug = localStorage.getItem("hydra.debugInfo");
      if (legacyDebug !== null) {
        if (!r.exists && legacyDebug === "1") {
          settings.debugInfo = true;
          void save();
        }
        localStorage.removeItem("hydra.debugInfo");
      }
    })
    .catch((e) => logError("load_settings failed", e));

  function update(changes: Partial<Settings>) {
    Object.assign(settings, changes);
    void save();
  }

  return { settings, loaded, update };
}
