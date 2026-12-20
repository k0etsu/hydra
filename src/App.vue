<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "./bridge";
import TileGrid from "./components/TileGrid.vue";
import AddStreamBar from "./components/AddStreamBar.vue";
import FavoritesPanel from "./components/FavoritesPanel.vue";
import { useTiles } from "./useTiles";
import { favoriteFor, favoriteKey, useFavorites } from "./useFavorites";
import type { Favorite } from "./types";

const {
  tiles,
  addStream,
  removeStream,
  reload,
  reorder,
  focus,
  toggleMute,
  resizeTile,
  frameConsumed,
  setFrameHandler,
  registerGpuElement,
  unregisterGpuElement,
  syncBounds,
  syncAllBounds,
  restore,
} = useTiles();

const favs = useFavorites();
const favoritesOpen = ref(false);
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

function tileForFavorite(f: Favorite) {
  const key = favoriteKey(f);
  return tiles.find((t) => {
    const tf = favoriteFor(t);
    return tf !== null && favoriteKey(tf) === key;
  });
}

const openKeys = computed(
  () => new Set(tiles.map(favoriteFor).filter((f) => f !== null).map(favoriteKey))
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

onMounted(async () => {
  // Drop anything a previous page load left running before restoring —
  // see reset_streams in commands.rs.
  await invoke("reset_streams").catch((e) => console.error("reset_streams failed", e));
  restore();
});

// Adding, removing or reordering tiles reflows the CSS grid, which can move
// a GPU tile without resizing it — the one case its own ResizeObserver (see
// GpuTile.vue) won't catch. Re-sync after the DOM has actually reflowed.
watch(
  () => tiles.map((t) => `${t.id}:${t.renderer}`).join(),
  async () => {
    await nextTick();
    syncAllBounds();
  }
);
</script>

<template>
  <main class="app">
    <AddStreamBar
      :favorites-open="favoritesOpen"
      @add="addStream"
      @toggle-favorites="favoritesOpen = !favoritesOpen"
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
        :is-favorite="favs.isFavorite"
        @toggle-favorite="toggleFavorite"
        @remove="removeStream"
        @reload="reload"
        @focus="focus"
        @toggle-mute="toggleMute"
        @resize="resizeTile"
        @frame-consumed="frameConsumed"
        @register-frame-handler="setFrameHandler"
        @drag-reorder="reorder"
        @gpu-register="registerGpuElement"
        @gpu-unregister="unregisterGpuElement"
        @gpu-resize="syncBounds"
      />
    </div>
  </main>
</template>

<style>
:root {
  color-scheme: dark;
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
