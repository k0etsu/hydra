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
