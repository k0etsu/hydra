<script setup lang="ts">
import { nextTick, onMounted, watch } from "vue";
import { invoke } from "./bridge";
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
// useGpuTiles subscribes to window position/size changes itself (see
// onWindowChange in bridge.ts/useGpuTiles.ts) — there's no Tauri
// getCurrentWindow() to do that through anymore now that the main window is
// a manually-hosted WebView2 (see host.rs), so the host pushes changes
// directly instead of the frontend polling an app-window API for them.
const gpu = useGpuTiles();

function handleAdd(platform: Platform, channel: string, useGpu: boolean) {
  if (useGpu) gpu.addStream(platform, channel);
  else addStream(platform, channel);
}

// gpu_video.rs milestone 1 (option-b-gpu-video-visual branch) — manual
// trigger only, not part of the real tile grid yet. Plays a fixed test
// channel as a GPU-rendered DirectComposition visual, at a fixed rect, to
// prove the OpenGL/NV_DX_interop2/composition-swapchain mechanism before
// wiring it to a real tile's DOM position.
function launchGpuVideoTest() {
  invoke("spawn_gpu_video_test", { platform: "twitch", channel: "lofigirl" }).catch((e) =>
    console.error("spawn_gpu_video_test failed", e)
  );
}

onMounted(() => {
  restore();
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
</script>

<template>
  <main class="app">
    <AddStreamBar @add="handleAdd" />
    <button class="poc-button" @click="launchGpuVideoTest">GPU Video Test (DirectComposition)</button>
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

.poc-button {
  margin: 4px 8px;
  padding: 4px 10px;
  align-self: flex-start;
  background: #333;
  color: #ccc;
  border: 1px dashed #666;
  border-radius: 4px;
  cursor: pointer;
  font-size: 0.8em;
}
</style>
