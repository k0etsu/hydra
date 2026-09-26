<script setup lang="ts">
import { onMounted } from "vue";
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
  restore,
} = useTiles();

onMounted(() => {
  restore();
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
