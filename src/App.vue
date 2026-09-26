<script setup lang="ts">
import { nextTick, onMounted, onBeforeUnmount, watch } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import TileGrid from "./components/TileGrid.vue";
import AddStreamBar from "./components/AddStreamBar.vue";
import { useTiles } from "./useTiles";
import { useGpuTiles } from "./useGpuTiles";
import type { Platform } from "./types";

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
  restore,
} = useTiles();

// Option A — see useGpuTiles.ts / mpv_gpu.rs. GPU tiles share the same
// TileGrid as the default SW-render tiles (see TileGrid.vue) but are driven
// by a separate composable, since the two rendering paths (canvas paint vs.
// native overlay window) have very different plumbing under the hood.
// Not yet persisted across restarts like the SW tiles are (restore() only
// covers useTiles' own store) — a follow-up once this has had more mileage.
const gpu = useGpuTiles();
let unlistenMove: (() => void) | undefined;
let unlistenResize: (() => void) | undefined;

function handleAdd(platform: Platform, channel: string, useGpu: boolean) {
  if (useGpu) gpu.addStream(platform, channel);
  else addStream(platform, channel);
}

onMounted(async () => {
  restore();
  // Keeps every GPU overlay window positioned over its DOM placeholder as
  // the main window moves/resizes.
  const appWindow = getCurrentWindow();
  unlistenMove = await appWindow.onMoved(() => gpu.syncAllBounds());
  unlistenResize = await appWindow.onResized(() => gpu.syncAllBounds());
});

// Adding/removing *any* tile (SW or GPU) reflows the shared CSS grid, which
// can shift a GPU tile's on-screen position without changing its size — the
// one case its own ResizeObserver (see GpuTile.vue) won't catch. Re-sync
// after the DOM has actually reflowed to the new tile count.
watch(
  () => tiles.length + gpu.tiles.length,
  async () => {
    await nextTick();
    gpu.syncAllBounds();
  }
);

onBeforeUnmount(() => {
  unlistenMove?.();
  unlistenResize?.();
});
</script>

<template>
  <main class="app">
    <AddStreamBar @add="handleAdd" />
    <div class="grid-area">
      <div v-if="tiles.length === 0 && gpu.tiles.length === 0" class="empty-hint">
        Add a Twitch channel above to start watching.
      </div>
      <TileGrid
        v-else
        :tiles="tiles"
        :gpu-tiles="gpu.tiles"
        @remove="removeStream"
        @reload="reload"
        @focus="focus"
        @toggle-mute="toggleMute"
        @resize="resizeTile"
        @frame-consumed="frameConsumed"
        @register-frame-handler="setFrameHandler"
        @drag-reorder="reorder"
        @gpu-remove="gpu.removeStream"
        @gpu-toggle-mute="gpu.toggleMute"
        @gpu-register="gpu.registerElement"
        @gpu-unregister="gpu.unregisterElement"
        @gpu-resize="gpu.syncBounds"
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
  background: #111;
  color: #eee;
  font-family: system-ui, sans-serif;
}

.app {
  display: flex;
  flex-direction: column;
  height: 100vh;
}

.grid-area {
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
