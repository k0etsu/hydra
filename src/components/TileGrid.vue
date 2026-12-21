<script setup lang="ts">
import { computed, ref } from "vue";
import Tile from "./Tile.vue";
import GpuTile from "./GpuTile.vue";
import type { TileState } from "../types";
import type { FramePayload } from "../useTiles";

// One ordered list for both renderers, so drag-reorder works across them.
// A tile shows as GpuTile until add_stream reports it fell back to SW.
const props = defineProps<{
  tiles: TileState[];
  isFavorite: (tile: TileState) => boolean | null;
  selectedId: string | null;
  // When set, only this tile shows, filling the grid (F in App.vue).
  fullscreenId: string | null;
  // Show each tile's renderer and decoder (sidebar checkbox).
  debug: boolean;
}>();
const emit = defineEmits<{
  remove: [id: string];
  reload: [id: string];
  focus: [id: string];
  toggleMute: [id: string];
  togglePause: [id: string];
  seekTo: [id: string, seconds: number];
  toggleFavorite: [id: string];
  volume: [id: string, level: number];
  resize: [id: string, width: number, height: number];
  frameConsumed: [id: string];
  registerFrameHandler: [id: string, cb: (frame: FramePayload) => void];
  dragReorder: [fromId: string, toId: string];
  gpuRegister: [id: string, el: HTMLElement];
  gpuUnregister: [id: string];
  gpuResize: [id: string];
}>();

// Drag-to-reorder with plain pointer events. HTML5 drag-and-drop doesn't
// work here: it runs through OLE, and a composition-hosted WebView2 only
// gets drag events if the host window forwards them (it doesn't), so every
// drag was cancelled right after dragstart. Press on a tile, move past a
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

// Near-square auto layout, same default behavior as Holodex multiview.
const visibleCount = computed(() => (props.fullscreenId ? 1 : props.tiles.length));
const cols = computed(() => Math.max(1, Math.ceil(Math.sqrt(visibleCount.value))));
const rows = computed(() => Math.max(1, Math.ceil(visibleCount.value / cols.value)));
</script>

<template>
  <div
    ref="gridRef"
    class="tile-grid"
    :class="{ dragging: dragId, fullscreen: fullscreenId }"
    @pointerdown="onPointerDown"
    @pointermove="onPointerMove"
    @pointerup.capture="onPointerUpCapture"
    @pointerup="onPointerUp"
    @pointercancel="onPointerUp"
    @click.capture="onClickCapture"
    :style="{
      gridTemplateColumns: `repeat(${cols}, 1fr)`,
      gridTemplateRows: `repeat(${rows}, 1fr)`,
    }"
  >
    <template v-for="tile in tiles" :key="tile.id">
      <Tile
        v-if="tile.renderer === 'sw'"
        :tile="tile"
        :favorite="isFavorite(tile)"
        :data-tile-id="tile.id"
        :class="{
          'drag-source': dragId === tile.id,
          'drop-target': dropTargetId === tile.id,
          'fs-main': fullscreenId === tile.id,
          'fs-hidden': fullscreenId !== null && fullscreenId !== tile.id,
        }"
        :selected="selectedId === tile.id"
        :debug="debug"
        @remove="(id) => emit('remove', id)"
        @reload="(id) => emit('reload', id)"
        @focus="(id) => emit('focus', id)"
        @toggle-mute="(id) => emit('toggleMute', id)"
        @toggle-pause="(id) => emit('togglePause', id)"
        @seek-to="(id, seconds) => emit('seekTo', id, seconds)"
        @toggle-favorite="(id) => emit('toggleFavorite', id)"
        @volume="(id, level) => emit('volume', id, level)"
        @resize="(id, w, h) => emit('resize', id, w, h)"
        @frame-consumed="(id) => emit('frameConsumed', id)"
        @register-frame-handler="(id, cb) => emit('registerFrameHandler', id, cb)"
      />
      <GpuTile
        v-else
        :tile="tile"
        :favorite="isFavorite(tile)"
        :data-tile-id="tile.id"
        :class="{
          'drag-source': dragId === tile.id,
          'drop-target': dropTargetId === tile.id,
          'fs-main': fullscreenId === tile.id,
          'fs-hidden': fullscreenId !== null && fullscreenId !== tile.id,
        }"
        :selected="selectedId === tile.id"
        :debug="debug"
        @remove="(id) => emit('remove', id)"
        @reload="(id) => emit('reload', id)"
        @focus="(id) => emit('focus', id)"
        @toggle-mute="(id) => emit('toggleMute', id)"
        @toggle-pause="(id) => emit('togglePause', id)"
        @seek-to="(id, seconds) => emit('seekTo', id, seconds)"
        @toggle-favorite="(id) => emit('toggleFavorite', id)"
        @volume="(id, level) => emit('volume', id, level)"
        @register="(id, el) => emit('gpuRegister', id, el)"
        @unregister="(id) => emit('gpuUnregister', id)"
        @resize="(id) => emit('gpuResize', id)"
      />
    </template>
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

/* Outlines are drawn by the page, which sits above GPU video, so they show
   on both tile types. */
.drag-source {
  outline: 2px solid #6a5cff;
  outline-offset: -2px;
}

.drop-target {
  outline: 2px solid #fff;
  outline-offset: -2px;
}

/* White wash over the whole drop-target tile, above its video, status
   overlay and control bar (both tile roots are position: relative). */
.drop-target::after {
  content: "";
  position: absolute;
  inset: 0;
  background: rgba(255, 255, 255, 0.2);
  pointer-events: none;
}
</style>
