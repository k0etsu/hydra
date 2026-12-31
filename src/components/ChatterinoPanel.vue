<script setup lang="ts">
import { onMounted, onUnmounted, ref, watch } from "vue";
import { onWindowChange } from "../bridge";
import { tell } from "../log";

// The chat panel at the right of the window (T, useChatterino.ts). Below its
// header the page is see-through, and Chatterino's split sits there, in a
// window of its own (chatterino.rs). Its left edge can be dragged to make it
// wider or narrower.
const props = defineProps<{
  // Whose chat it is, or null before a Twitch tile has been selected.
  label: string | null;
  // Shown where the chat goes, while it isn't there.
  message: string | null;
  // Shown under the header until clicked.
  notice: string | null;
  // Over the page's dialogs, Chatterino's window would take their clicks.
  hidden: boolean;
  width: number;
}>();
const emit = defineEmits<{ resize: [width: number]; close: []; dismiss: [] }>();

const MIN_WIDTH = 260;
// Of the window's width.
const MAX_SHARE = 0.6;

const hole = ref<HTMLElement>();

function sendPlace() {
  const rect = hole.value?.getBoundingClientRect();
  if (!rect || props.hidden || rect.width < 1 || rect.height < 1) {
    void tell("place_chatterino_panel", { place: null });
    return;
  }
  const scale = window.devicePixelRatio;
  const x = Math.round(rect.left * scale);
  const y = Math.round(rect.top * scale);
  const place = { x, y, width: Math.round(rect.right * scale) - x, height: Math.round(rect.bottom * scale) - y };
  void tell("place_chatterino_panel", { place });
}

const observer = new ResizeObserver(sendPlace);
onMounted(() => observer.observe(hole.value!));
// Stopped once it's closed, or the closed panel would hide the next one.
const stopWindowChange = onWindowChange(sendPlace);
watch(() => props.hidden, sendPlace);
onUnmounted(() => {
  stopWindowChange();
  observer.disconnect();
  void tell("place_chatterino_panel", { place: null });
});

// The width while its edge is dragged: saved only once it's let go.
const dragWidth = ref<number | null>(null);
let start: { x: number; width: number } | null = null;

// On the whole window: the pointer soon leaves the edge.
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
    <div class="side">
      <header>
        <span class="label">{{ label ? `Chat · ${label}` : "Chat" }}</span>
        <button title="Close the chat (T)" @click="emit('close')">✕</button>
      </header>
      <button v-if="notice" class="notice" title="Click to dismiss" @click="emit('dismiss')">{{ notice }}</button>
      <div ref="hole" class="hole" :class="{ empty: message }">
        <p v-if="message" class="message">{{ message }}</p>
      </div>
    </div>
  </aside>
</template>

<style scoped>
.chat {
  flex: none;
  display: flex;
  max-width: 60vw;
}

.edge {
  flex: none;
  width: 5px;
  background: #333;
  cursor: ew-resize;
}

.side {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-width: 0;
}

header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 8px 6px 12px;
  font-size: 0.85em;
  font-weight: 600;
  background: #18181b;
  border-bottom: 1px solid #333;
}

.notice {
  flex: none;
  border-radius: 0;
  padding: 6px 12px;
  text-align: left;
  font-size: 0.8em;
  background: #3b2f12;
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

/* See-through: Chatterino's window is under the page here. */
.hole {
  flex: 1;
  min-height: 0;
}

.hole.empty {
  background: #18181b;
}

.message {
  margin: 0;
  padding: 12px;
  color: #888;
  font-size: 0.9em;
}
</style>
