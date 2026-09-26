<script setup lang="ts">
import { computed } from "vue";
import Tile from "./Tile.vue";
import type { TileState } from "../types";

const props = defineProps<{ tiles: TileState[] }>();
const emit = defineEmits<{
  remove: [id: string];
  reload: [id: string];
  focus: [id: string];
  toggleMute: [id: string];
  resize: [id: string, width: number, height: number];
  frameConsumed: [id: string];
  registerFrameHandler: [id: string, cb: (buf: ArrayBuffer) => void];
  dragReorder: [fromId: string, toId: string];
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
