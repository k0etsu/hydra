import { expect, it } from "vitest";
import { favoriteFor, favoriteKey } from "./useFavorites";
import { addSkip, debugText, reconnectDelay, formatTime, isVod, recheckDelay, tileLabel, worthResuming, type TileState } from "./types";
import { isNewer } from "./useUpdates";
import { panelChat } from "./useChatterino";

const tile = (t: Partial<TileState>): TileState => ({
  id: "x", platform: "twitch", channel: "ludwig", muted: true, volume: 100, quality: null, compressor: false, status: "playing", ...t,
});

it("formats times", () => {
  expect([0, 59.9, 75, 3725, 36000].map(formatTime)).toEqual(["0:00", "0:59", "1:15", "1:02:05", "10:00:00"]);
});

it("resumes videos that are neither barely started nor over", () => {
  expect([30, 60, 3000, 3590, 3600].map((at) => worthResuming(at, 3600))).toEqual([false, true, true, false, false]);
  expect(worthResuming(40, 50)).toBe(false);
});

it("checks on a scheduled video every half hour until shortly before it starts", () => {
  const minute = 60_000;
  expect(recheckDelay(undefined, 0)).toBe(minute);
  expect([600, 61, 45, 30, 10, -5].map((m) => recheckDelay(m * minute, 0) / minute)).toEqual([30, 30, 15, 1, 1, 1]);
});

it("reconnects less often the longer it fails, and slowly when asked to", () => {
  expect([1, 2, 3, 4, 5, 10, 11, 50].map((n) => reconnectDelay(n, false) / 1000)).toEqual([3, 6, 12, 24, 30, 30, 300, 300]);
  expect(reconnectDelay(1, true)).toBe(300_000);
});

it("adds up skips in a row", () => {
  let run = addSkip(undefined, 5, 0, 100);
  const totals = [[5, 300], [5, 600], [-60, 900], [5, 2000]].map(([s, at]) => (run = addSkip(run, s, at, 100)).total);
  expect([5, ...totals]).toEqual([5, 10, 15, -45, 5]);
  // Not past the start, nor the end.
  run = addSkip(undefined, -5, 0, 7);
  expect([run.total, addSkip(run, -5, 300, 7).total]).toEqual([-5, -7]);
  run = addSkip(undefined, 60, 0, 3570, 3600);
  expect(addSkip(run, 60, 300, 3570, 3600).total).toBe(30);
});

it("compares versions by number", () => {
  expect(isNewer("0.10.0", "0.9.9")).toBe(true);
  expect(isNewer("1.0.0", "0.5.0")).toBe(true);
  expect(isNewer("0.5.0", "0.5.0")).toBe(false);
  expect(isNewer("0.4.9", "0.5.0")).toBe(false);
  expect(isNewer("1.0.0", "1.0.0-rc.1")).toBe(true);
  expect(isNewer("1.0.0-rc.1", "1.0.0")).toBe(false);
  expect(isNewer("0.6.0", "1.0.0-rc.1")).toBe(false);
});

it("saves a tile's channel as the favorite, never the one video", () => {
  expect(favoriteFor(tile({}))?.channel).toBe("ludwig");
  const vod = { channel: "https://www.twitch.tv/videos/1" };
  expect(favoriteFor(tile({ ...vod, author: "Ludwig" }))?.channel).toBe("ludwig");
  expect(favoriteFor(tile(vod))).toBeNull();
  expect(favoriteFor(tile({ ...vod, author: "加藤純一" }))).toBeNull();
  const yt = { platform: "youtube" as const, channel: "https://www.youtube.com/watch?v=a" };
  expect(favoriteFor(tile(yt))).toBeNull();
  expect(favoriteFor(tile({ ...yt, channelUrl: "https://www.youtube.com/channel/UC1/" }))?.channel).toBe(
    "https://www.youtube.com/channel/UC1/live"
  );
  expect(favoriteKey({ platform: "twitch", channel: "Ludwig/" })).toBe("twitch:ludwig");
});

it("only counts a known video with a length as a VOD", () => {
  expect(isVod(tile({ live: false, duration: 60 }))).toBe(true);
  expect(isVod(tile({ live: true, duration: 60 }))).toBe(false);
  expect(isVod(tile({ duration: 60 }))).toBe(false);
});

it("labels tiles", () => {
  expect(tileLabel(tile({ author: "Ludwig" }))).toBe("Ludwig");
  expect(tileLabel(tile({ channel: "https://www.twitch.tv/videos/1" }))).toBe("Twitch VOD");
  expect(tileLabel(tile({ channel: "https://clips.twitch.tv/A" }))).toBe("Twitch clip");
  expect(tileLabel(tile({ platform: "youtube", channel: "https://youtu.be/aBc" }))).toBe("YouTube aBc");
  expect(debugText(tile({ renderer: "gpu", decoder: "no" }))).toBe("GPU · software decode");
});

it("shows a YouTube channel's or video's chat", () => {
  expect(panelChat(tile({}))).toEqual({ channel: "ludwig" });
  const yt = (t: Partial<TileState>) => panelChat(tile({ platform: "youtube", ...t }));
  expect(yt({ channel: "@holoen_raorapanthera" })).toEqual({ channel: "@holoen_raorapanthera", url: "https://www.youtube.com/@holoen_raorapanthera/live" });
  expect(yt({ channel: "https://www.youtube.com/@Some.Name-1/live" })).toEqual({ channel: "@Some.Name-1", url: "https://www.youtube.com/@Some.Name-1/live" });
  expect(yt({ channel: "https://www.youtube.com/channel/UCl69AEx4MdqMZH7Jtsm7Tig/live" })).toEqual({ channel: "@UCl69AEx4MdqMZH7Jtsm7Tig", url: "https://www.youtube.com/channel/UCl69AEx4MdqMZH7Jtsm7Tig/live" });
  // A video link: that video's own chat, by its channel's name once known.
  expect(yt({ channel: "https://www.youtube.com/watch?v=3xrazOSCySg" })).toEqual({ channel: "YouTube 3xrazOSCySg", url: "https://www.youtube.com/watch?v=3xrazOSCySg" });
  expect(yt({ channel: "https://youtu.be/3xrazOSCySg?t=60", author: "Nimi Nightmare" })).toEqual({ channel: "Nimi Nightmare", url: "https://www.youtube.com/watch?v=3xrazOSCySg" });
  expect(yt({ channel: "@ハンドル" })).toEqual({ channel: "@ハンドル", url: "https://www.youtube.com/@%E3%83%8F%E3%83%B3%E3%83%89%E3%83%AB/live" });
  // Nothing to read the chat of.
  expect(yt({ channel: "https://www.youtube.com/playlist?list=x" })).toBeNull();
});
