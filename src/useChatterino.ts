import { computed, onUnmounted, ref, watch, type Ref } from "vue";
import { invoke } from "./bridge";
import { logError } from "./log";
import { isVideoLink, videoId } from "./links";
import { tileLabel, type TileState } from "./types";
import { favoriteFor } from "./useFavorites";
import type { useTiles } from "./useTiles";

/** A Twitch tile's channel, whose chat Chatterino can show. */
export function twitchChannel(tile: TileState): string | null {
  return tile.platform === "twitch" ? (favoriteFor(tile)?.channel ?? null) : null;
}

/** The chat the panel can show for a tile: a Twitch channel's, or a YouTube
 * page's, which Hydra's Chatterino plugin reads (chatterino.rs), with what
 * to call it. */
export function panelChat(tile: TileState): { channel: string; url?: string } | null {
  const twitch = twitchChannel(tile);
  if (twitch) return { channel: twitch };
  if (tile.platform !== "youtube") return null;
  if (isVideoLink(tile)) {
    const id = videoId(tile);
    return id ? { channel: tileLabel(tile), url: `https://www.youtube.com/watch?v=${id}` } : null;
  }
  const favorite = favoriteFor(tile);
  if (!favorite) return null;
  if (favorite.channel.startsWith("@")) {
    return { channel: favorite.channel, url: `https://www.youtube.com/@${encodeURIComponent(favorite.channel.slice(1))}/live` };
  }
  // A /live link (links.ts keeps them as URL.href, so encoded): @handle/live,
  // or channel/<id>/live.
  const name = favorite.channel.match(/^https:\/\/www\.youtube\.com\/(?:@|channel\/|c\/|user\/)?([^/]+)\/live$/)?.[1];
  return name ? { channel: tile.author ?? `@${decodeURIComponent(name)}`, url: favorite.channel } : null;
}

/** Chatterino shows tiles' chat (chatterino.rs). T: in a panel in Hydra's
 * window, of the selected Twitch or YouTube tile. Shift+T: in Chatterino's
 * own /watching split, which follows the selected Twitch tile until Shift+T
 * again. */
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
  // Which chat it is: the label can be the same for two of one channel's videos.
  const panelKey = ref<string | null>(null);
  // A video's channel is named once it plays, after its chat was asked for.
  const panelLabel = computed(() => {
    const tile = tiles.tiles.find((t) => t.id === tiles.selectedId.value);
    const chat = tile && panelChat(tile);
    return chat && (chat.url ?? chat.channel) === panelKey.value ? chat.channel : panelChannel.value;
  });
  const panelState = ref<"waiting" | "opening" | "shown" | "failed">("waiting");
  const panelError = ref("");
  // Shown under the panel's header until clicked: the plugin was updated.
  const panelNotice = ref<string | null>(null);
  const panelVisible = computed(() => panelOpen.value && !fillsMonitor.value);
  const panelMessage = computed(() => {
    switch (panelState.value) {
      case "waiting":
        return "Select a Twitch or YouTube tile to see its chat.";
      case "opening":
        return "Opening the chat in Chatterino…";
      case "failed":
        return panelError.value;
      case "shown":
        return null;
    }
  });

  async function showInPanel({ channel, url }: { channel: string; url?: string }) {
    const key = url ?? channel;
    if (panelKey.value === key && panelState.value !== "failed") return;
    panelKey.value = key;
    panelChannel.value = channel;
    if (panelState.value !== "shown") panelState.value = "opening";
    try {
      const shown = await invoke<{ notice: string | null }>("show_chatterino_panel", { channel, url });
      if (!panelOpen.value) return closePanel();
      if (shown.notice) panelNotice.value = shown.notice;
      if (panelKey.value === key) panelState.value = "shown";
    } catch (e) {
      logError("show_chatterino_panel failed", e);
      if (panelKey.value !== key) return;
      panelState.value = "failed";
      panelError.value = e instanceof Error ? e.message : String(e);
    }
  }

  function closePanel() {
    invoke("close_chatterino_panel").catch((e) => logError("close_chatterino_panel failed", e));
  }

  function togglePanel(id: string | null) {
    panelOpen.value = !panelOpen.value;
    if (!panelOpen.value) {
      panelChannel.value = null;
      panelKey.value = null;
      panelState.value = "waiting";
      panelNotice.value = null;
      return closePanel();
    }
    const tile = id ? tiles.tiles.find((t) => t.id === id) : undefined;
    const chat = tile && panelChat(tile);
    if (chat) void showInPanel(chat);
  }

  watch(tiles.selectedId, (id) => {
    if (!id) return;
    if (following.value) void show(id, false);
    const tile = tiles.tiles.find((t) => t.id === id);
    const chat = tile && panelChat(tile);
    if (panelOpen.value && chat) void showInPanel(chat);
  });

  // Back from Chatterino, where the plugin may have just been turned on.
  function retry() {
    const tile = tiles.tiles.find((t) => t.id === tiles.selectedId.value);
    const chat = tile && panelChat(tile);
    if (panelOpen.value && panelState.value === "failed" && chat) void showInPanel(chat);
  }
  addEventListener("focus", retry);
  onUnmounted(() => removeEventListener("focus", retry));

  return {
    following,
    toggle,
    panel: { open: panelOpen, visible: panelVisible, channel: panelLabel, message: panelMessage, notice: panelNotice, toggle: togglePanel },
  };
}
