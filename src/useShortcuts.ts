import { onMounted, onUnmounted, type Ref } from "vue";
import type { useTiles } from "./useTiles";

// Arrow keys skip a video by this many seconds; Ctrl+← / → by the second.
const SKIP: Record<string, [number, number]> = {
  arrowleft: [-5, -30],
  arrowright: [5, 30],
  arrowdown: [-60, -60],
  arrowup: [60, 60],
};

/** The keyboard shortcuts, as ShortcutsModal.vue lists them. They're for the
 * selected tile, and off while typing in a text field (Esc just leaves it).
 * Esc closes or leaves one thing at a time, and finally deselects. */
export function useShortcuts(
  tiles: ReturnType<typeof useTiles>,
  app: {
    menu: Ref<unknown>;
    shortcutsOpen: Ref<boolean>;
    settingsOpen: Ref<boolean>;
    favoritesOpen: Ref<boolean>;
    fullscreenId: Ref<string | null>;
    setFullscreen: (id: string | null) => void;
  }
) {
  function onKeydown(e: KeyboardEvent) {
    // The right-click menu: any key closes it; Esc does nothing else.
    if (app.menu.value) {
      app.menu.value = null;
      if (e.key === "Escape") {
        e.preventDefault();
        return;
      }
    }
    // Ctrl only goes with ← / → (30 s skips).
    const ctrlArrow = e.ctrlKey && (e.key === "ArrowLeft" || e.key === "ArrowRight");
    if ((e.ctrlKey && !ctrlArrow) || e.altKey || e.metaKey) return;
    // A dialog open: Esc (or ? for the shortcuts panel) closes it, and the
    // tile shortcuts wait.
    if (app.shortcutsOpen.value) {
      if (e.key === "Escape" || e.key === "?") {
        app.shortcutsOpen.value = false;
        e.preventDefault();
      }
      return;
    }
    if (app.settingsOpen.value) {
      if (e.key === "Escape") {
        app.settingsOpen.value = false;
        e.preventDefault();
      }
      return;
    }
    const target = e.target as HTMLElement;
    if (target.closest("input, textarea, select") || target.isContentEditable) {
      if (e.key === "Escape") target.blur();
      return;
    }
    const selected = tiles.selectedId.value;
    switch (e.key.toLowerCase()) {
      case "m":
        if (selected) void tiles.toggleMute(selected);
        break;
      case "c":
        if (selected) void tiles.toggleCompressor(selected);
        break;
      case "f":
        if (app.fullscreenId.value) app.setFullscreen(null);
        else if (selected) app.setFullscreen(selected);
        break;
      case "?":
        app.shortcutsOpen.value = true;
        break;
      case " ":
        if (selected) void tiles.togglePause(selected);
        break;
      case "arrowleft":
      case "arrowright":
      case "arrowup":
      case "arrowdown":
        if (selected) void tiles.seek(selected, SKIP[e.key.toLowerCase()][e.ctrlKey ? 1 : 0]);
        break;
      case "escape":
        if (app.fullscreenId.value) app.setFullscreen(null);
        else if (app.favoritesOpen.value) app.favoritesOpen.value = false;
        else void tiles.deselectAll();
        break;
      default:
        return;
    }
    e.preventDefault();
  }

  onMounted(() => window.addEventListener("keydown", onKeydown));
  onUnmounted(() => window.removeEventListener("keydown", onKeydown));
}
