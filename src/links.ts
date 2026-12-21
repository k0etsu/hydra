import type { TileState } from "./types";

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
