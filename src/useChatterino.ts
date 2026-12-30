import { ref, watch } from "vue";
import { invoke } from "./bridge";
import { logError } from "./log";
import type { TileState } from "./types";
import { favoriteFor } from "./useFavorites";
import type { useTiles } from "./useTiles";

/** A Twitch tile's channel, whose chat Chatterino can show. */
export function twitchChannel(tile: TileState): string | null {
  return tile.platform === "twitch" ? (favoriteFor(tile)?.channel ?? null) : null;
}

/** T: Chatterino shows the chat of the selected tile, and of each Twitch
 * tile selected after it, until T again (chatterino.rs). */
export function useChatterino(tiles: ReturnType<typeof useTiles>) {
  const following = ref(false);

  async function show(id: string, first: boolean) {
    const tile = tiles.tiles.find((t) => t.id === id);
    const channel = tile && twitchChannel(tile);
    if (!channel) return;
    try {
      const how = await invoke<"started" | "watching">("open_chatterino", { channel });
      if (first) {
        tiles.flashText(id, how === "started" ? "Opening the chat in Chatterino" : "Chatterino's /watching split follows the selected tile");
      }
    } catch (e) {
      logError("open_chatterino failed", e);
      following.value = false;
      tiles.flashText(id, String(e));
    }
  }

  function toggle(id: string | null) {
    if (following.value) {
      following.value = false;
      if (id) tiles.flashText(id, "Chatterino stopped following");
      invoke("clear_chatterino").catch((e) => logError("clear_chatterino failed", e));
      return;
    }
    if (!id) return;
    const tile = tiles.tiles.find((t) => t.id === id);
    if (!tile || !twitchChannel(tile)) return tiles.flashText(id, "Chatterino only has Twitch chat");
    following.value = true;
    void show(id, true);
  }

  watch(tiles.selectedId, (id) => {
    if (following.value && id) void show(id, false);
  });

  return { following, toggle };
}
