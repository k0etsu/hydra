import { expect, it } from "vitest";
import { subtitleLabels } from "./subtitles";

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
