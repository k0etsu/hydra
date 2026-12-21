<script setup lang="ts">
import { logError } from "./log";
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "./bridge";
import TileGrid from "./components/TileGrid.vue";
import AddStreamBar from "./components/AddStreamBar.vue";
import FavoritesPanel from "./components/FavoritesPanel.vue";
import { useTiles } from "./useTiles";
import { useSettings, type Settings } from "./useSettings";
import SettingsModal from "./components/SettingsModal.vue";
import ShortcutsModal from "./components/ShortcutsModal.vue";
import ContextMenu, { type MenuItem } from "./components/ContextMenu.vue";
import { pageUrl, pageUrlAtPosition } from "./links";
import { pickHeight, qualityChoices } from "./quality";
import { useUpdates } from "./useUpdates";
import { favoriteFor, favoriteKey, useFavorites } from "./useFavorites";
import type { Favorite, TileState } from "./types";

const { settings, loaded: settingsLoaded, update: updateSettings } = useSettings();
const updates = useUpdates(settings, updateSettings, settingsLoaded);

const {
  tiles,
  addStream,
  removeStream,
  reload,
  reorder,
  focus,
  selectedId,
  deselectAll,
  toggleMute,
  togglePause,
  flashText,
  seek,
  seekTo,
  setVolume,
  applyDefaultVolume,
  setQuality,
  applyDefaultQuality,
  toggleCompressor,
  resizeTile,
  frameConsumed,
  setFrameHandler,
  registerGpuElement,
  unregisterGpuElement,
  syncBounds,
  syncAllBounds,
  restore,
} = useTiles({
  defaultVolume: () => settings.defaultVolume,
  maxHeight: () => settings.maxHeight,
  settingsLoaded,
});

const favs = useFavorites();
const favoritesOpen = ref(false);
const settingsOpen = ref(false);
const shortcutsOpen = ref(false);

function openLog() {
  invoke("open_data_folder").catch((e) => logError("open_data_folder failed", e));
}

function showShortcuts() {
  settingsOpen.value = false;
  shortcutsOpen.value = true;
}

function changeSettings(changes: Partial<Settings>) {
  const before = settings.maxHeight;
  updateSettings(changes);
  if (changes.maxHeight !== undefined) applyDefaultQuality(before, changes.maxHeight);
  if (changes.defaultVolume !== undefined) void applyDefaultVolume(changes.defaultVolume);
}
const LIVE_RECHECK_MS = 120_000;
let lastChecked = 0;
let recheckTimer: ReturnType<typeof setInterval> | undefined;

function refreshFavorites() {
  lastChecked = Date.now();
  favs.refresh();
}

// Check who's live when the panel opens (unless that just happened), and
// keep checking while it stays open.
watch(favoritesOpen, (open) => {
  clearInterval(recheckTimer);
  if (!open) return;
  if (Date.now() - lastChecked > LIVE_RECHECK_MS / 2) refreshFavorites();
  recheckTimer = setInterval(refreshFavorites, LIVE_RECHECK_MS);
});
onUnmounted(() => clearInterval(recheckTimer));

/** The channel a tile has open live. A video belongs to a channel (that's
 * what its ♡ saves) but isn't its stream. */
function openChannel(t: TileState): string | null {
  const f = t.live === false ? null : favoriteFor(t);
  return f && favoriteKey(f);
}

function tileForFavorite(f: Favorite) {
  const key = favoriteKey(f);
  return tiles.find((t) => openChannel(t) === key);
}

const openKeys = computed(
  () => new Set(tiles.map(openChannel).filter((key) => key !== null))
);

/** Opens a favorite as a new tile — or, if it's already open, focuses it. */
function openFavorite(f: Favorite) {
  const existing = tileForFavorite(f);
  if (existing) void focus(existing.id);
  else void addStream(f.platform, f.channel);
}

function toggleFavorite(id: string) {
  const tile = tiles.find((t) => t.id === id);
  if (tile) favs.toggle(tile);
}

// F: the selected tile fills the screen (borderless window over the whole
// monitor, nothing else shown); F or Esc restores.
const fullscreenId = ref<string | null>(null);

function setFullscreen(id: string | null) {
  fullscreenId.value = id;
  if (id) favoritesOpen.value = false;
  void invoke("set_fullscreen", { on: id !== null }).catch((e) => logError("set_fullscreen failed", e));
}

// Removing the fullscreen tile (or a page reload's restore) leaves nothing
// to show; drop back to the grid.
watch(
  () => fullscreenId.value !== null && !tiles.some((t) => t.id === fullscreenId.value),
  (gone) => gone && setFullscreen(null)
);

/** M: mute/unmute the selected tile. C: toggle its compressor. F:
 * fullscreen it. On videos, not live streams: Space pauses, ← / →,
 * Ctrl+← / → and ↑ / ↓ skip 5, 30 and 60 s. ?: the shortcuts panel. Esc: leave fullscreen, else close
 * the favorites panel, else deselect and mute all. Ignored while typing in a
 * text field (Esc there just leaves the field). Keep ShortcutsModal.vue in
 * sync. */
