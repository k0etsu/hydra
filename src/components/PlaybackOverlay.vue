<script setup lang="ts">
import type { TileState } from "../types";

// Drawn over a video's picture: a play button while it's paused (videos load
// paused), and a brief "+5 s" when skipping with the arrow keys.
defineProps<{ tile: TileState }>();
const emit = defineEmits<{ play: [] }>();
</script>

<template>
  <div v-if="tile.status === 'playing'" class="playback">
    <!-- The click also reaches the tile, which selects it. -->
    <button v-if="tile.paused && tile.live === false" class="paused" title="Play (Space)" @click="emit('play')">
      <svg viewBox="0 0 24 24"><path d="M8 5v14l11-7z" /></svg>
    </button>
    <div v-if="tile.flash" :key="tile.flash.n" class="flash">{{ tile.flash.text }}</div>
  </div>
</template>

<style scoped>
.playback {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  pointer-events: none;
}

.paused {
  width: 56px;
  height: 56px;
  padding: 0;
  border: none;
  cursor: pointer;
  pointer-events: auto;
  border-radius: 50%;
  background: rgba(0, 0, 0, 0.55);
  display: flex;
  align-items: center;
  justify-content: center;
}

.paused:hover {
  background: rgba(0, 0, 0, 0.8);
}

.paused svg {
  width: 26px;
  height: 26px;
  fill: #fff;
}

.flash {
  position: absolute;
  padding: 6px 14px;
  border-radius: 18px;
  background: rgba(0, 0, 0, 0.6);
  color: #fff;
  font-size: 15px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  animation: flash 0.8s ease-out forwards;
}

@keyframes flash {
  0% {
    opacity: 1;
  }
  60% {
    opacity: 1;
  }
  100% {
    opacity: 0;
  }
}
</style>
