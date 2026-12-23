import { expect, it } from "vitest";
import { defaultTrack, subtitleLabels, SUBTITLE_LANGUAGES } from "./subtitles";

it("names subtitle tracks by title, language or number", () => {
  const labels = subtitleLabels([
    { id: 1, title: "English (SDH)", lang: "eng", captions: false },
    { id: 2, title: null, lang: "fr", captions: false },
    { id: 3, title: null, lang: "fra", captions: false },
    { id: 4, title: null, lang: null, captions: false },
    { id: 5, title: null, lang: null, captions: true },
    { id: 6, title: null, lang: "x-unknown", captions: false },
  ]);
  expect([...labels.values()]).toEqual(["English (SDH)", "French (2)", "French (3)", "Track 4", "Closed captions", "x-unknown"]);
});

it("finds the default language's track, however it's tagged", () => {
  const track = (id: number, lang: string | null, captions = false) => ({ id, title: null, lang, captions });
  expect(defaultTrack([track(1, "fre"), track(2, "eng")], "en")).toBe(2);
  expect(defaultTrack([track(1, "en-GB"), track(2, "en")], "en")).toBe(2);
  expect(defaultTrack([track(1, "en-US"), track(2, "en-GB")], "en")).toBe(1);
  expect(defaultTrack([track(1, null, true), track(2, "ja")], "en")).toBeNull();
  expect(defaultTrack([track(1, "not a tag!")], "en")).toBeNull();
  expect(SUBTITLE_LANGUAGES.find((l) => l.code === "en")?.name).toBe("English");
});
