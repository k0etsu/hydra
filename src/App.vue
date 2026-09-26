<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import TileGrid from "./components/TileGrid.vue";
import AddStreamBar from "./components/AddStreamBar.vue";
import GpuTile from "./components/GpuTile.vue";
import { useTiles } from "./useTiles";
import { useGpuTiles } from "./useGpuTiles";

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

// Option A prototype — see useGpuTiles.ts. Kept in its own section rather
// than mixed into the main grid while this is being proven out.
const gpu = useGpuTiles();
const gpuChannelInput = ref("");
let unlistenMove: (() => void) | undefined;
let unlistenResize: (() => void) | undefined;

function addGpuStream() {
  const name = gpuChannelInput.value.trim();
  if (!name) return;
  gpu.addStream("twitch", name);
  gpuChannelInput.value = "";
}

onMounted(async () => {
  restore();
  // Keeps every GPU overlay window (see useGpuTiles.ts / mpv_gpu.rs)
  // positioned over its DOM placeholder as the main window moves/resizes.
  const appWindow = getCurrentWindow();
  unlistenMove = await appWindow.onMoved(() => gpu.syncAllBounds());
  unlistenResize = await appWindow.onResized(() => gpu.syncAllBounds());
});

onBeforeUnmount(() => {
  unlistenMove?.();
  unlistenResize?.();
});
</script>

<template>
  <main class="app">
    <AddStreamBar @add="addStream" />
    <div class="grid-area">
      <div v-if="tiles.length === 0" class="empty-hint">
        Add a Twitch channel above to start watching.
      </div>
      <TileGrid
        v-else
        :tiles="tiles"
        @remove="removeStream"
        @reload="reload"
        @focus="focus"
        @toggle-mute="toggleMute"
        @resize="resizeTile"
        @frame-consumed="frameConsumed"
        @register-frame-handler="setFrameHandler"
        @drag-reorder="reorder"
      />
    </div>

    <!-- Option A prototype section — see useGpuTiles.ts / mpv_gpu.rs -->
    <div class="gpu-section">
      <form class="gpu-add-bar" @submit.prevent="addGpuStream">
        <span class="gpu-label">GPU test (Option A):</span>
        <input v-model="gpuChannelInput" placeholder="twitch channel" />
        <button type="submit">Add</button>
      </form>
      <div v-if="gpu.tiles.length > 0" class="gpu-grid">
        <GpuTile
          v-for="tile in gpu.tiles"
          :key="tile.id"
          :tile="tile"
          @remove="gpu.removeStream"
          @toggle-mute="gpu.toggleMute"
          @register="gpu.registerElement"
          @unregister="gpu.unregisterElement"
          @resize="gpu.syncBounds"
        />
      </div>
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

.gpu-section {
  border-top: 1px solid #333;
  flex-shrink: 0;
}

.gpu-add-bar {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px;
  background: #1a1a1a;
}

.gpu-label {
  color: #aaa;
  font-size: 0.85em;
}

.gpu-add-bar input {
  flex: 1;
  padding: 4px 8px;
  border-radius: 4px;
  border: 1px solid #444;
  background: #222;
  color: #eee;
}

.gpu-add-bar button {
  padding: 4px 12px;
  border-radius: 4px;
  border: none;
  background: #6a5cff;
  color: #fff;
  cursor: pointer;
}

.gpu-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: 4px;
  padding: 4px;
  height: 240px;
}
</style>
