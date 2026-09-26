<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from "vue";
import type { TileState } from "../types";

const props = defineProps<{ tile: TileState }>();
const emit = defineEmits<{
  remove: [id: string];
  toggleMute: [id: string];
  register: [id: string, el: HTMLElement];
  unregister: [id: string];
  resize: [id: string];
}>();

// The overlay window (see overlay.rs) is a real opaque top-level Win32
// window, positioned to track videoAreaRef's on-screen rect. It always
// paints on top of the DOM in that rect — WM_NCHITTEST click-through only
// redirects *input*, not painting — so any control we want the user to see
// must live outside that rect entirely, not "overlaid" on top of the video.
// Hence the control bar is a normal flex sibling below the video area,
// never covered by the native window, rather than absolutely positioned
// over it.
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
  <div class="gpu-tile">
    <!--
      Intentionally blank: the actual video is drawn by a native overlay
      window kept positioned exactly over this element's on-screen rect —
      not by anything in the DOM. This div only exists to occupy layout
      space and report where that rect is.
    -->
    <div ref="videoAreaRef" class="gpu-video-area">
      <div v-if="tile.status !== 'playing'" class="gpu-tile-overlay">
        <span v-if="tile.status === 'loading'">Loading {{ tile.channel }}… (GPU)</span>
        <span v-else-if="tile.status === 'error'">{{ tile.errorMessage ?? "Error" }}</span>
      </div>
    </div>
    <div class="gpu-tile-bar">
      <span class="gpu-tile-label">{{ tile.channel }} (GPU)</span>
      <button title="Mute/unmute" @click="emit('toggleMute', tile.id)">
        {{ tile.muted ? "🔇" : "🔊" }}
      </button>
      <button title="Remove tile" @click="emit('remove', tile.id)">✕</button>
    </div>
  </div>
</template>

<style scoped>
.gpu-tile {
  display: flex;
  flex-direction: column;
  background: transparent;
  border: 2px dashed #6a5cff;
  border-radius: 4px;
  overflow: hidden;
  min-width: 0;
  min-height: 0;
}

.gpu-video-area {
  position: relative;
  flex: 1;
  min-height: 0;
}

.gpu-tile-overlay {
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

.gpu-tile-bar {
  flex: 0 0 auto;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 3px 6px;
  background: #1a1a1a;
}

.gpu-tile-label {
  flex: 1;
  color: #fff;
  font-size: 0.8em;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.gpu-tile-bar button {
  background: rgba(255, 255, 255, 0.1);
  border: none;
  color: #fff;
  border-radius: 3px;
  padding: 2px 6px;
  cursor: pointer;
  font-size: 0.85em;
}
</style>
