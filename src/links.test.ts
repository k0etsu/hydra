import { describe, expect, it } from "vitest";
import { isVideoLink, pageUrl, pageUrlAtPosition, parseInput, volumeKey } from "./links";
import type { TileState } from "./types";

const tile = (t: Partial<TileState>): TileState => ({
  id: "x", platform: "twitch", channel: "ludwig", muted: true, volume: 100, quality: null, compressor: false, status: "playing", ...t,
});

describe("parseInput", () => {
  it.each([
    ["ludwig", "twitch", "ludwig"],
    ["@ludwig", "youtube", "@ludwig"],
    ["https://www.twitch.tv/ludwig", "twitch", "ludwig"],
    ["twitch.tv/ludwig/about", "twitch", "ludwig"],
    ["https://m.twitch.tv/ludwig?x=1", "twitch", "ludwig"],
    ["https://www.twitch.tv/videos/123?t=1h", "twitch", "https://www.twitch.tv/videos/123?t=1h"],
    ["https://www.twitch.tv/ludwig/clip/Abc", "twitch", "https://www.twitch.tv/ludwig/clip/Abc"],
    ["clips.twitch.tv/Abc", "twitch", "https://clips.twitch.tv/Abc"],
    ["https://www.youtube.com/@ludwig", "youtube", "https://www.youtube.com/@ludwig/live"],
    ["youtube.com/channel/UC1/videos", "youtube", "https://www.youtube.com/channel/UC1/live"],
    ["https://www.youtube.com/watch?v=aBc", "youtube", "https://www.youtube.com/watch?v=aBc"],
    ["https://youtu.be/aBc?t=5", "youtube", "https://youtu.be/aBc?t=5"],
    ["https://www.youtube.com/live/aBc", "youtube", "https://www.youtube.com/live/aBc"],
  ])("%s", (input, platform, channel) => expect(parseInput(input)).toEqual([platform, channel]));
});

it("tells video links from channels", () => {
  const video = (platform: "twitch" | "youtube", channel: string) => isVideoLink({ platform, channel });
  expect(video("twitch", "ludwig")).toBe(false);
  expect(video("youtube", "@ludwig")).toBe(false);
  expect(video("youtube", "https://www.youtube.com/@ludwig/live")).toBe(false);
  expect(video("twitch", "https://www.twitch.tv/videos/1")).toBe(true);
  expect(video("youtube", "https://www.youtube.com/watch?v=a")).toBe(true);
  expect(video("youtube", "https://www.youtube.com/live/aBc")).toBe(true);
});

it("remembers volumes per channel, whatever the case, but not for video ids", () => {
  expect(volumeKey("twitch", "Ludwig")).toBe(volumeKey("twitch", "ludwig"));
  expect(volumeKey("twitch", "ludwig")).not.toBe(volumeKey("youtube", "ludwig"));
  expect(volumeKey("youtube", "https://youtu.be/aBc")).not.toBe(volumeKey("youtube", "https://youtu.be/abc"));
});

it("links to a tile's page", () => {
  expect(pageUrl(tile({}))).toBe("https://www.twitch.tv/ludwig");
  expect(pageUrl(tile({ platform: "youtube", channel: "@ludwig" }))).toBe("https://www.youtube.com/@ludwig/live");
  expect(pageUrl(tile({ channel: "http://www.twitch.tv/videos/1" }))).toBe("https://www.twitch.tv/videos/1");
});

it("links to a video's current position", () => {
  const vod = { channel: "https://www.twitch.tv/videos/1", live: false, position: 3725.9 };
  expect(pageUrlAtPosition(tile(vod))).toBe("https://www.twitch.tv/videos/1?t=1h2m5s");
  const yt = { ...vod, platform: "youtube" as const, channel: "https://www.youtube.com/watch?v=a&t=5s" };
  expect(pageUrlAtPosition(tile(yt))).toBe("https://www.youtube.com/watch?v=a&t=3725s");
  expect(pageUrlAtPosition(tile({ ...vod, position: 0 }))).toBeNull();
  expect(pageUrlAtPosition(tile({ ...vod, live: true }))).toBeNull();
  expect(pageUrlAtPosition(tile({ ...vod, channel: "https://clips.twitch.tv/Abc" }))).toBeNull();
});
