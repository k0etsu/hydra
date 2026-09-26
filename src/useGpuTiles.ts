import { reactive } from "vue";
import { invoke, Channel } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { MpvEventMsg, Platform, TileState } from "./types";

// See the note on debug_log in commands.rs — devtools has been unreliable
// to drive via UI automation this session, so route diagnostics through the
// terminal instead. Fire-and-forget; never let a logging call itself throw.
function dlog(...args: unknown[]) {
  const line = args.map((a) => (typeof a === "string" ? a : JSON.stringify(a))).join(" ");
  console.log(line);
  invoke("debug_log", { message: line }).catch(() => {});
}

// Option A prototype: each tile here is a native overlay window positioned
// to track a DOM placeholder element's on-screen rect (see GpuTile.vue),
// hosting a hardware-GPU-rendered mpv surface instead of the SW-render +
// canvas pipeline in useTiles.ts. Deliberately kept separate from the main
// tiles composable while this is being proven out.
export function useGpuTiles() {
  const tiles = reactive<TileState[]>([]);
  // DOM elements whose bounding rect defines where each tile's native
  // overlay window should be positioned — registered by GpuTile.vue.
  const elements = new Map<string, HTMLElement>();
  // Per-tile monotonic counter so that during a continuous drag-resize
  // (many rapid onMoved/onResized events, each triggering an async
  // syncBounds with 2+ awaited IPC round-trips) an older call that happens
  // to resolve *after* a newer one can't clobber it with a stale position —
  // observed as the overlay window visibly lagging behind/jumping back to
  // an old spot mid-drag.
  const syncSeq = new Map<string, number>();
  let cachedScale: number | null = null;

  function findTile(id: string): TileState | undefined {
    return tiles.find((t) => t.id === id);
  }

  function registerElement(id: string, el: HTMLElement) {
    elements.set(id, el);
    void syncBounds(id);
  }

  function unregisterElement(id: string) {
    elements.delete(id);
  }

  async function addStream(platform: Platform, channel: string) {
    const id = crypto.randomUUID();
    const tile: TileState = { id, platform, channel, muted: true, status: "loading" };
    tiles.push(tile);

    const events = new Channel<MpvEventMsg>();
    events.onmessage = (msg) => {
      const t = findTile(id);
      if (!t) return;
      if (msg.event === "FileLoaded") {
        t.status = "playing";
        t.errorMessage = undefined;
      } else if (msg.event === "FileEnded" && t.status !== "error") {
        t.status = "error";
        t.errorMessage = "stream ended";
      }
    };

    try {
      await invoke("add_gpu_stream", { tileId: id, platform, channel, events });
    } catch (e) {
      const t = findTile(id);
      if (t) {
        t.status = "error";
        t.errorMessage = String(e);
      }
      return;
    }
    // The overlay window is created blank at 1x1 — position it immediately.
    await syncBounds(id);
  }

  async function removeStream(id: string) {
    const idx = tiles.findIndex((t) => t.id === id);
    if (idx === -1) return;
    tiles.splice(idx, 1);
    elements.delete(id);
    syncSeq.delete(id);
    try {
      await invoke("remove_gpu_stream", { tileId: id });
    } catch (e) {
      console.error("remove_gpu_stream failed", e);
    }
  }

  async function toggleMute(id: string) {
    const tile = findTile(id);
    if (!tile) return;
    tile.muted = !tile.muted;
    try {
      await invoke("set_gpu_mute", { tileId: id, muted: tile.muted });
    } catch (e) {
      console.error("set_gpu_mute failed", e);
    }
  }

  /** Converts a DOM element's viewport rect to absolute physical screen
   * coordinates and repositions that tile's native overlay window. */
  async function syncBounds(id: string) {
    const mySeq = (syncSeq.get(id) ?? 0) + 1;
    syncSeq.set(id, mySeq);
    try {
      const el = elements.get(id);
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width < 1 || rect.height < 1) return;

      const appWindow = getCurrentWindow();
      // scaleFactor (DPI) essentially never changes mid-drag — cache it to
      // cut one of the (otherwise 3) sequential IPC round-trips per call,
      // which matters a lot for how far behind the overlay lags during a
      // continuous drag-resize.
      if (cachedScale === null) cachedScale = await appWindow.scaleFactor();
      const scale = cachedScale;
      const innerPos = await appWindow.innerPosition();

      // A newer syncBounds call for this same tile has started (and may
      // already have finished) since this one did — its result is more
      // current than whatever we're about to compute, so drop this one
      // rather than risk overwriting a correct newer position with a stale
      // one once our own awaits above finally resolve.
      if (syncSeq.get(id) !== mySeq) return;

      const x = Math.round(innerPos.x + rect.left * scale);
      const y = Math.round(innerPos.y + rect.top * scale);
      const width = Math.round(rect.width * scale);
      const height = Math.round(rect.height * scale);

      await invoke("set_gpu_bounds", { tileId: id, x, y, width, height });
    } catch (e) {
      // Most commonly: the tile isn't registered on the Rust side yet
      // (add_gpu_stream still resolving via streamlink). Not retried here
      // yet — the next move/resize event will simply try again.
      dlog("[gpu syncBounds]", id, "failed:", String(e));
    }
  }

  /** Call from a window move/resize listener to reposition every gpu tile. */
  async function syncAllBounds() {
    for (const id of elements.keys()) {
      await syncBounds(id);
    }
  }

  return {
    tiles,
    addStream,
    removeStream,
    toggleMute,
    registerElement,
    unregisterElement,
    syncBounds,
    syncAllBounds,
  };
}
