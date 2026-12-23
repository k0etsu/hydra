import type { SubtitleTrack } from "./types";

const languages = new Intl.DisplayNames(["en"], { type: "language", fallback: "none" });

/** What a subtitle track is called in a tile's menu: its own title, else
 * its language, else its number. Tracks that would share a name get their
 * number too. */
export function subtitleLabels(tracks: SubtitleTrack[]): Map<number, string> {
  const base = (t: SubtitleTrack) => {
    if (t.captions) return "Closed captions";
    if (t.title) return t.title;
    let language: string | undefined;
    try {
      language = t.lang ? languages.of(t.lang) : undefined;
    } catch {
      // not a language code
    }
    return language ?? t.lang ?? `Track ${t.id}`;
  };
  const names = tracks.map(base);
  return new Map(
    tracks.map((t, i) => [t.id, names.filter((n) => n === names[i]).length > 1 ? `${names[i]} (${t.id})` : names[i]])
  );
}

/** How subtitles look: SubtitleStyle in player.rs. */
export interface SubtitleStyle {
  // A multiple of mpv's own size, which follows the tile's.
  scale: number;
  color: string;
  background: "outline" | "box" | "none";
  boxOpacity: number;
  // How far up from the bottom, in percent of the picture's height.
  position: number;
}

/** mpv's look, a little higher up, clear of the tile's hover bar. */
export const DEFAULT_SUBTITLE_STYLE: SubtitleStyle = {
  scale: 1,
  color: "#ffffff",
  background: "outline",
  boxOpacity: 0.6,
  position: 8,
};

export const SUBTITLE_COLORS = [
  ["White", "#ffffff"],
  ["Yellow", "#ffeb3b"],
  ["Cyan", "#4dd0e1"],
  ["Green", "#76ff03"],
] as const;

/** The default languages on offer in Settings, by their names. */
export const SUBTITLE_LANGUAGES = ["ar", "zh", "nl", "en", "fr", "de", "hi", "id", "it", "ja", "ko", "pl", "pt", "ru", "es", "sv", "th", "tr", "uk", "vi"]
  .map((code) => ({ code, name: languages.of(code) ?? code }))
  .sort((a, b) => a.name.localeCompare(b.name));

/** "en" for "en", "en-US" or "eng": tracks are tagged every way. */
export function baseLanguage(tag: string): string | null {
  try {
    return new Intl.Locale(tag).language;
  } catch {
    return null;
  }
}

/** The track to show for a default language: one in that language, the
 * one tagged exactly that if there are several. Not closed captions, which
 * don't say. */
export function defaultTrack(tracks: SubtitleTrack[], language: string): number | null {
  const base = baseLanguage(language);
  const inLanguage = tracks.filter((t) => !t.captions && t.lang && baseLanguage(t.lang) === base);
  return (inLanguage.find((t) => t.lang === language) ?? inLanguage[0])?.id ?? null;
}
