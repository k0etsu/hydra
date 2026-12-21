import type { Platform, TileState } from "./types";

/** The input alone decides the platform: "@handle" is a YouTube channel,
 * a bare name is a Twitch channel, and links speak for themselves —
 * Twitch links become the channel name, YouTube video links are kept whole
 * (mpv resolves them via yt-dlp, see streamlink.rs), and YouTube channel
 * links become that channel's /live page. */
export function parseInput(input: string): [Platform, string] {
  if (input.startsWith("@")) return ["youtube", input];
  try {
    const url = new URL(/^https?:\/\//.test(input) ? input : `https://${input}`);
    const host = url.hostname.replace(/^(www|m)\./, "");
    // A VOD (/videos/…) or clip plays as that link; anything else is a channel.
    if (host === "clips.twitch.tv") return ["twitch", url.href];
    if (host === "twitch.tv") {
      if (/^\/(videos\/|[^/]+\/clip\/)/.test(url.pathname)) return ["twitch", url.href];
      const name = url.pathname.split("/")[1];
      if (name) return ["twitch", name];
    }
    if (host === "youtube.com") {
      const channelPath = url.pathname.match(/^\/(@[^/]+|channel\/[^/]+|c\/[^/]+|user\/[^/]+)/)?.[1];
      if (channelPath) return ["youtube", `https://www.youtube.com/${channelPath}/live`];
      return ["youtube", url.href];
    }
    if (host === "youtu.be") return ["youtube", url.href];
  } catch {
    // not a URL
  }
  return ["twitch", input];
}

/** A single video (YouTube video, Twitch VOD or clip), not a channel:
 * nothing to recheck once it ends. Mirrors streamlink::check_live. */
export function isVideoLink(tile: Pick<TileState, "platform" | "channel">): boolean {
  if (!/^https?:/.test(tile.channel) || !URL.canParse(tile.channel)) return false;
  return tile.platform === "twitch" || !/\/live\/?$/.test(tile.channel);
}

/** volumes.json key: the same channel typed again (or opened from
 * favorites) gets its volume back. Names and handles ignore case; links
 * are kept as typed (YouTube video ids are case-sensitive). */
export function volumeKey(platform: Platform, channel: string): string {
  return `${platform}:${channel.startsWith("http") ? channel : channel.toLowerCase()}`;
}

/** positions.json key: the same video, whichever way it's linked to. */
export function videoKey({ platform, channel }: Pick<TileState, "platform" | "channel">): string {
  const url = new URL(channel);
  const id =
    platform === "twitch"
      ? url.pathname.match(/^\/videos\/(\d+)/)?.[1]
      : url.searchParams.get("v") ?? url.pathname.match(/^\/(?:live\/|shorts\/|embed\/)?([\w-]{11})$/)?.[1];
  return `${platform}:${id ?? channel}`;
}

/** The time a video link starts at ("t=1h2m5s", "t=90"), in seconds. */
export function linkTime(channel: string): number | undefined {
  const t = new URL(channel).searchParams.get("t")?.match(/^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s?)?$/);
  if (!t) return undefined;
  const [h, m, s] = t.slice(1).map((n) => Number(n ?? 0));
  return h * 3600 + m * 60 + s || undefined;
}

/** The Twitch or YouTube page a tile plays from. */
export function pageUrl(tile: TileState): string {
  if (tile.channel.startsWith("http")) return tile.channel.replace(/^http:/, "https:");
  if (tile.platform === "twitch") return `https://www.twitch.tv/${tile.channel}`;
  return `https://www.youtube.com/@${tile.channel.replace(/^@/, "")}/live`;
}

/** A video's page, starting at its current position. Null for clips (Twitch
 * has no such links) and live streams. */
export function pageUrlAtPosition(tile: TileState): string | null {
  const s = Math.floor(tile.position ?? 0);
  const url = new URL(pageUrl(tile));
  if (tile.live !== false || s < 1) return null;
  if (tile.platform === "youtube") {
    url.searchParams.set("t", `${s}s`);
  } else {
    if (!url.pathname.startsWith("/videos/")) return null;
    url.searchParams.set("t", `${Math.floor(s / 3600)}h${Math.floor((s % 3600) / 60)}m${s % 60}s`);
  }
  return url.href;
}
