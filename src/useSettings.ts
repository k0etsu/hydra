import { logError } from "./log";
import { reactive } from "vue";
import { invoke } from "./bridge";
import { serializedSave } from "./saved";
import { DEFAULT_SUBTITLE_STYLE, type SubtitleStyle } from "./subtitles";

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
  /** Subtitles to show when a video has them in this language (an IETF tag
   * like "en"), and their look (Settings › Subtitles). */
  subtitleLanguage: string | null;
  subtitleStyle: SubtitleStyle;
  /** Look for a newer release once a day (useUpdates.ts). */
  checkUpdates: boolean;
  /** A release the user chose to skip: no update dot for it. */
  skippedVersion: string | null;
  /** Last update check (ms since the epoch) and what it found. */
  lastUpdateCheck: number | null;
  latestVersion: string | null;
  latestUrl: string | null;
}

export function useSettings() {
  const settings = reactive<Settings>({
    defaultVolume: 100,
    maxHeight: 1080,
    debugInfo: false,
    pauseOnLeave: false,
    spotlight: false,
    subtitleLanguage: null,
    subtitleStyle: { ...DEFAULT_SUBTITLE_STYLE },
    checkUpdates: true,
    skippedVersion: null,
    lastUpdateCheck: null,
    latestVersion: null,
    latestUrl: null,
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
