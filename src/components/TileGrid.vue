<script setup lang="ts">
import { computed, ref } from "vue";
import Tile from "./Tile.vue";
import { gridColumns } from "../grid";
import type { TileState } from "../types";

const props = defineProps<{
  tiles: TileState[];
  isFavorite: (tile: TileState) => boolean | null;
  selectedId: string | null;
  // When set, only this tile shows, filling the grid (F or D in App.vue).
  fullscreenId: string | null;
  // The first tile big, the others in a strip along the bottom (S).
  spotlight: boolean;
  // Show how each tile is played (Settings).
  debug: boolean;
  // A link from another app is being dragged over this tile.
  linkOverId: string | null;
}>();
const emit = defineEmits<{
  remove: [id: string];
  reload: [id: string];
  focus: [id: string];
  toggleMute: [id: string];
  play: [id: string];
  seekTo: [id: string, seconds: number];
  toggleFavorite: [id: string];
  volume: [id: string, level: number];
  dragReorder: [fromId: string, toId: string];
}>();

// Drag-to-reorder with plain pointer events (HTML5 drag-and-drop is for
// links dragged in from other apps, App.vue). Press on a tile, move past a
// small threshold, release over another tile.
const DRAG_THRESHOLD_PX = 6;
const gridRef = ref<HTMLElement | null>(null);
const dragId = ref<string | null>(null);
const dropTargetId = ref<string | null>(null);
let pressed: { id: string; x: number; y: number; pointerId: number } | null = null;

function tileIdAt(x: number, y: number): string | null {
  const el = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-tile-id]");
  return el?.dataset.tileId ?? null;
}

function onPointerDown(e: PointerEvent) {
  if (e.button !== 0 || (e.target as HTMLElement).closest("button, [data-no-drag]")) return;
  const id = (e.target as HTMLElement).closest<HTMLElement>("[data-tile-id]")?.dataset.tileId;
  if (id) pressed = { id, x: e.clientX, y: e.clientY, pointerId: e.pointerId };
}

function onPointerMove(e: PointerEvent) {
  if (!pressed) return;
  if (!dragId.value) {
    if (Math.hypot(e.clientX - pressed.x, e.clientY - pressed.y) < DRAG_THRESHOLD_PX) return;
    dragId.value = pressed.id;
    gridRef.value?.setPointerCapture(pressed.pointerId);
  }
  const over = tileIdAt(e.clientX, e.clientY);
  dropTargetId.value = over && over !== dragId.value ? over : null;
}

function onPointerUp() {
  if (dragId.value && dropTargetId.value) emit("dragReorder", dragId.value, dropTargetId.value);
  pressed = null;
  dragId.value = null;
  dropTargetId.value = null;
}

// A drag ends with a click on whatever is under the pointer; don't let it
// count as click-to-focus.
function onClickCapture(e: MouseEvent) {
  if (justDragged) {
    e.stopPropagation();
    justDragged = false;
  }
}
let justDragged = false;
function onPointerUpCapture() {
  justDragged = dragId.value !== null;
  // The click (if any) is dispatched right after pointerup; don't let the
  // flag outlive it and eat a later, real click.
  setTimeout(() => (justDragged = false));
}

const visibleCount = computed(() => (props.fullscreenId ? 1 : props.tiles.length));
const cols = computed(() => gridColumns(visibleCount.value));
const rows = computed(() => Math.max(1, Math.ceil(visibleCount.value / cols.value)));
const spotlit = computed(() => props.spotlight && visibleCount.value > 1);
const layout = computed(() =>
  spotlit.value
    ? { gridTemplateColumns: `repeat(${visibleCount.value - 1}, 1fr)`, gridTemplateRows: "4fr 1fr" }
    : { gridTemplateColumns: `repeat(${cols.value}, 1fr)`, gridTemplateRows: `repeat(${rows.value}, 1fr)` }
);
</script>

<template>
  <div
    ref="gridRef"
    class="tile-grid"
    :class="{ dragging: dragId, fullscreen: fullscreenId, spotlight: spotlit }"
    @pointerdown="onPointerDown"
    @pointermove="onPointerMove"
    @pointerup.capture="onPointerUpCapture"
    @pointerup="onPointerUp"
    @pointercancel="onPointerUp"
    @click.capture="onClickCapture"
    :style="layout"
  >
    <Tile
      v-for="tile in tiles"
      :key="tile.id"
      :tile="tile"
      :favorite="isFavorite(tile)"
      :data-tile-id="tile.id"
      :class="{
        'drag-source': dragId === tile.id,
        'drop-target': dropTargetId === tile.id || linkOverId === tile.id,
        'fs-main': fullscreenId === tile.id,
        'fs-hidden': fullscreenId !== null && fullscreenId !== tile.id,
      }"
      :selected="selectedId === tile.id"
      :debug="debug"
      @remove="(id) => emit('remove', id)"
      @reload="(id) => emit('reload', id)"
      @focus="(id) => emit('focus', id)"
      @toggle-mute="(id) => emit('toggleMute', id)"
      @play="(id) => emit('play', id)"
      @seek-to="(id, seconds) => emit('seekTo', id, seconds)"
      @toggle-favorite="(id) => emit('toggleFavorite', id)"
      @volume="(id, level) => emit('volume', id, level)"
    />
  </div>
</template>

<style scoped>
.tile-grid {
  display: grid;
  gap: 4px;
  width: 100%;
  height: 100%;
  padding: 4px;
  box-sizing: border-box;
}

.tile-grid.fullscreen {
  gap: 0;
  padding: 0;
}

.tile-grid.spotlight > :first-child {
  grid-column: 1 / -1;
}

.fs-hidden {
  display: none;
}

/* Edge to edge: no selection border or rounded corners. */
.tile-grid.fullscreen > .fs-main {
  border-color: transparent !important;
  border-radius: 0;
}

.tile-grid.dragging {
  cursor: grabbing;
  user-select: none;
}

.drag-source {
  outline: 2px solid #6a5cff;
  outline-offset: -2px;
}

.drop-target {
  outline: 2px solid #fff;
  outline-offset: -2px;
}

/* White wash over the whole drop-target tile, above its video, status
   overlay and control bar. */
.drop-target::after {
  content: "";
  position: absolute;
  inset: 0;
  background: rgba(255, 255, 255, 0.2);
  pointer-events: none;
}
</style>