// Arrow keys skip a video (VOD) by this many seconds; Ctrl+← / → by the second.
const SKIP: Record<string, [number, number]> = {
  arrowleft: [-5, -30],
  arrowright: [5, 30],
  arrowdown: [-60, -60],
  arrowup: [60, 60],
};

/** A click on a tile selects it. On a video that's already selected it
 * pauses or plays, so switching between tiles never pauses anything. */
function clickTile(id: string) {
  const tile = tiles.find((t) => t.id === id);
  if (selectedId.value === id && tile?.status === "playing" && tile.live === false) void togglePause(id);
  else void focus(id);
}

/** The play button, or Play in the menu: also selects, so you hear it. */
function playVideo(id: string) {
  if (selectedId.value !== id) void focus(id);
  void togglePause(id);
}

// Right-click menu of a tile.
const menu = ref<{ id: string; x: number; y: number } | null>(null);

function onContextMenu(e: MouseEvent) {
  const target = e.target as Element;
  // Text fields keep the browser's menu, for Paste.
  if (target.closest("input[type=text], input:not([type]), textarea")) return;
  e.preventDefault();
  const id = target.closest<HTMLElement>("[data-tile-id]")?.dataset.tileId;
  menu.value = id ? { id, x: e.clientX, y: e.clientY } : null;
}
onMounted(() => window.addEventListener("contextmenu", onContextMenu));
onUnmounted(() => window.removeEventListener("contextmenu", onContextMenu));

function copyLink(id: string, url: string) {
  navigator.clipboard.writeText(url).then(
    () => flashText(id, "Link copied"),
    (e) => {
      logError("copying the link failed", e);
      flashText(id, "Couldn't copy the link");
    }
  );
}

const menuItems = computed<MenuItem[]>(() => {
  const id = menu.value?.id;
  const tile = tiles.find((t) => t.id === id);
  if (!id || !tile) return [];
  const items: MenuItem[] = [];
  const video = tile.live === false;
  if (video && tile.status === "playing") {
    items.push(
      tile.paused
        ? { label: "Play", keys: "Space", run: () => playVideo(id) }
        : { label: "Pause", keys: "Space", run: () => void togglePause(id) }
    );
  }
  items.push(
    { label: tile.muted ? "Unmute" : "Mute", keys: "M", run: () => void toggleMute(id) },
    {
      label: tile.compressor ? "Turn compressor off" : "Turn compressor on",
      keys: "C",
      run: () => void toggleCompressor(id),
    },
    fullscreenId.value
      ? { label: "Exit fullscreen", keys: "F", run: () => setFullscreen(null) }
      : {
          label: "Fullscreen",
          keys: "F",
          run: () => {
            if (selectedId.value !== id) void focus(id);
            setFullscreen(id);
          },
        }
  );

  if (tile.qualities && tile.qualities.length > 1) {
    const playing = pickHeight(tile.qualities, tile.quality ?? settings.maxHeight);
    items.push({
      label: `Quality: ${playing}p`,
      choices: qualityChoices(tile, settings.maxHeight).map(({ label, value, chosen }, i) => ({
        label,
        chosen,
        divider: i === 2,
        run: () => void setQuality(id, value),
      })),
    });
  }

  const url = pageUrl(tile);
  items.push(
    {
      label: "Open in browser",
      divider: true,
      run: () => void invoke("open_url", { url }).catch((e) => logError("open_url failed", e)),
    },
    { label: "Copy link", run: () => copyLink(id, url) }
  );
  const urlAt = pageUrlAtPosition(tile);
  if (urlAt) items.push({ label: "Copy link at current time", run: () => copyLink(id, urlAt) });
  const channel = favoriteFor(tile);
  if (video && channel) items.push({ label: "Open channel's live stream", run: () => openFavorite(channel) });

  if (channel) {
    items.push({
      label: favs.isFavorite(tile) ? "Remove from favorites" : "Add to favorites",
      divider: true,
      run: () => toggleFavorite(id),
    });
  }
  items.push(
    { label: "Reload", divider: !channel, run: () => void reload(id) },
    { label: "Remove", run: () => void removeStream(id) }
  );
  return items;
});

