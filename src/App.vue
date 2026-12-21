<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import TileGrid from "./components/TileGrid.vue";
import AddStreamBar from "./components/AddStreamBar.vue";
import FavoritesPanel from "./components/FavoritesPanel.vue";
import { useTiles } from "./useTiles";
import { useSettings, type Settings } from "./useSettings";
import SettingsModal from "./components/SettingsModal.vue";
import ShortcutsModal from "./components/ShortcutsModal.vue";
import ContextMenu from "./components/ContextMenu.vue";
import { tell } from "./log";
import { useShortcuts } from "./useShortcuts";
import { useTileMenu } from "./useTileMenu";
import { useUpdates } from "./useUpdates";
import { placeAllVideos } from "./video";
import { favoriteFor, favoriteKey, useFavorites } from "./useFavorites";
import type { Favorite, TileState } from "./types";

const { settings, loaded: settingsLoaded, update: updateSettings } = useSettings();
const updates = useUpdates(settings, updateSettings, settingsLoaded);

const tileActions = useTiles({
  defaultVolume: () => settings.defaultVolume,
  maxHeight: () => settings.maxHeight,
  settingsLoaded,
});
const { tiles, selectedId, focus, reload, togglePause } = tileActions;

const favs = useFavorites();
const favoritesOpen = ref(false);
const settingsOpen = ref(false);
const shortcutsOpen = ref(false);

function openLog() {
  void tell("open_data_folder");
}

function showShortcuts() {
  settingsOpen.value = false;
  shortcutsOpen.value = true;
}

function changeSettings(changes: Partial<Settings>) {
  const before = settings.maxHeight;
  updateSettings(changes);
  if (changes.maxHeight !== undefined) tileActions.applyDefaultQuality(before, changes.maxHeight);
  if (changes.defaultVolume !== undefined) void tileActions.applyDefaultVolume(changes.defaultVolume);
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
  else void tileActions.addStream(f.platform, f.channel);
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
  void tell("set_fullscreen", { on: id !== null });
}

// Removing the fullscreen tile (or a page reload's restore) leaves nothing
// to show; drop back to the grid.
watch(
  () => fullscreenId.value !== null && !tiles.some((t) => t.id === fullscreenId.value),
  (gone) => gone && setFullscreen(null)
);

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

const { menu, menuItems } = useTileMenu(tileActions, {
  settings,
  fullscreenId,
  setFullscreen,
  playVideo,
  openFavorite,
  toggleFavorite,
  isFavorite: favs.isFavorite,
});
useShortcuts(tileActions, { menu, shortcutsOpen, settingsOpen, favoritesOpen, fullscreenId, setFullscreen });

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
  await tell("reset_streams");
  tileActions.restore();
});

// Adding, removing or reordering tiles can move others without resizing them.
watch(
  () => `${tiles.map((t) => t.id).join()}|${fullscreenId.value}`,
  async () => {
    await nextTick();
    placeAllVideos();
  }
);
</script>

<template>
  <main class="app">
    <AddStreamBar
      v-show="!fullscreenId"
      :favorites-open="favoritesOpen"
      :update-available="updates.showDot.value"
      @add="tileActions.addStream"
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
        @remove="tileActions.removeStream"
        @reload="reload"
        @focus="clickTile"
        @toggle-mute="tileActions.toggleMute"
        @play="playVideo"
        @seek-to="tileActions.seekTo"
        @volume="tileActions.setVolume"
        @drag-reorder="tileActions.reorder"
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
