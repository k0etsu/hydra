import { reactive } from "vue";
import { invoke, Channel, onWindowChange, type WindowInfo } from "./bridge";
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
  // (many rapid window-info pushes, each triggering an async syncBounds
  // with an IPC round trip) an older call that happens to resolve *after*
  // a newer one can't clobber it with a stale position.
  const syncSeq = new Map<string, number>();
  // Kept current by onWindowChange (see below) instead of an async
  // getCurrentWindow().scaleFactor()/.innerPosition() round trip per call —
  // the old Tauri window APIs this replaced don't exist for a
  // manually-hosted window, so the host now just pushes changes directly.
  let windowInfo: WindowInfo | null = null;

  onWindowChange((info) => {
    windowInfo = info;
    void syncAllBounds();
  });
  void invoke<WindowInfo>("get_window_info").then((info) => {
    windowInfo = info;
    void syncAllBounds();
  });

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
      if (!el || !windowInfo) return;
      const rect = el.getBoundingClientRect();
      if (rect.width < 1 || rect.height < 1) return;

      const scale = windowInfo.scale;
      const x = Math.round(windowInfo.x + rect.left * scale);
      const y = Math.round(windowInfo.y + rect.top * scale);
      const width = Math.round(rect.width * scale);
      const height = Math.round(rect.height * scale);

      // A newer syncBounds call for this same tile has started since this
      // one did — drop this one rather than risk overwriting a correct
      // newer position with a stale one.
      if (syncSeq.get(id) !== mySeq) return;

      await invoke("set_gpu_bounds", { tileId: id, x, y, width, height });
    } catch (e) {
      // Most commonly: the tile isn't registered on the Rust side yet
      // (add_gpu_stream still resolving via streamlink). Not retried here
      // yet — the next window-info push or registration will try again.
      dlog("[gpu syncBounds]", id, "failed:", String(e));
    }
  }

  /** Call whenever the window moves/resizes, or any tile might have moved
   * within it, to reposition every gpu tile. */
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
