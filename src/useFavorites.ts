import { reactive } from "vue";
import { invoke } from "./bridge";
import { serializedSave } from "./saved";
import type { Favorite, TileState } from "./types";

export interface LiveState {
  status: "checking" | "live" | "offline" | "unknown";
  title?: string;
}

export function favoriteKey(f: Pick<Favorite, "platform" | "channel">): string {
  return `${f.platform}:${f.channel.toLowerCase().replace(/\/+$/, "")}`;
}

/** The channel a tile would be saved as. A YouTube tile opened from a video
 * link saves its channel, never the one video, so null until mpv has
 * reported the channel URL. */
export function favoriteFor(tile: TileState): Favorite | null {
  const name = tile.author;
  if (tile.platform === "twitch") {
    if (!tile.channel.startsWith("http")) return { platform: "twitch", channel: tile.channel, name };
    // A VOD or clip: its channel, once streamlink has named it. Twitch
    // logins are the display name in lowercase, unless it has other scripts.
    const login = name?.toLowerCase();
    return login && /^[a-z0-9_]+$/.test(login) ? { platform: "twitch", channel: login, name } : null;
  }
  if (tile.channel.startsWith("@") || /\/live\/?$/.test(tile.channel)) {
    return { platform: "youtube", channel: tile.channel, name };
  }
  if (tile.channelUrl) {
    return { platform: "youtube", channel: `${tile.channelUrl.replace(/\/+$/, "")}/live`, name };
  }
  return null;
}

const RECENT_KEPT = 30;

/** Channels watched lately, the latest last, for the add box's suggestions. */
export function useRecent() {
  const recent = reactive<Favorite[]>([]);
  void invoke<Favorite[]>("load_recent").then((saved) => recent.unshift(...(saved ?? [])));
  const persist = serializedSave(() => invoke("save_recent", { recent }));

  function remember(f: Favorite) {
    const key = favoriteKey(f);
    const i = recent.findIndex((x) => favoriteKey(x) === key);
    if (i !== -1) recent.splice(i, 1);
    recent.push(f);
    recent.splice(0, recent.length - RECENT_KEPT);
    void persist();
  }

  return { recent, remember };
}

const CHECKS_AT_ONCE = 3;

export function useFavorites() {
  const favorites = reactive<Favorite[]>([]);
  const live = reactive(new Map<string, LiveState>());

  void invoke<Favorite[]>("load_favorites").then((saved) => favorites.push(...(saved ?? [])));

  const persist = serializedSave(() => invoke("save_favorites", { favorites }));

  function find(f: Favorite): number {
    const key = favoriteKey(f);
    return favorites.findIndex((x) => favoriteKey(x) === key);
  }

  /** true/false, or null when the tile's channel isn't known yet. */
  function isFavorite(tile: TileState): boolean | null {
    const f = favoriteFor(tile);
    return f ? find(f) !== -1 : null;
  }

  function toggle(tile: TileState) {
    const f = favoriteFor(tile);
    if (!f) return;
    const i = find(f);
    if (i === -1) {
      favorites.push(f);
      // It's open in a tile, which usually already knows whether it's live.
      if (tile.status === "playing") live.set(favoriteKey(f), { status: "live", title: tile.title });
      else if (tile.status === "offline") live.set(favoriteKey(f), { status: "offline" });
      else check(f);
    } else {
      favorites.splice(i, 1);
    }
    void persist();
  }

  function remove(f: Favorite) {
    const i = find(f);
    if (i !== -1) favorites.splice(i, 1);
    void persist();
  }

  /** Asks streamlink or yt-dlp whether a favorite is live. Previous results
   * stay visible meanwhile. */
  function check(f: Favorite): Promise<void> {
    const key = favoriteKey(f);
    if (!live.has(key)) live.set(key, { status: "checking" });
    return invoke<{ live: boolean; author?: string; title?: string }>("check_live", {
      platform: f.platform,
      channel: f.channel,
    })
      .then((r) => {
        live.set(key, r.live ? { status: "live", title: r.title } : { status: "offline" });
        if (r.author && r.author !== f.name) {
          f.name = r.author;
          void persist();
        }
      })
      .catch(() => {
        live.set(key, { status: "unknown" });
      });
  }

  let refreshing = false;

  /** Checks every favorite, a few at a time, so a long list isn't a burst of
   * requests. One open in a tile (`tileFor`) already knows. */
  async function refresh(tileFor: (f: Favorite) => TileState | undefined) {
    if (refreshing) return;
    refreshing = true;
    const queue = favorites.filter((f) => {
      const tile = tileFor(f);
      if (tile?.status === "playing") live.set(favoriteKey(f), { status: "live", title: tile.title });
      else if (tile?.status === "offline") live.set(favoriteKey(f), { status: "offline" });
      else return true;
      return false;
    });
    const checker = async () => {
      for (let f = queue.shift(); f; f = queue.shift()) await check(f);
    };
    await Promise.all(Array.from({ length: CHECKS_AT_ONCE }, checker));
    refreshing = false;
  }

  return { favorites, live, isFavorite, toggle, remove, refresh };
}
