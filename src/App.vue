<script setup lang="ts">
import { nextTick, onMounted, watch } from "vue";
import { invoke } from "./bridge";
import TileGrid from "./components/TileGrid.vue";
import AddStreamBar from "./components/AddStreamBar.vue";
import { useTiles } from "./useTiles";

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
    <AddStreamBar @add="addStream" />
    <div class="grid-area">
      <div v-if="tiles.length === 0" class="empty-hint">
        Add a Twitch name, @YouTube handle, or link above to start watching.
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
