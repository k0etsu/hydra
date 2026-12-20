<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from "vue";
import { tileLabel, type TileState } from "../types";

// favorite: null while the tile's channel isn't known yet (a YouTube video
// link, until mpv reports its channel) — see favoriteFor in useFavorites.ts.
const props = defineProps<{ tile: TileState; favorite: boolean | null }>();
const emit = defineEmits<{
  remove: [id: string];
  reload: [id: string];
  focus: [id: string];
  toggleMute: [id: string];
  toggleFavorite: [id: string];
  register: [id: string, el: HTMLElement];
  unregister: [id: string];
  resize: [id: string];
}>();

// The video is a DirectComposition visual (see gpu_video.rs) placed under
// videoAreaRef's rect, *below* the webview's own visual. The page is
// transparent there (WebView2's background is transparent — see host.rs —
// and nothing in this tile paints an opaque background), so the video shows
// through and the status overlay and control bar draw on top of it, same
// layout as Tile.vue.
const videoAreaRef = ref<HTMLElement | null>(null);
let resizeObserver: ResizeObserver | null = null;

onMounted(() => {
  if (!videoAreaRef.value) return;
  emit("register", props.tile.id, videoAreaRef.value);
  resizeObserver = new ResizeObserver(() => emit("resize", props.tile.id));
  resizeObserver.observe(videoAreaRef.value);
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  emit("unregister", props.tile.id);
});

</script>

<template>
  <div
    class="gpu-tile"
    :class="{ focused: !tile.muted }"
    @click="emit('focus', tile.id)"
  >
    <!-- Transparent placeholder: reports the rect the video visual fills. -->
    <div ref="videoAreaRef" class="gpu-video-area"></div>

    <div v-if="tile.status !== 'playing'" class="tile-overlay">
      <span v-if="tile.status === 'loading'">Loading {{ tileLabel(tile) }}…</span>
      <span v-else-if="tile.status === 'reconnecting'">Reconnecting…</span>
      <span v-else-if="tile.status === 'offline'">{{ tile.errorMessage }} · checking every minute</span>
      <span v-else-if="tile.status === 'error'">{{ tile.errorMessage ?? "Error" }}</span>
    </div>

    <div class="tile-bar" @click.stop>
      <span class="tile-label">
        <span class="tile-name">{{ tileLabel(tile) }}</span>
        <span v-if="tile.title" class="tile-title" :title="tile.title">{{ tile.title }}</span>
      </span>
      <button
        class="favorite"
        :class="{ on: favorite }"
        :disabled="favorite === null"
        :title="favorite === null ? 'Channel not known yet' : favorite ? 'Remove from favorites' : 'Add to favorites'"
        @click="emit('toggleFavorite', tile.id)"
      >
        {{ favorite ? "♥" : "♡" }}
      </button>
      <button title="Mute/unmute" @click="emit('toggleMute', tile.id)">
        {{ tile.muted ? "🔇" : "🔊" }}
      </button>
      <button title="Reload stream" @click="emit('reload', tile.id)">⟳</button>
      <button title="Remove tile" @click="emit('remove', tile.id)">✕</button>
    </div>
  </div>
</template>

<style scoped>
/* Mirrors Tile.vue, except nothing under the video area may be opaque. */
.gpu-tile {
  position: relative;
  border: 2px solid transparent;
  border-radius: 4px;
  overflow: hidden;
  min-width: 0;
  min-height: 0;
}

.gpu-tile.focused {
  border-color: #6a5cff;
}

.gpu-video-area {
  width: 100%;
  height: 100%;
}

.tile-overlay {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  color: #eee;
  background: rgba(0, 0, 0, 0.55);
  font-size: 0.9em;
  pointer-events: none;
}

.tile-bar {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 6px;
  background: linear-gradient(transparent, rgba(0, 0, 0, 0.7));
  opacity: 0;
  transition: opacity 0.15s;
}

.gpu-tile:hover .tile-bar {
  opacity: 1;
}

.tile-label {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  color: #fff;
  font-size: 0.8em;
}

.tile-name,
.tile-title {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tile-title {
  font-size: 0.85em;
  opacity: 0.75;
}

.tile-bar button {
  background: rgba(255, 255, 255, 0.1);
  border: none;
  color: #fff;
  border-radius: 3px;
  padding: 2px 6px;
  cursor: pointer;
  font-size: 0.85em;
}

.tile-bar button.favorite.on {
  color: #ff4d6d;
}

.tile-bar button:disabled {
  opacity: 0.4;
  cursor: default;
}

.tile-bar button:hover {
  background: rgba(255, 255, 255, 0.25);
}
</style>
