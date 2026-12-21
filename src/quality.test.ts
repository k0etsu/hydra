import { expect, it } from "vitest";
import { pickHeight, qualityChoices } from "./quality";

it("picks the best height within the cap", () => {
  expect(pickHeight([1080, 720, 360], 0)).toBe(1080);
  expect(pickHeight([1080, 720, 360], 1000)).toBe(720);
  expect(pickHeight([1080], 360)).toBe(1080);
  expect(pickHeight([], 360)).toBeUndefined();
});

it("offers the default, the best, and each height", () => {
  const choices = (quality: number | null) => qualityChoices({ quality, qualities: [2160, 1080, 360] }, 1080);
  expect(choices(null).map((c) => c.label)).toEqual(["Default (1080p)", "Best (2160p)", "2160p", "1080p", "360p"]);
  const chosen = (quality: number | null) => choices(quality).filter((c) => c.chosen).map((c) => c.label);
  expect(chosen(null)).toEqual(["Default (1080p)"]);
  expect(chosen(0)).toEqual(["Best (2160p)"]);
  expect(chosen(360)).toEqual(["360p"]);
  expect(chosen(720), "saved, but not offered today").toEqual(["360p"]);
});
