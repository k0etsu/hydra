import { onMounted, onUnmounted, type Ref } from "vue";
import { neighbor, type Direction } from "./grid";
import type { useTiles } from "./useTiles";

// Arrow keys skip a video by this many seconds.
const SKIP: Record<string, number> = { arrowleft: -5, arrowright: 5, arrowdown: -60, arrowup: 60 };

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
    fillsMonitor: Ref<boolean>;
    setFullscreen: (id: string | null, monitor?: boolean) => void;
    spotlight: () => boolean;
    toggleSpotlight: () => void;
    toggleChat: (id: string | null) => void;
    toggleChatPanel: (id: string | null) => void;
    focusAddBox: () => void;
  }
) {
  /** Ctrl+arrow: select the tile in that direction (in fullscreen, show it
   * instead); with Shift, the selected tile trades places with it. With
   * nothing selected, the first tile gets selected. In the spotlight layout,
   * left and right bring the next or previous tile into the big spot. */
  function toNeighbor(direction: Direction, move: boolean) {
    const list = tiles.tiles;
    const index = list.findIndex((t) => t.id === tiles.selectedId.value);
    if (index === -1) {
      if (list.length && !move) void tiles.focus(list[0].id);
      return;
    }
    if (app.spotlight()) {
      if (move || (direction !== "left" && direction !== "right")) return;
      tiles.rotate(direction === "right" ? 1 : -1);
      void tiles.focus(list[0].id);
      if (app.fullscreenId.value) app.setFullscreen(list[0].id);
      return;
    }
    const next = neighbor(index, list.length, direction);
    if (next === null) return;
    if (move) return tiles.swap(list[index].id, list[next].id);
    void tiles.focus(list[next].id);
    if (app.fullscreenId.value) app.setFullscreen(list[next].id);
  }

  function onKeydown(e: KeyboardEvent) {
    // The right-click menu: any key closes it; Esc does nothing else.
    if (app.menu.value) {
      app.menu.value = null;
      if (e.key === "Escape") {
        e.preventDefault();
        return;
      }
    }
    // Ctrl only goes with the arrows (other tiles) and L (the add box).
    const arrow = e.key.toLowerCase() in SKIP;
    if ((e.ctrlKey && !arrow && e.key.toLowerCase() !== "l") || e.altKey || e.metaKey) return;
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
    if (e.key === "/" || (e.ctrlKey && e.key.toLowerCase() === "l")) {
      app.focusAddBox();
      e.preventDefault();
      return;
    }
    switch (e.key.toLowerCase()) {
      case "m":
        if (selected) void tiles.toggleMute(selected);
        break;
      case "c":
        if (selected) void tiles.toggleCompressor(selected);
        break;
      case "f":
      case "d": {
        // F fills the monitor, D the window; the other key switches between them.
        const monitor = e.key.toLowerCase() === "f";
        const shown = app.fullscreenId.value ?? selected;
        if (app.fullscreenId.value && app.fillsMonitor.value === monitor) app.setFullscreen(null);
        else if (shown) app.setFullscreen(shown, monitor);
        break;
      }
      case "s":
        app.toggleSpotlight();
        break;
      case "t":
        if (e.shiftKey) app.toggleChat(selected);
        else app.toggleChatPanel(selected);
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
        if (e.ctrlKey) toNeighbor(e.key.slice(5).toLowerCase() as Direction, e.shiftKey);
        else if (selected) void tiles.seek(selected, SKIP[e.key.toLowerCase()]);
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
