import { expect, it } from "vitest";
import type { TileState } from "./types";
import { chatUrl } from "./useChat";

const tile = (t: Partial<TileState>): TileState => ({
  id: "x", platform: "twitch", channel: "ludwig", muted: true, volume: 100, quality: null, compressor: false, status: "playing", ...t,
});

it("embeds the chat of Twitch channels and YouTube live streams", () => {
  expect(chatUrl(tile({ channel: "Ludwig" }), "hydra.example")).toBe(
    "https://www.twitch.tv/embed/ludwig/chat?parent=hydra.example&darkpopout"
  );
  expect(chatUrl(tile({ platform: "youtube", channel: "@lofigirl", live: true, videoId: "abc-123" }), "localhost")).toBe(
    "https://www.youtube.com/live_chat?v=abc-123&embed_domain=localhost&dark_theme=1"
  );
});

it("has no chat for videos, or before the live video is known", () => {
  expect(chatUrl(tile({ channel: "https://www.twitch.tv/videos/1" }), "h")).toBeNull();
  expect(chatUrl(tile({ platform: "youtube", channel: "@lofigirl", live: true }), "h")).toBeNull();
  expect(chatUrl(tile({ platform: "youtube", channel: "https://youtu.be/abc", live: false, videoId: "abc" }), "h")).toBeNull();
});
