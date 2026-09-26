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

const elRef = ref<HTMLElement | null>(null);
let resizeObserver: ResizeObserver | null = null;

onMounted(() => {
  if (!elRef.value) return;
  emit("register", props.tile.id, elRef.value);
  resizeObserver = new ResizeObserver(() => emit("resize", props.tile.id));
  resizeObserver.observe(elRef.value);
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  emit("unregister", props.tile.id);
});
</script>

<template>
  <!--
    Intentionally blank: the actual video is drawn by a native overlay
    window (see overlay.rs) kept positioned exactly over this element's
    on-screen rect — not by anything in the DOM. This div only exists to
    occupy grid layout space and report where that rect is.
  -->
  <div ref="elRef" class="gpu-tile">
    <div v-if="tile.status !== 'playing'" class="gpu-tile-overlay">
      <span v-if="tile.status === 'loading'">Loading {{ tile.channel }}… (GPU)</span>
      <span v-else-if="tile.status === 'error'">{{ tile.errorMessage ?? "Error" }}</span>
    </div>
    <div class="gpu-tile-bar" @click.stop>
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
  position: relative;
  background: transparent;
  border: 2px dashed #6a5cff;
  border-radius: 4px;
  overflow: hidden;
  min-width: 0;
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
  z-index: 1;
}

.gpu-tile:hover .gpu-tile-bar {
  opacity: 1;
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
