<script setup lang="ts">
import { computed, ref } from "vue";
import { formatTime, isVod, type TileState } from "../types";

// A video's position along the tile's bottom edge. Always visible, which also
// tells videos from live streams at a glance. Pointing at it turns it into a
// seek bar: click, or drag and let go. While paused, a badge shows the length
// (the hover bar has it too, so the badge gives way to that).
const props = defineProps<{ tile: TileState }>();
const emit = defineEmits<{ seek: [seconds: number] }>();

const barRef = ref<HTMLElement | null>(null);
// Fraction under the pointer, and whether the button is held.
const pointed = ref<number | null>(null);
const dragging = ref(false);

const duration = computed(() => props.tile.duration ?? 0);
const filled = computed(() => {
  if (dragging.value && pointed.value !== null) return pointed.value;
  return Math.min(Math.max((props.tile.position ?? 0) / duration.value, 0), 1);
});

function point(e: PointerEvent) {
  const rect = barRef.value!.getBoundingClientRect();
  pointed.value = Math.min(Math.max((e.clientX - rect.left) / rect.width, 0), 1);
}

function down(e: PointerEvent) {
  if (e.button !== 0) return;
  // As the volume slider (TileControls.vue): no text selection or drag.
  e.preventDefault();
  barRef.value!.setPointerCapture(e.pointerId);
  dragging.value = true;
  point(e);
}

function up(e: PointerEvent) {
  if (!dragging.value) return;
  point(e);
  dragging.value = false;
  emit("seek", pointed.value! * duration.value);
}

function cancel() {
  dragging.value = false;
  pointed.value = null;
}

function leave() {
  if (!dragging.value) pointed.value = null;
}
</script>

<template>
  <template v-if="tile.status === 'playing' && isVod(tile)">
    <span v-if="tile.paused" class="length">{{ formatTime(duration) }}</span>
    <div
      ref="barRef"
      class="timeline"
      :class="{ active: pointed !== null }"
      data-no-drag
      @click.stop
      @pointerdown="down"
      @pointermove="point"
      @pointerup="up"
      @pointercancel="cancel"
      @pointerleave="leave"
    >
      <div class="track"><div class="fill" :style="{ width: `${filled * 100}%` }"></div></div>
      <span v-if="pointed !== null" class="time" :style="{ left: `clamp(28px, ${pointed * 100}%, calc(100% - 28px))` }">
        {{ formatTime(pointed * duration) }}
      </span>
    </div>
  </template>
</template>

<style scoped>
/* Taller than the line it draws, so it's easy to hit. The hover bar leaves
   this much room below its controls on videos. */
.timeline {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  height: 12px;
  cursor: pointer;
  touch-action: none;
}

.track {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  height: 3px;
  background: rgba(255, 255, 255, 0.3);
  transition: height 0.1s;
}

.active .track {
  height: 7px;
}

.fill {
  height: 100%;
  /* The icon's teal, brightened: not the accent purple, which would blend
     into the outline of a selected tile. */
  background: #2ad4b2;
}

.time,
.length {
  position: absolute;
  padding: 1px 6px;
  border-radius: 4px;
  background: rgba(0, 0, 0, 0.8);
  color: #fff;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  pointer-events: none;
}

.time {
  bottom: 14px;
  transform: translateX(-50%);
}

.length {
  right: 6px;
  bottom: 9px;
  /* With the hover bar's fade (Tile.vue). */
  transition: opacity 0.15s steps(5);
}
</style>
