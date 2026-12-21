import { logError } from "./log";
import { onBeforeUnmount, ref, watch } from "vue";
import { invoke } from "./bridge";

const IDLE_AFTER_MS = 3000;

// The host hides the pointer itself: WebView2 reports CSS `cursor: none`
// the same as its default arrow, so the page can't do it with CSS.
let pointerHidden = false;
function hidePointer(hidden: boolean) {
  if (hidden === pointerHidden) return;
  pointerHidden = hidden;
  invoke("set_cursor_hidden", { hidden }).catch((e) => logError("set_cursor_hidden failed", e));
}

/** Like a video player: once the pointer has rested on a tile for a few
 * seconds, the tile goes idle, which hides the pointer (via the host) and
 * the hover bar (CSS in Tile.vue / GpuTile.vue). Moving, scrolling or
 * leaving the tile wakes it. Resting on the hover bar itself never goes idle, so the
 * controls don't vanish from under the pointer. Only while active() (the
 * tile is playing): offline or loading tiles keep their pointer and text. */
export function useIdle(active: () => boolean) {
  const idle = ref(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  function wake(e: Event) {
    idle.value = false;
    clearTimeout(timer);
    if (!active() || (e.target as Element | null)?.closest(".tile-bar, .timeline")) return;
    timer = setTimeout(() => (idle.value = true), IDLE_AFTER_MS);
  }

  function leave() {
    idle.value = false;
    clearTimeout(timer);
  }

  watch(idle, hidePointer);
  // Stopped playing (stream ended, reconnecting...) while idle: show it all.
  watch(active, (on) => {
    if (!on) leave();
  });

  onBeforeUnmount(() => {
    clearTimeout(timer);
    if (idle.value) hidePointer(false);
  });

  return { idle, wake, leave };
}