function onKeydown(e: KeyboardEvent) {
  // The right-click menu: any key closes it; Esc does nothing else.
  if (menu.value) {
    menu.value = null;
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
  if (shortcutsOpen.value) {
    if (e.key === "Escape" || e.key === "?") {
      shortcutsOpen.value = false;
      e.preventDefault();
    }
    return;
  }
  if (settingsOpen.value) {
    if (e.key === "Escape") {
      settingsOpen.value = false;
      e.preventDefault();
    }
    return;
  }
  const target = e.target as HTMLElement;
  if (target.closest("input, textarea, select") || target.isContentEditable) {
    if (e.key === "Escape") target.blur();
    return;
  }
  const selected = selectedId.value;
  switch (e.key.toLowerCase()) {
    case "m":
      if (selected) void toggleMute(selected);
      break;
    case "c":
      if (selected) void toggleCompressor(selected);
      break;
    case "f":
      if (fullscreenId.value) setFullscreen(null);
      else if (selected) setFullscreen(selected);
      break;
    case "?":
      shortcutsOpen.value = true;
      break;
    case " ":
      if (selected) void togglePause(selected);
      break;
    case "arrowleft":
    case "arrowright":
    case "arrowup":
    case "arrowdown":
      if (selected) void seek(selected, SKIP[e.key.toLowerCase()][e.ctrlKey ? 1 : 0]);
      break;
    case "escape":
      if (fullscreenId.value) setFullscreen(null);
      else if (favoritesOpen.value) favoritesOpen.value = false;
      else void deselectAll();
      break;
    default:
      return;
  }
  e.preventDefault();
}

onMounted(() => window.addEventListener("keydown", onKeydown));
onUnmounted(() => window.removeEventListener("keydown", onKeydown));

// A press anywhere outside the favorites panel closes it. The ☰ button
// toggles it itself, so it's left out. The press still does its normal job
// (e.g. selecting a tile).
function onPointerDownOutside(e: PointerEvent) {
  if (!favoritesOpen.value) return;
  if ((e.target as Element).closest(".favorites, .add-bar button.menu")) return;
  favoritesOpen.value = false;
}
onMounted(() => window.addEventListener("pointerdown", onPointerDownOutside, true));
onUnmounted(() => window.removeEventListener("pointerdown", onPointerDownOutside, true));

onMounted(async () => {
  // Drop anything a previous page load left running before restoring —
  // see reset_streams in commands.rs.
  await invoke("reset_streams").catch((e) => logError("reset_streams failed", e));
  restore();
});

// Adding, removing or reordering tiles reflows the CSS grid, which can move
// a GPU tile without resizing it — the one case its own ResizeObserver (see
// GpuTile.vue) won't catch. Re-sync after the DOM has actually reflowed.
watch(
  () => `${tiles.map((t) => `${t.id}:${t.renderer}`).join()}|${fullscreenId.value}`,
  async () => {
    await nextTick();
    syncAllBounds();
  }
);
</script>

<template>
  <main class="app">
    <AddStreamBar
      v-show="!fullscreenId"
      :favorites-open="favoritesOpen"
      :update-available="updates.showDot.value"
      @add="addStream"
      @toggle-favorites="favoritesOpen = !favoritesOpen"
      @open-settings="settingsOpen = true"
    />
    <div class="grid-area">
      <FavoritesPanel
        v-if="favoritesOpen"
        :favorites="favs.favorites"
        :live="favs.live"
        :open-keys="openKeys"
        @open="openFavorite"
        @remove="favs.remove"
        @refresh="refreshFavorites"
      />
      <div v-if="tiles.length === 0" class="empty-hint">
        Add a Twitch name, @YouTube handle, or link above to start watching.
      </div>
      <TileGrid
        v-else
        :tiles="tiles"
        :selected-id="selectedId"
        :fullscreen-id="fullscreenId"
        :debug="settings.debugInfo"
        :is-favorite="favs.isFavorite"
        @toggle-favorite="toggleFavorite"
        @remove="removeStream"
        @reload="reload"
        @focus="clickTile"
        @toggle-mute="toggleMute"
        @play="playVideo"
        @seek-to="seekTo"
        @volume="setVolume"
        @resize="resizeTile"
        @frame-consumed="frameConsumed"
        @register-frame-handler="setFrameHandler"
        @drag-reorder="reorder"
        @gpu-register="registerGpuElement"
        @gpu-unregister="unregisterGpuElement"
        @gpu-resize="syncBounds"
      />
    </div>
    <ContextMenu
      v-if="menu && menuItems.length"
      :key="`${menu.id} ${menu.x} ${menu.y}`"
      :x="menu.x"
      :y="menu.y"
      :items="menuItems"
      @close="menu = null"
    />
    <Transition name="fade">
      <SettingsModal
        v-if="settingsOpen"
        :settings="settings"
        :updates="updates"
        @change="changeSettings"
        @close="settingsOpen = false"
        @show-shortcuts="showShortcuts"
        @open-log="openLog"
      />
    </Transition>
    <Transition name="fade">
      <ShortcutsModal v-if="shortcutsOpen" @close="shortcutsOpen = false" />
    </Transition>
  </main>
</template>

<style>
:root {
  color-scheme: dark;
}

/* Settings modal fade-in/out. */
.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.15s ease;
}

.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}

body {
  margin: 0;
  background: transparent;
  color: #eee;
  font-family: system-ui, sans-serif;
}

.app {
  display: flex;
  flex-direction: column;
  height: 100vh;
}

.grid-area {
  position: relative;
  flex: 1;
  min-height: 0;
}

.empty-hint {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: #888;
}
</style>
