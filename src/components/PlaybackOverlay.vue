<script setup lang="ts">
import type { TileState } from "../types";

// Feedback for Space and the arrow keys, drawn over the tile's video: a
// pause symbol while paused, and a brief "+5 s" when skipping.
defineProps<{ tile: TileState }>();
</script>

<template>
  <div v-if="tile.status === 'playing'" class="playback">
    <div v-if="tile.paused" class="paused" title="Paused (Space to play)">
      <svg viewBox="0 0 24 24"><rect x="6" y="5" width="4" height="14" rx="1" /><rect x="14" y="5" width="4" height="14" rx="1" /></svg>
    </div>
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
  border-radius: 50%;
  background: rgba(0, 0, 0, 0.55);
  display: flex;
  align-items: center;
  justify-content: center;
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
