<script setup lang="ts">
import { computed } from "vue";
import Tile from "./Tile.vue";
import GpuTile from "./GpuTile.vue";
import type { TileState } from "../types";
import type { FramePayload } from "../useTiles";

// gpuTiles (see useGpuTiles.ts) share the same grid as the
// default SW-render tiles so total tile count (both kinds combined)
// determines the auto layout, even though the two are driven by separate
// composables under the hood.
const props = defineProps<{ tiles: TileState[]; gpuTiles: TileState[] }>();
const emit = defineEmits<{
  remove: [id: string];
  reload: [id: string];
  focus: [id: string];
  toggleMute: [id: string];
  resize: [id: string, width: number, height: number];
  frameConsumed: [id: string];
  registerFrameHandler: [id: string, cb: (frame: FramePayload) => void];
  dragReorder: [fromId: string, toId: string];
  gpuRemove: [id: string];
  gpuReload: [id: string];
  gpuToggleMute: [id: string];
  gpuRegister: [id: string, el: HTMLElement];
  gpuUnregister: [id: string];
  gpuResize: [id: string];
}>();

// Near-square auto layout, same default behavior as Holodex multiview.
const totalCount = computed(() => props.tiles.length + props.gpuTiles.length);
const cols = computed(() => Math.max(1, Math.ceil(Math.sqrt(totalCount.value))));
const rows = computed(() => Math.max(1, Math.ceil(totalCount.value / cols.value)));
</script>

<template>
  <div
    class="tile-grid"
    :style="{
      gridTemplateColumns: `repeat(${cols}, 1fr)`,
      gridTemplateRows: `repeat(${rows}, 1fr)`,
    }"
  >
    <Tile
      v-for="tile in tiles"
      :key="tile.id"
      :tile="tile"
      @remove="(id) => emit('remove', id)"
      @reload="(id) => emit('reload', id)"
      @focus="(id) => emit('focus', id)"
      @toggle-mute="(id) => emit('toggleMute', id)"
      @resize="(id, w, h) => emit('resize', id, w, h)"
      @frame-consumed="(id) => emit('frameConsumed', id)"
      @register-frame-handler="(id, cb) => emit('registerFrameHandler', id, cb)"
      @drag-reorder="(from, to) => emit('dragReorder', from, to)"
    />
    <GpuTile
      v-for="tile in gpuTiles"
      :key="tile.id"
      :tile="tile"
      @remove="(id) => emit('gpuRemove', id)"
      @reload="(id) => emit('gpuReload', id)"
      @toggle-mute="(id) => emit('gpuToggleMute', id)"
      @register="(id, el) => emit('gpuRegister', id, el)"
      @unregister="(id) => emit('gpuUnregister', id)"
      @resize="(id) => emit('gpuResize', id)"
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
</style>
