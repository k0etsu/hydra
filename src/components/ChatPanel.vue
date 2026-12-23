<script setup lang="ts">
import { ref } from "vue";

// The chat panel at the right of the window (T, useChat.ts). Its left edge
// can be dragged to make it wider or narrower.
const props = defineProps<{
  // The chat page, or null when there's none to show.
  url: string | null;
  // Away for a moment, to free its memory (useChat.ts).
  restarting: boolean;
  // Whose chat it is, or null when no tile has been selected.
  label: string | null;
  width: number;
}>();
const emit = defineEmits<{ resize: [width: number]; close: [] }>();

const MIN_WIDTH = 260;
// Of the window's width.
const MAX_SHARE = 0.6;

// The width while its edge is dragged: saved only once it's let go.
const dragWidth = ref<number | null>(null);
let start: { x: number; width: number } | null = null;

// On the whole window: the pointer soon leaves the edge, often over the chat.
function onPointerDown(e: PointerEvent) {
  start = { x: e.clientX, width: props.width };
  addEventListener("pointermove", onPointerMove);
  addEventListener("pointerup", onPointerUp);
  addEventListener("pointercancel", onPointerUp);
}

function onPointerMove(e: PointerEvent) {
  if (!start) return;
  const width = start.width + start.x - e.clientX;
  dragWidth.value = Math.round(Math.min(Math.max(width, MIN_WIDTH), innerWidth * MAX_SHARE));
}

function onPointerUp() {
  removeEventListener("pointermove", onPointerMove);
  removeEventListener("pointerup", onPointerUp);
  removeEventListener("pointercancel", onPointerUp);
  if (dragWidth.value !== null) emit("resize", dragWidth.value);
  start = null;
  dragWidth.value = null;
}
</script>

<template>
  <aside class="chat" :style="{ width: `${dragWidth ?? width}px` }">
    <div class="edge" title="Drag to resize" @pointerdown.prevent="onPointerDown"></div>
    <header>
      <span class="label">{{ label ? `Chat · ${label}` : "Chat" }}</span>
      <button title="Close the chat (T)" @click="emit('close')">✕</button>
    </header>
    <!-- The chat would otherwise take the pointer from a drag over it. -->
    <iframe v-if="url" :src="url" :class="{ resizing: dragWidth !== null }"></iframe>
    <p v-else class="empty">
      {{
        restarting
          ? "Starting the chat over, as it was taking a lot of memory…"
          : label
            ? "This tile has no live chat. Twitch channels and YouTube live streams do."
            : "Select a tile to see its chat."
      }}
    </p>
  </aside>
</template>

<style scoped>
.chat {
  position: relative;
  flex: none;
  display: flex;
  flex-direction: column;
  max-width: 60vw;
  background: #18181b;
  border-left: 1px solid #333;
}

.edge {
  position: absolute;
  top: 0;
  bottom: 0;
  left: -3px;
  width: 6px;
  cursor: ew-resize;
  z-index: 1;
}

header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 8px 6px 12px;
  font-size: 0.85em;
  font-weight: 600;
  border-bottom: 1px solid #333;
}

.label {
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

button {
  background: rgba(255, 255, 255, 0.1);
  border: none;
  color: #fff;
  border-radius: 3px;
  padding: 2px 6px;
  cursor: pointer;
}

button:hover {
  background: rgba(255, 255, 255, 0.25);
}

iframe {
  flex: 1;
  width: 100%;
  border: 0;
}

iframe.resizing {
  pointer-events: none;
}

.empty {
  padding: 12px;
  color: #888;
  font-size: 0.9em;
}
</style>
