import { computed, ref, watch, type Ref } from "vue";
import { invoke } from "./bridge";
import { logError } from "./log";
import type { TileState } from "./types";
import { favoriteFor } from "./useFavorites";
import type { useTiles } from "./useTiles";

/** A Twitch tile's channel, whose chat Chatterino can show. */
export function twitchChannel(tile: TileState): string | null {
  return tile.platform === "twitch" ? (favoriteFor(tile)?.channel ?? null) : null;
}

/** Chatterino shows Twitch tiles' chat (chatterino.rs). T: in a panel in
 * Hydra's window, of the selected Twitch tile. Shift+T: in Chatterino's own
 * /watching split, which follows the selected tile until Shift+T again. */
export function useChatterino(tiles: ReturnType<typeof useTiles>, fillsMonitor: Ref<boolean>) {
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

  // The panel: open, whose chat it has, and what's happening with it.
  const panelOpen = ref(false);
  const panelChannel = ref<string | null>(null);
  const panelState = ref<"waiting" | "opening" | "shown" | "failed">("waiting");
  const panelError = ref("");
  const panelVisible = computed(() => panelOpen.value && !fillsMonitor.value);
  const panelMessage = computed(() => {
    switch (panelState.value) {
      case "waiting":
        return "Select a Twitch tile to see its chat.";
      case "opening":
        return "Opening the chat in Chatterino…";
      case "failed":
        return panelError.value;
      case "shown":
        return null;
    }
  });

  async function showInPanel(channel: string) {
    if (panelChannel.value === channel && panelState.value !== "failed") return;
    panelChannel.value = channel;
    if (panelState.value !== "shown") panelState.value = "opening";
    try {
      await invoke("show_chatterino_panel", { channel });
      if (!panelOpen.value) return closePanel();
      if (panelChannel.value === channel) panelState.value = "shown";
    } catch (e) {
      logError("show_chatterino_panel failed", e);
      if (panelChannel.value !== channel) return;
      panelState.value = "failed";
      panelError.value = String(e);
    }
  }

  function closePanel() {
    invoke("close_chatterino_panel").catch((e) => logError("close_chatterino_panel failed", e));
  }

  function togglePanel(id: string | null) {
    panelOpen.value = !panelOpen.value;
    if (!panelOpen.value) {
      panelChannel.value = null;
      panelState.value = "waiting";
      return closePanel();
    }
    const tile = id ? tiles.tiles.find((t) => t.id === id) : undefined;
    const channel = tile && twitchChannel(tile);
    if (channel) void showInPanel(channel);
  }

  watch(tiles.selectedId, (id) => {
    if (!id) return;
    if (following.value) void show(id, false);
    const tile = tiles.tiles.find((t) => t.id === id);
    const channel = tile && twitchChannel(tile);
    if (panelOpen.value && channel) void showInPanel(channel);
  });

  return {
    following,
    toggle,
    panel: { open: panelOpen, visible: panelVisible, channel: panelChannel, message: panelMessage, toggle: togglePanel },
  };
}
