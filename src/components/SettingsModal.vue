<script setup lang="ts">
import type { Settings } from "../useSettings";
import type { Updates } from "../useUpdates";

// Opened from the gear in the title bar. Closes with ✕, Esc (App.vue) or a
// click on the dimmed backdrop.
defineProps<{ settings: Settings; updates: Updates }>();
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
        <button class="icon" title="Close (Esc)" @click="emit('close')">
          <svg viewBox="0 0 10 10"><path d="M0 0l10 10M10 0L0 10" /></svg>
        </button>
      </header>

      <div class="body">
        <h3>Sound</h3>
        <div class="card">
          <div class="row stacked">
            <div class="text">
              <label for="default-volume">Default volume</label>
              <p>For channels you haven't set a volume for, including ones already open.</p>
            </div>
            <div class="volume">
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
        </div>

        <h3>Updates</h3>
        <div class="card">
          <div v-if="updates.available.value" class="row highlight">
            <div class="text">
              <span class="label">Hydra {{ settings.latestVersion }} is available</span>
              <p>
                You have {{ updates.currentVersion }}.
                <template v-if="settings.skippedVersion === settings.latestVersion">You chose to skip this version.</template>
              </p>
            </div>
            <div class="actions">
              <button v-if="settings.skippedVersion !== settings.latestVersion" class="button" @click="updates.skip()">
                Skip
              </button>
              <button class="button primary" title="Opens the release page in your browser" @click="updates.openRelease()">
                Get update
              </button>
            </div>
          </div>
          <div v-else class="row">
            <div class="text">
              <span class="label">Hydra {{ updates.currentVersion }}</span>
              <p v-if="updates.checking.value">Checking for updates…</p>
              <p v-else-if="updates.failed.value">Couldn't check for updates.</p>
              <p v-else-if="settings.lastUpdateCheck !== null">You have the latest version.</p>
              <p v-else>Not checked yet.</p>
            </div>
            <div class="actions">
              <button class="button" :disabled="updates.checking.value" @click="updates.check()">Check now</button>
            </div>
          </div>
          <label class="row toggle-row">
            <div class="text">
              <span class="label">Check automatically</span>
              <p>Once a day, with one request to GitHub. Hydra never updates itself.</p>
            </div>
            <input
              type="checkbox"
              class="switch"
              :checked="settings.checkUpdates"
              @change="emit('change', { checkUpdates: ($event.target as HTMLInputElement).checked })"
            />
          </label>
        </div>

        <h3>Troubleshooting</h3>
        <div class="card">
          <label class="row toggle-row">
            <div class="text">
              <span class="label">Show debug info</span>
              <p>Hover a tile to see how it's played: GPU or software rendering, and which decoder.</p>
            </div>
            <input
              type="checkbox"
              class="switch"
              :checked="settings.debugInfo"
              @change="emit('change', { debugInfo: ($event.target as HTMLInputElement).checked })"
            />
          </label>
        </div>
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
  width: min(480px, calc(100% - 32px));
  max-height: calc(100% - 32px);
  display: flex;
  flex-direction: column;
  background: #1c1c1c;
  border: 1px solid #333;
  border-radius: 10px;
  box-shadow: 0 16px 48px rgba(0, 0, 0, 0.6);
  color: #e8e8e8;
  font-size: 14px;
}

header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 14px 14px 10px 20px;
}

h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
}

.body {
  overflow-y: auto;
  padding: 0 20px 20px;
}

h3 {
  margin: 14px 0 6px 2px;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: #8a8a8a;
}

h3:first-child {
  margin-top: 4px;
}

.card {
  background: #242424;
  border: 1px solid #2e2e2e;
  border-radius: 8px;
}

.row {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 12px 14px;
}

.row + .row {
  border-top: 1px solid #2e2e2e;
}

.row.stacked {
  flex-direction: column;
  align-items: stretch;
  gap: 10px;
}

.row.highlight {
  background: rgba(106, 92, 255, 0.12);
  border-radius: 8px 8px 0 0;
}

.toggle-row {
  cursor: pointer;
}

.text {
  flex: 1;
  min-width: 0;
}

.text label,
.text .label {
  display: block;
  font-weight: 500;
  color: #f2f2f2;
}

.text p {
  margin: 2px 0 0;
  font-size: 12px;
  line-height: 1.4;
  color: #999;
}

.actions {
  flex: none;
  display: flex;
  gap: 8px;
}

.button {
  height: 28px;
  padding: 0 12px;
  border: 1px solid #444;
  border-radius: 5px;
  background: #2e2e2e;
  color: #eee;
  font: inherit;
  font-size: 13px;
  cursor: pointer;
  white-space: nowrap;
}

.button:hover:not(:disabled) {
  background: #383838;
}

.button:disabled {
  opacity: 0.5;
  cursor: default;
}

.button.primary {
  border-color: #6a5cff;
  background: #6a5cff;
  color: #fff;
}

.button.primary:hover {
  background: #7d70ff;
}

.icon {
  width: 30px;
  height: 30px;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: #ccc;
  cursor: pointer;
}

.icon:hover {
  background: rgba(255, 255, 255, 0.08);
}

.icon svg {
  width: 10px;
  height: 10px;
  stroke: currentColor;
  stroke-width: 1.2;
}

/* On/off switch: a restyled checkbox. */
.switch {
  flex: none;
  appearance: none;
  position: relative;
  width: 36px;
  height: 20px;
  margin: 0;
  border-radius: 10px;
  background: #444;
  cursor: pointer;
  transition: background 0.15s;
}

.switch::after {
  content: "";
  position: absolute;
  top: 3px;
  left: 3px;
  width: 14px;
  height: 14px;
  border-radius: 50%;
  background: #ddd;
  transition: transform 0.15s;
}

.switch:checked {
  background: #6a5cff;
}

.switch:checked::after {
  background: #fff;
  transform: translateX(16px);
}

.switch:focus-visible {
  outline: 2px solid rgba(106, 92, 255, 0.7);
  outline-offset: 2px;
}

.volume {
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
    rgba(255, 255, 255, 0.2);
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
  background: rgba(255, 255, 255, 0.5);
  pointer-events: none;
}

.value {
  width: 3.2em;
  text-align: right;
  font-variant-numeric: tabular-nums;
  color: #ccc;
}
</style>
