<script setup lang="ts">
import type { Settings } from "../useSettings";

// Opened from the gear in the title bar. Closes with ✕, Esc (App.vue) or a
// click on the dimmed backdrop.
defineProps<{ settings: Settings }>();
const emit = defineEmits<{
  change: [changes: Partial<Settings>];
  close: [];
}>();

// Matches volume-max in the players' mpv options.
const MAX_VOLUME = 150;
</script>

<template>
  <div class="backdrop" @pointerdown.self="emit('close')">
    <section class="dialog" role="dialog" aria-labelledby="settings-title">
      <header>
        <h2 id="settings-title">Settings</h2>
        <button class="close" title="Close (Esc)" @click="emit('close')">
          <svg viewBox="0 0 10 10"><path d="M0 0l10 10M10 0L0 10" /></svg>
        </button>
      </header>

      <div class="setting">
        <label for="default-volume">Default volume</label>
        <p class="hint">For channels you haven't set a volume for, including ones already open.</p>
        <div class="volume-row">
          <div class="range">
            <input
              id="default-volume"
              type="range"
              min="0"
              :max="MAX_VOLUME"
              step="1"
              :value="settings.defaultVolume"
              :style="{ '--fill': `${(settings.defaultVolume / MAX_VOLUME) * 100}%` }"
              @input="emit('change', { defaultVolume: Number(($event.target as HTMLInputElement).value) })"
            />
            <span class="unity" :style="{ left: `calc(7px + (100% - 14px) * ${100 / MAX_VOLUME})` }"></span>
          </div>
          <span class="value">{{ settings.defaultVolume }}%</span>
        </div>
      </div>

      <div class="setting">
        <label class="check">
          <input
            type="checkbox"
            :checked="settings.debugInfo"
            @change="emit('change', { debugInfo: ($event.target as HTMLInputElement).checked })"
          />
          Show debug info
        </label>
        <p class="hint">Hover a tile to see how it's played: GPU or software rendering, and which decoder.</p>
      </div>
    </section>
  </div>
</template>

<style scoped>
.backdrop {
  position: fixed;
  inset: 0;
  z-index: 100;
  display: flex;
  align-items: center;
  justify-content: center;
  background: rgba(0, 0, 0, 0.6);
}

.dialog {
  width: min(420px, calc(100% - 32px));
  background: #1a1a1a;
  border: 1px solid #333;
  border-radius: 8px;
  box-shadow: 0 12px 40px rgba(0, 0, 0, 0.6);
  color: #eee;
  padding: 0 20px 20px;
}

header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 14px 0 6px;
}

h2 {
  margin: 0;
  font-size: 1.05em;
  font-weight: 600;
}

.close {
  width: 28px;
  height: 28px;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: #ddd;
  cursor: pointer;
}

.close:hover {
  background: rgba(255, 255, 255, 0.1);
}

.close svg {
  width: 10px;
  height: 10px;
  stroke: currentColor;
  stroke-width: 1.2;
}

.setting {
  margin-top: 16px;
}

.setting > label:not(.check) {
  font-weight: 500;
}

.hint {
  margin: 2px 0 8px;
  font-size: 0.8em;
  color: #999;
}

.check {
  display: flex;
  align-items: center;
  gap: 8px;
  cursor: pointer;
  font-weight: 500;
}

.check + .hint {
  margin-left: 24px;
}

.volume-row {
  display: flex;
  align-items: center;
  gap: 12px;
}

.range {
  position: relative;
  flex: 1;
  display: flex;
  align-items: center;
}

/* Same look as the tile's volume slider (TileControls.vue). */
input[type="range"] {
  /* Above the 100% tick, so the knob covers it rather than the reverse. */
  position: relative;
  z-index: 1;
  appearance: none;
  width: 100%;
  height: 20px;
  margin: 0;
  background: transparent;
  cursor: pointer;
}

input[type="range"]::-webkit-slider-runnable-track {
  height: 4px;
  border-radius: 2px;
  background: linear-gradient(rgba(255, 255, 255, 0.4), rgba(255, 255, 255, 0.4)) 0 / var(--fill) 100% no-repeat,
    rgba(255, 255, 255, 0.25);
}

input[type="range"]::-webkit-slider-thumb {
  appearance: none;
  width: 14px;
  height: 14px;
  margin-top: -5px;
  border-radius: 50%;
  background: #fff;
}

input[type="range"]:focus-visible {
  outline: none;
}

input[type="range"]:focus-visible::-webkit-slider-thumb {
  box-shadow: 0 0 0 3px rgba(106, 92, 255, 0.6);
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
  pointer-events: none;
}

.value {
  width: 3.5em;
  text-align: right;
  font-variant-numeric: tabular-nums;
  color: #ccc;
}
</style>
