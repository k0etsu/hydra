import { computed, onUnmounted, ref, watch, type Ref } from "vue";
import { invoke } from "./bridge";
import { log, logError } from "./log";
import type { TileState } from "./types";
import type { Settings } from "./useSettings";
import type { useTiles } from "./useTiles";

// Twitch's and YouTube's chats grow for as long as they're open. Once one
// has twice what it took in its first minute, or this much if more, it
// starts over in a new process (chat.rs measures it). A busy Twitch chat
// takes about 300 MB to begin with.
const CHAT_MEMORY_FLOOR_MB = 500;
const CHAT_MEMORY_GROWTH = 2;
const CHAT_MEMORY_CHECK_MS = 60_000;
// How long to wait for the old process to go: a chat loaded again while it's
// still there goes back into it, with all it had taken.
const CHAT_EXIT_WAIT_MS = 30_000;

/** A tile's live chat, as a page Hydra can embed: a Twitch channel's, or a
 * YouTube live stream's once its video is known. Not for videos. */
export function chatUrl(tile: TileState, host: string): string | null {
  if (tile.platform === "twitch") {
    if (tile.channel.startsWith("http")) return null;
    return `https://www.twitch.tv/embed/${encodeURIComponent(tile.channel.toLowerCase())}/chat?parent=${host}&darkpopout`;
  }
  if (!tile.live || !tile.videoId) return null;
  return `https://www.youtube.com/live_chat?v=${encodeURIComponent(tile.videoId)}&embed_domain=${host}&dark_theme=1`;
}

/** T: the chat panel at the right of the window, with the selected tile's
 * chat. Only one chat is ever loaded, and none while the panel is closed or
 * a tile fills the screen. */
export function useChat(
  tiles: ReturnType<typeof useTiles>,
  settings: Settings,
  update: (changes: Partial<Settings>) => void,
  fillsMonitor: Ref<boolean>
) {
  // The tile whose chat shows: the selected one, or the last one selected.
  const chatId = ref<string | null>(null);
  watch(
    tiles.selectedId,
    (id) => {
      if (id) chatId.value = id;
    },
    { immediate: true }
  );
  const tile = computed(() => tiles.tiles.find((t) => t.id === chatId.value) ?? null);
  const visible = computed(() => settings.chatOpen && !settings.chatInChatterino && !fillsMonitor.value);
  // While the chat is away, for its process to go.
  const restarting = ref(false);
  const url = computed(() =>
    visible.value && !restarting.value && tile.value ? chatUrl(tile.value, location.hostname) : null
  );

  const measure = () => invoke<{ mb: number; processes: number[] }>("chat_memory");
  // What the chat took when first measured in the processes it's in now.
  let start = { mb: 0, processes: [] as number[] };

  async function checkMemory() {
    if (!url.value || restarting.value) return;
    try {
      const { mb, processes } = await measure();
      if (processes.some((pid) => !start.processes.includes(pid))) start = { mb, processes };
      if (mb <= Math.max(CHAT_MEMORY_FLOOR_MB, start.mb * CHAT_MEMORY_GROWTH)) return;
      restarting.value = true;
      const since = Date.now();
      while (Date.now() - since < CHAT_EXIT_WAIT_MS) {
        await new Promise((r) => setTimeout(r, 1000));
        if (!(await invoke<number[]>("still_running", { pids: processes })).length) break;
      }
      log(`the chat took ${mb} MB (${start.mb} MB at first): started it over after ${Math.round((Date.now() - since) / 1000)} s`);
    } catch (e) {
      logError("chat_memory failed", e);
    } finally {
      restarting.value = false;
    }
  }
  const timer = setInterval(() => void checkMemory(), CHAT_MEMORY_CHECK_MS);
  onUnmounted(() => clearInterval(timer));

  function toggle() {
    update({ chatOpen: !settings.chatOpen });
  }

  return { tile, visible, url, restarting, toggle };
}
