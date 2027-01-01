<script setup lang="ts">
import { ref } from "vue";
// The buttons in a tile's hover bar (Tile.vue).
// Every button is the same fixed square and every icon is an SVG drawn at
// a fixed share of it, so they line up regardless of glyph/emoji metrics.

// favorite: null while the tile's channel isn't known yet (see favoriteFor
// in useFavorites.ts). noFavorite: a video, which has no ♡ (isRecording).
defineProps<{ favorite: boolean | null; noFavorite: boolean; muted: boolean; volume: number; compressor: boolean }>();
const emit = defineEmits<{
  favorite: [];
  mute: [];
  reload: [];
  remove: [];
  volume: [level: number];
}>();

// A plain div rather than <input type="range">: a range input keeps keyboard
// focus after a click, so arrow keys would change the volume and the M/F
// shortcuts would stop working. Volume changes only by click/drag here or by
// the wheel over the tile (Tile.vue).
const sliderRef = ref<HTMLElement | null>(null);
// The knob's centre travels between half a knob in from each end, so at 0%
// and 100% it stays inside the slider instead of overlapping its neighbours.
const KNOB = 10;
// The slider spans 0-150%; a tick marks 100%.
const MAX = 150;
// Within this of 100% while dragging, land exactly on 100%.
const SNAP = 3;
const pos = (level: number) => `calc(${KNOB / 2}px + (100% - ${KNOB}px) * ${level / MAX})`;
const sliding = ref(false);

function levelAt(e: PointerEvent): number {
  const rect = sliderRef.value!.getBoundingClientRect();
  const x = (e.clientX - rect.left - KNOB / 2) / (rect.width - KNOB);
  const level = Math.round(Math.min(Math.max(x, 0), 1) * MAX);
  return Math.abs(level - 100) <= SNAP ? 100 : level;
}

function onSliderDown(e: PointerEvent) {
  if (e.button !== 0) return;
  // Otherwise the press also starts selecting text, or drags a selection
  // there is, and the drag stops reaching the slider.
  e.preventDefault();
  sliding.value = true;
  sliderRef.value!.setPointerCapture(e.pointerId);
  emit("volume", levelAt(e));
}

function onSliderMove(e: PointerEvent) {
  if (sliding.value) emit("volume", levelAt(e));
}
</script>

<template>
  <div class="controls">
    <span v-if="compressor" class="badge" title="Compressor on (C to toggle)">COMP</span>
    <div
      ref="sliderRef"
      class="volume"
      :title="`Volume ${volume}%${muted ? ' (muted)' : ''}`"
      data-no-drag
      @pointerdown="onSliderDown"
      @pointermove="onSliderMove"
      @pointerup="sliding = false"
      @pointercancel="sliding = false"
    >
      <div class="track"><div class="fill" :style="{ width: `${(volume / MAX) * 100}%` }"></div></div>
      <div class="unity" :style="{ left: pos(100) }"></div>
      <div class="knob" :style="{ left: pos(volume) }"></div>
    </div>
    <button :title="muted ? 'Unmute' : 'Mute'" @click="emit('mute')">
      <svg viewBox="0 0 24 24" fill="none">
        <path d="M3.5 9h4l5-4v14l-5-4h-4z" fill="currentColor" />
        <template v-if="muted">
          <path d="M15.5 8.5l6 7M21.5 8.5l-6 7" />
        </template>
        <template v-else>
          <path v-if="volume > 0" d="M16 9a4.5 4.5 0 0 1 0 6" />
          <path v-if="volume >= 50" d="M18.5 6.5a8 8 0 0 1 0 11" />
        </template>
      </svg>
    </button>
    <button
      v-if="!noFavorite"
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
  flex: 0 1 auto;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 4px;
}

button {
  flex: none;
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

.volume {
  position: relative;
  /* Shrinks (after the channel name) on narrow tiles. */
  flex: 0 1 auto;
  width: 96px;
  min-width: 36px;
  height: var(--size);
  cursor: pointer;
  touch-action: none;
}

.track {
  position: absolute;
  left: 5px;
  right: 5px;
  top: 50%;
  height: 4px;
  margin-top: -2px;
  border-radius: 2px;
  background: rgba(255, 255, 255, 0.25);
  overflow: hidden;
}

.fill {
  height: 100%;
  background: #fff;
  opacity: 0.4;
}

/* 100%: past it is a boost. */
.unity {
  position: absolute;
  top: 50%;
  width: 2px;
  height: 12px;
  margin: -6px 0 0 -1px;
  border-radius: 1px;
  background: rgba(255, 255, 255, 0.6);
}

.badge {
  flex: none;
  padding: 2px 5px;
  border-radius: 3px;
  background: rgba(255, 255, 255, 0.15);
  color: #fff;
  font-size: 0.65em;
  font-weight: 600;
  letter-spacing: 0.04em;
}

.knob {
  position: absolute;
  top: 50%;
  width: 10px;
  height: 10px;
  margin: -5px 0 0 -5px;
  border-radius: 50%;
  background: #fff;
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
