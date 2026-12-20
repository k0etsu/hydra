import { reactive } from "vue";
import { invoke, Channel, onWindowChange } from "./bridge";
import type { MpvEventMsg, Platform, TileState } from "./types";

// See the note on debug_log in commands.rs — devtools has been unreliable
// to drive via UI automation this session, so route diagnostics through the
// terminal instead. Fire-and-forget; never let a logging call itself throw.
function dlog(...args: unknown[]) {
  const line = args.map((a) => (typeof a === "string" ? a : JSON.stringify(a))).join(" ");
  console.log(line);
  invoke("debug_log", { message: line }).catch(() => {});
}

// GPU tiles: each one is a DirectComposition visual in the same tree as the
// page (see gpu_video.rs), positioned to track a DOM placeholder element's
// rect (see GpuTile.vue), instead of the SW-render + canvas pipeline in
// useTiles.ts. Kept separate from the main tiles composable while this is
// being proven out.
export function useGpuTiles() {
  const tiles = reactive<TileState[]>([]);
  // DOM elements whose bounding rect defines where each tile's video
  // visual should be placed — registered by GpuTile.vue.
  const elements = new Map<string, HTMLElement>();
  // Per-tile in-flight guard. The host dispatches every IPC call on its own
  // thread, so two overlapping set_gpu_bounds calls for one tile can land in
  // either order — a stale rect could win during a drag-resize. Instead,
  // at most one call per tile is in flight; requests arriving meanwhile
  // just mark it dirty, and the latest rect is sent once the call returns.
  const inFlight = new Set<string>();
  const dirty = new Set<string>();

  // Window resizes and DPI changes (pushed by host.rs) can move tiles
  // without resizing them, which GpuTile.vue's ResizeObserver won't see.
  onWindowChange(() => syncAllBounds());

  function findTile(id: string): TileState | undefined {
    return tiles.find((t) => t.id === id);
  }

  function registerElement(id: string, el: HTMLElement) {
    elements.set(id, el);
    void syncBounds(id);
  }

  function unregisterElement(id: string) {
    elements.delete(id);
    dirty.delete(id);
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
    await syncBounds(id);
  }

  async function removeStream(id: string) {
    const idx = tiles.findIndex((t) => t.id === id);
    if (idx === -1) return;
    tiles.splice(idx, 1);
    elements.delete(id);
    dirty.delete(id);
    try {
      await invoke("remove_gpu_stream", { tileId: id });
    } catch (e) {
      console.error("remove_gpu_stream failed", e);
    }
  }

  async function reload(id: string) {
    const tile = findTile(id);
    if (!tile) return;
    tile.status = "loading";
    tile.errorMessage = undefined;
    try {
      await invoke("reload_gpu_stream", { tileId: id });
    } catch (e) {
      const t = findTile(id);
      if (t) {
        t.status = "error";
        t.errorMessage = String(e);
      }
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

  /** Converts a DOM element's viewport rect to client-area physical
   * pixels and moves/resizes that tile's video visual to match. */
  async function syncBounds(id: string) {
    if (inFlight.has(id)) {
      dirty.add(id);
      return;
    }
    const el = elements.get(id);
    if (!el) return;
    const rect = el.getBoundingClientRect();
    if (rect.width < 1 || rect.height < 1) return;

    const scale = window.devicePixelRatio;
    const x = Math.round(rect.left * scale);
    const y = Math.round(rect.top * scale);
    const width = Math.round(rect.right * scale) - x;
    const height = Math.round(rect.bottom * scale) - y;

    inFlight.add(id);
    try {
      await invoke("set_gpu_bounds", { tileId: id, x, y, width, height });
    } catch (e) {
      dlog("[gpu syncBounds]", id, "failed:", String(e));
    } finally {
      inFlight.delete(id);
    }
    if (dirty.delete(id)) void syncBounds(id);
  }

  /** Call whenever any tile might have moved, to reposition every gpu tile. */
  function syncAllBounds() {
    for (const id of elements.keys()) void syncBounds(id);
  }

  return {
    tiles,
    addStream,
    removeStream,
    reload,
    toggleMute,
    registerElement,
    unregisterElement,
    syncBounds,
    syncAllBounds,
  };
}
