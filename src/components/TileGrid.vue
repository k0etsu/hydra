<script setup lang="ts">
import { computed } from "vue";
import Tile from "./Tile.vue";
import GpuTile from "./GpuTile.vue";
import type { TileState } from "../types";
import type { FramePayload } from "../useTiles";

// One ordered list for both renderers, so drag-reorder works across them.
// A tile shows as GpuTile until add_stream reports it fell back to SW.
const props = defineProps<{ tiles: TileState[] }>();
const emit = defineEmits<{
  remove: [id: string];
  reload: [id: string];
  focus: [id: string];
  toggleMute: [id: string];
  resize: [id: string, width: number, height: number];
  frameConsumed: [id: string];
  registerFrameHandler: [id: string, cb: (frame: FramePayload) => void];
  dragReorder: [fromId: string, toId: string];
  gpuRegister: [id: string, el: HTMLElement];
  gpuUnregister: [id: string];
  gpuResize: [id: string];
}>();

// Near-square auto layout, same default behavior as Holodex multiview.
const cols = computed(() => Math.max(1, Math.ceil(Math.sqrt(props.tiles.length))));
const rows = computed(() => Math.max(1, Math.ceil(props.tiles.length / cols.value)));
</script>

<template>
  <div
    class="tile-grid"
    :style="{
      gridTemplateColumns: `repeat(${cols}, 1fr)`,
      gridTemplateRows: `repeat(${rows}, 1fr)`,
    }"
  >
    <template v-for="tile in tiles" :key="tile.id">
      <Tile
        v-if="tile.renderer === 'sw'"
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
        v-else
        :tile="tile"
        @remove="(id) => emit('remove', id)"
        @reload="(id) => emit('reload', id)"
        @focus="(id) => emit('focus', id)"
        @toggle-mute="(id) => emit('toggleMute', id)"
        @drag-reorder="(from, to) => emit('dragReorder', from, to)"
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
</style>
