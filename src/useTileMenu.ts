import { computed, onMounted, onUnmounted, ref, type Ref } from "vue";
import type { MenuItem } from "./components/ContextMenu.vue";
import { pageUrl, pageUrlAtPosition } from "./links";
import { invoke } from "./bridge";
import { logError, tell } from "./log";
import { pickHeight, qualityChoices } from "./quality";
import type { Favorite, TileState } from "./types";
import { favoriteFor } from "./useFavorites";
import type { Settings } from "./useSettings";
import type { useTiles } from "./useTiles";

/** The right-click menu of a tile. */
export function useTileMenu(
  tiles: ReturnType<typeof useTiles>,
  app: {
    settings: Settings;
    fullscreenId: Ref<string | null>;
    fillsMonitor: Ref<boolean>;
    setFullscreen: (id: string | null, monitor?: boolean) => void;
    playVideo: (id: string) => void;
    openFavorite: (favorite: Favorite) => void;
    toggleFavorite: (id: string) => void;
    isFavorite: (tile: TileState) => boolean | null;
  }
) {
  const menu = ref<{ id: string; x: number; y: number } | null>(null);

  function onContextMenu(e: MouseEvent) {
    const target = e.target as Element;
    // Text fields keep the browser's menu, for Paste.
    if (target.closest("input[type=text], input:not([type]), textarea")) return;
    e.preventDefault();
    const id = target.closest<HTMLElement>("[data-tile-id]")?.dataset.tileId;
    menu.value = id ? { id, x: e.clientX, y: e.clientY } : null;
  }
  onMounted(() => window.addEventListener("contextmenu", onContextMenu));
  onUnmounted(() => window.removeEventListener("contextmenu", onContextMenu));

  function copyLink(id: string, url: string) {
    navigator.clipboard.writeText(url).then(
      () => tiles.flashText(id, "Link copied"),
      (e) => {
        logError("copying the link failed", e);
        tiles.flashText(id, "Couldn't copy the link");
      }
    );
  }

  /** A Twitch tile's channel, whose chat Chatterino can show. */
  function twitchChannel(tile: TileState): string | null {
    return tile.platform === "twitch" ? (favoriteFor(tile)?.channel ?? null) : null;
  }

  /** T, or the menu: the tile's chat in Chatterino (chatterino.rs). */
  async function openChat(id: string) {
    const tile = tiles.tiles.find((t) => t.id === id);
    const channel = tile && twitchChannel(tile);
    if (!channel) return tiles.flashText(id, "Chatterino only has Twitch chat");
    try {
      const how = await invoke<"started" | "watching">("open_chatterino", { channel });
      tiles.flashText(id, how === "started" ? "Opening the chat in Chatterino" : "Chat sent to Chatterino's /watching split");
    } catch (e) {
      logError("open_chatterino failed", e);
      tiles.flashText(id, String(e));
    }
  }

  const menuItems = computed<MenuItem[]>(() => {
    const id = menu.value?.id;
    const tile = tiles.tiles.find((t) => t.id === id);
    if (!id || !tile) return [];
    const items: MenuItem[] = [];
    const video = tile.live === false;
    if (video && tile.status === "playing") {
      items.push(
        tile.paused
          ? { label: "Play", keys: "Space", run: () => app.playVideo(id) }
          : { label: "Pause", keys: "Space", run: () => void tiles.togglePause(id) }
      );
    }
    const fill = (monitor: boolean) => () => {
      if (tiles.selectedId.value !== id) void tiles.focus(id);
      app.setFullscreen(id, monitor);
    };
    items.push(
      { label: tile.muted ? "Unmute" : "Mute", keys: "M", run: () => void tiles.toggleMute(id) },
      {
        label: tile.compressor ? "Turn compressor off" : "Turn compressor on",
        keys: "C",
        run: () => void tiles.toggleCompressor(id),
      },
      ...(app.fullscreenId.value
        ? app.fillsMonitor.value
          ? [{ label: "Exit fullscreen", keys: "F", run: () => app.setFullscreen(null) }]
          : [{ label: "Back to all tiles", keys: "D", run: () => app.setFullscreen(null) }]
        : [
            { label: "Fullscreen", keys: "F", run: fill(true) },
            { label: "Fill the window", keys: "D", run: fill(false) },
          ])
    );

    if (tile.qualities && tile.qualities.length > 1) {
      const playing = pickHeight(tile.qualities, tile.quality ?? app.settings.maxHeight);
      items.push({
        label: `Quality: ${playing}p`,
        choices: qualityChoices(tile, app.settings.maxHeight).map(({ label, value, chosen }, i) => ({
          label,
          chosen,
          divider: i === 2,
          run: () => void tiles.setQuality(id, value),
        })),
      });
    }

    const url = pageUrl(tile);
    items.push(
      {
        label: "Open in browser",
        divider: true,
        run: () => void tell("open_url", { url }),
      },
      { label: "Copy link", run: () => copyLink(id, url) }
    );
    const urlAt = pageUrlAtPosition(tile);
    if (urlAt) items.push({ label: "Copy link at current time", run: () => copyLink(id, urlAt) });
    const channel = favoriteFor(tile);
    if (video && channel) items.push({ label: "Open channel's live stream", run: () => app.openFavorite(channel) });
    if (twitchChannel(tile)) items.push({ label: "Open chat in Chatterino", keys: "T", run: () => void openChat(id) });

    if (channel) {
      items.push({
        label: app.isFavorite(tile) ? "Remove from favorites" : "Add to favorites",
        divider: true,
        run: () => app.toggleFavorite(id),
      });
    }
    items.push(
      { label: "Reload", divider: !channel, run: () => void tiles.reload(id) },
      { label: "Remove", run: () => void tiles.removeStream(id) }
    );
    return items;
  });

  return { menu, menuItems, openChat };
}
