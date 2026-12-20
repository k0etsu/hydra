<script setup lang="ts">
// The buttons in a tile's hover bar, shared by Tile.vue and GpuTile.vue.
// Every button is the same fixed square and every icon is an SVG drawn at
// a fixed share of it, so they line up regardless of glyph/emoji metrics.

// favorite: null while the tile's channel isn't known yet (see favoriteFor
// in useFavorites.ts).
defineProps<{ favorite: boolean | null; muted: boolean }>();
const emit = defineEmits<{
  favorite: [];
  mute: [];
  reload: [];
  remove: [];
}>();
</script>

<template>
  <div class="controls">
    <button
      :class="{ on: favorite }"
      :disabled="favorite === null"
      :title="favorite === null ? 'Channel not known yet' : favorite ? 'Remove from favorites' : 'Add to favorites'"
      @click="emit('favorite')"
    >
      <svg viewBox="0 0 24 24" :fill="favorite ? 'currentColor' : 'none'">
        <path
          d="M12 20.5s-7.6-4.6-9.5-9.4C1.2 7.8 3.3 4.5 6.7 4.5c2.1 0 3.7 1.2 5.3 3.2 1.6-2 3.2-3.2 5.3-3.2 3.4 0 5.5 3.3 4.2 6.6-1.9 4.8-9.5 9.4-9.5 9.4z"
        />
      </svg>
    </button>
    <button :title="muted ? 'Unmute' : 'Mute'" @click="emit('mute')">
      <svg viewBox="0 0 24 24" fill="none">
        <path d="M3.5 9h4l5-4v14l-5-4h-4z" fill="currentColor" />
        <template v-if="muted">
          <path d="M15.5 8.5l6 7M21.5 8.5l-6 7" />
        </template>
        <template v-else>
          <path d="M16 9a4.5 4.5 0 0 1 0 6" />
          <path d="M18.5 6.5a8 8 0 0 1 0 11" />
        </template>
      </svg>
    </button>
    <button title="Reload stream" @click="emit('reload')">
      <svg viewBox="0 0 24 24" fill="none">
        <path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3" />
        <path d="M20 4v5h-5" />
      </svg>
    </button>
    <button title="Remove tile" @click="emit('remove')">
      <svg viewBox="0 0 24 24" fill="none">
        <path d="M6 6l12 12M18 6L6 18" />
      </svg>
    </button>
  </div>
</template>

<style scoped>
.controls {
  --size: 28px;
  flex: none;
  display: flex;
  gap: 4px;
}

button {
  width: var(--size);
  height: var(--size);
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  background: rgba(255, 255, 255, 0.1);
  border: none;
  border-radius: 4px;
  color: #fff;
  cursor: pointer;
}

button:hover {
  background: rgba(255, 255, 255, 0.25);
}

button:disabled {
  opacity: 0.4;
  cursor: default;
}

button:disabled:hover {
  background: rgba(255, 255, 255, 0.1);
}

button.on {
  color: #ff4d6d;
}

svg {
  width: 65%;
  height: 65%;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}
</style>
