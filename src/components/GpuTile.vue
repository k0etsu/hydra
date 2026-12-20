<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from "vue";
import type { TileState } from "../types";

const props = defineProps<{ tile: TileState }>();
const emit = defineEmits<{
  remove: [id: string];
  reload: [id: string];
  focus: [id: string];
  toggleMute: [id: string];
  dragReorder: [fromId: string, toId: string];
  register: [id: string, el: HTMLElement];
  unregister: [id: string];
  resize: [id: string];
}>();

// The video is a DirectComposition visual (see gpu_video.rs) placed over
// videoAreaRef's rect, inserted *above* the webview's own visual — so it
// paints over any DOM content in that rect. Any control the user needs to
// see must live outside the rect, not overlaid on it: hence the control bar
// is a normal flex sibling below the video area. Input isn't affected —
// the visual isn't hit-tested, clicks still reach the DOM underneath.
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

function onDragStart(e: DragEvent) {
  e.dataTransfer?.setData("text/tile-id", props.tile.id);
  e.dataTransfer!.effectAllowed = "move";
}

function onDrop(e: DragEvent) {
  e.preventDefault();
  const fromId = e.dataTransfer?.getData("text/tile-id");
  if (fromId && fromId !== props.tile.id) emit("dragReorder", fromId, props.tile.id);
}
</script>

<template>
  <div
    class="gpu-tile"
    :class="{ focused: !tile.muted }"
    draggable="true"
    @dragstart="onDragStart"
    @dragover.prevent
    @drop="onDrop"
    @click="emit('focus', tile.id)"
  >
    <!--
      Intentionally blank: the actual video is a composition visual kept
      positioned exactly over this element's rect — not anything in the
      DOM. This div only exists to occupy layout space and report where
      that rect is.
    -->
    <div ref="videoAreaRef" class="gpu-video-area">
      <div v-if="tile.status !== 'playing'" class="gpu-tile-overlay">
        <span v-if="tile.status === 'loading'">Loading {{ tile.channel }}…</span>
        <span v-else-if="tile.status === 'reconnecting'">Reconnecting…</span>
        <span v-else-if="tile.status === 'error'">{{ tile.errorMessage ?? "Error" }}</span>
      </div>
    </div>
    <div class="gpu-tile-bar" @click.stop>
      <span class="gpu-tile-label">{{ tile.channel }}</span>
      <button title="Mute/unmute" @click="emit('toggleMute', tile.id)">
        {{ tile.muted ? "🔇" : "🔊" }}
      </button>
      <button title="Reload stream" @click="emit('reload', tile.id)">⟳</button>
      <button title="Remove tile" @click="emit('remove', tile.id)">✕</button>
    </div>
  </div>
</template>

<style scoped>
.gpu-tile {
  display: flex;
  flex-direction: column;
  background: #000;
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
