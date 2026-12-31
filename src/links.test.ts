import { describe, expect, it } from "vitest";
import { isRecording, isVideoLink, linkTime, pageUrl, pageUrlAtPosition, parseInput, readStreams, splitInput, videoKey, volumeKey } from "./links";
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
    ["https://holodex.net/watch/WBxWh9ukcAA", "youtube", "https://www.youtube.com/watch?v=WBxWh9ukcAA"],
    ["holodex.net/watch/WBxWh9ukcAA?t=90", "youtube", "https://www.youtube.com/watch?v=WBxWh9ukcAA&t=90"],
  ])("%s", (input, platform, channel) => expect(parseInput(input)).toEqual([platform, channel]));
});

it("tells video links from channels", () => {
  const video = (platform: "twitch" | "youtube", channel: string) => isVideoLink({ platform, channel });
  expect(video("twitch", "ludwig")).toBe(false);
  expect(video("youtube", "@ludwig")).toBe(false);
  expect(video("twitch", "httpfan")).toBe(false);
  expect(video("twitch", "http://")).toBe(false);
  expect(video("youtube", "https://www.youtube.com/@ludwig/live")).toBe(false);
  expect(video("twitch", "https://www.twitch.tv/videos/1")).toBe(true);
  expect(video("youtube", "https://www.youtube.com/watch?v=a")).toBe(true);
  expect(video("youtube", "https://www.youtube.com/live/aBc")).toBe(true);
});

it("has no favorite for a video, unless it turns out to be live", () => {
  const link = "https://www.youtube.com/watch?v=a";
  expect(isRecording({ platform: "youtube", channel: link })).toBe(true);
  expect(isRecording({ platform: "youtube", channel: link, live: true })).toBe(false);
  expect(isRecording({ platform: "twitch", channel: "ludwig", live: false })).toBe(false);
});

it("remembers volumes per channel, whatever the case, but not for video ids", () => {
  expect(volumeKey("twitch", "Ludwig")).toBe(volumeKey("twitch", "ludwig"));
  expect(volumeKey("twitch", "ludwig")).not.toBe(volumeKey("youtube", "ludwig"));
  expect(volumeKey("youtube", "https://youtu.be/aBc")).not.toBe(volumeKey("youtube", "https://youtu.be/abc"));
});

it("knows a video by any of its links", () => {
  const key = (platform: "twitch" | "youtube", channel: string) => videoKey({ platform, channel });
  const youtube = key("youtube", "https://www.youtube.com/watch?v=_s1r37-31eo");
  for (const link of ["watch?v=_s1r37-31eo&t=5s", "live/_s1r37-31eo?si=x", "shorts/_s1r37-31eo"])
    expect(key("youtube", `https://m.youtube.com/${link}`)).toBe(youtube);
  expect(key("youtube", "https://youtu.be/_s1r37-31eo?t=5")).toBe(youtube);
  expect(key("youtube", "https://youtu.be/_S1r37-31eo")).not.toBe(youtube);
  expect(key("twitch", "https://m.twitch.tv/videos/1?t=1h")).toBe(key("twitch", "https://www.twitch.tv/videos/1"));
  expect(key("twitch", "https://clips.twitch.tv/A")).not.toBe(key("twitch", "https://clips.twitch.tv/B"));
});

it.each([
  ["https://www.twitch.tv/videos/1?t=1h2m5s", 3725],
  ["https://youtu.be/a?t=90", 90],
  ["https://youtu.be/a?t=2m", 120],
  ["https://youtu.be/a?t=0s", undefined],
  ["https://youtu.be/a?t=soon", undefined],
  ["https://youtu.be/a", undefined],
])("the time in %s", (link, seconds) => expect(linkTime(link)).toBe(seconds));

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

it("splits names and links", () => {
  expect(splitInput(" xqc, @lofigirl\nhttps://youtu.be/aBc  shroud,,")).toEqual(["xqc", "@lofigirl", "https://youtu.be/aBc", "shroud"]);
});

describe("readStreams", () => {
  it.each([
    ["https://www.twitch.tv/ludwig", { items: ["https://www.twitch.tv/ludwig"], sure: true }],
    ["twitch.tv/ludwig\n@lofigirl", { items: ["twitch.tv/ludwig", "@lofigirl"], sure: true }],
    ["https://m.youtube.com/watch?v=aBc", { items: ["https://m.youtube.com/watch?v=aBc"], sure: true }],
    ["https://holodex.net/watch/WBxWh9ukcAA", { items: ["https://holodex.net/watch/WBxWh9ukcAA"], sure: true }],
    ["ludwig", { items: ["ludwig"], sure: false }],
    ["ludwig, @lofigirl", { items: ["ludwig", "@lofigirl"], sure: false }],
  ])("%s", (text, found) => expect(readStreams(text)).toEqual(found));

  it.each([
    "",
    "check this out twitch.tv/ludwig",
    "https://example.com/ludwig",
    "https://www.youtube.com/",
    "https://holodex.net/channel/UC1",
    "hi",
    "a sentence, copied",
    "C:\\Users\\me\\file.txt",
    "@x",
  ])("not %j", (text) => expect(readStreams(text)).toBeNull());
});
