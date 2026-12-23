<script setup lang="ts">
import { computed, ref } from "vue";
import { DEFAULT_SUBTITLE_STYLE, SUBTITLE_COLORS, SUBTITLE_LANGUAGES, type SubtitleStyle } from "../subtitles";
import type { Settings } from "../useSettings";
import type { Updates } from "../useUpdates";
import Modal from "./Modal.vue";

// Opened from the gear in the title bar.
const props = defineProps<{ settings: Settings; updates: Updates }>();
const emit = defineEmits<{
  change: [changes: Partial<Settings>];
  close: [];
  showShortcuts: [];
  openLog: [];
}>();

// Matches volume-max in the players' mpv options.
const MAX_VOLUME = 150;

const TABS = { general: "General", subtitles: "Subtitles", updates: "Updates", troubleshooting: "Troubleshooting" } as const;
const tab = ref<keyof typeof TABS>("general");

const BACKGROUNDS = { outline: "Outline", box: "Box", none: "None" } as const;
const style = computed(() => props.settings.subtitleStyle);

function setStyle(changes: Partial<SubtitleStyle>) {
  emit("change", { subtitleStyle: { ...style.value, ...changes } });
}

const isDefaultStyle = computed(() =>
  (Object.keys(DEFAULT_SUBTITLE_STYLE) as (keyof SubtitleStyle)[]).every((k) => style.value[k] === DEFAULT_SUBTITLE_STYLE[k])
);

// A stand-in for mpv's drawing, near enough to judge by.
const previewStyle = computed(() => {
  const s = style.value;
  const outline = s.background === "outline" ? "0 0 2px #000, 0 0 2px #000, 0 0 3px #000" : "none";
  return {
    bottom: `${s.position}%`,
    color: s.color,
    fontSize: `${Math.round(16 * s.scale)}px`,
    textShadow: outline,
    background: s.background === "box" ? `rgba(0, 0, 0, ${s.boxOpacity})` : "transparent",
  };
});
</script>

<template>
  <Modal title="Settings" @close="emit('close')">
    <nav class="tabs" role="tablist">
      <button
        v-for="(label, key) in TABS"
        :key="key"
        role="tab"
        :aria-selected="tab === key"
        :class="{ active: tab === key }"
        @click="tab = key"
      >
        {{ label }}
        <span v-if="key === 'updates' && updates.showDot.value" class="dot"></span>
      </button>
    </nav>

    <div class="pane">
      <template v-if="tab === 'general'">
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

        <h3>Picture</h3>
        <div class="card">
          <div class="row">
            <div class="text">
              <label for="max-height">Video quality</label>
              <p>At most this, for channels you haven't chosen one for. Right-click a tile to choose.</p>
            </div>
            <select
              id="max-height"
              :value="settings.maxHeight"
              @change="emit('change', { maxHeight: Number(($event.target as HTMLSelectElement).value) })"
            >
              <option :value="0">Best available</option>
              <option v-for="h in [2160, 1440, 1080, 720, 480, 360]" :key="h" :value="h">{{ h }}p</option>
            </select>
          </div>
        </div>

        <h3>Videos</h3>
        <div class="card">
          <label class="row toggle-row">
            <div class="text">
              <span class="label">Pause when you select another tile</span>
              <p>A playing video pauses when you click another tile or press Esc. Live streams never pause.</p>
            </div>
            <input
              type="checkbox"
              class="switch"
              :checked="settings.pauseOnLeave"
              @change="emit('change', { pauseOnLeave: ($event.target as HTMLInputElement).checked })"
            />
          </label>
        </div>

      </template>

      <template v-if="tab === 'subtitles'">
        <div class="card">
          <div class="row">
            <div class="text">
              <label for="subtitle-language">Default language</label>
              <p>Shown when a video has subtitles in it. Other languages and closed captions are in a tile's menu.</p>
            </div>
            <select
              id="subtitle-language"
              :value="settings.subtitleLanguage ?? ''"
              @change="emit('change', { subtitleLanguage: ($event.target as HTMLSelectElement).value || null })"
            >
              <option value="">Off</option>
              <option v-for="l in SUBTITLE_LANGUAGES" :key="l.code" :value="l.code">{{ l.name }}</option>
            </select>
          </div>
        </div>

        <h3>Look</h3>
        <div class="preview">
          <span :style="previewStyle" aria-hidden="true">This is how subtitles look</span>
          <button
            class="button reset"
            title="Back to how subtitles look at first"
            :disabled="isDefaultStyle"
            @click="emit('change', { subtitleStyle: { ...DEFAULT_SUBTITLE_STYLE } })"
          >
            Reset
          </button>
        </div>
        <div class="card">
          <div class="row">
            <div class="text"><label for="subtitle-size">Size</label></div>
            <div class="volume slider">
              <div class="range">
                <input
                  id="subtitle-size"
                  type="range"
                  min="50"
                  max="200"
                  step="5"
                  :value="Math.round(style.scale * 100)"
                  :style="{ '--fill': `${((style.scale * 100 - 50) / 150) * 100}%` }"
                  @input="setStyle({ scale: Number(($event.target as HTMLInputElement).value) / 100 })"
                />
              </div>
              <span class="value">{{ Math.round(style.scale * 100) }}%</span>
            </div>
          </div>
          <div class="row">
            <div class="text"><span class="label">Text color</span></div>
            <div class="swatches" role="radiogroup" aria-label="Text color">
              <button
                v-for="[name, color] in SUBTITLE_COLORS"
                :key="color"
                role="radio"
                :aria-checked="style.color === color"
                :title="name"
                :class="{ active: style.color === color }"
                :style="{ background: color }"
                @click="setStyle({ color })"
              ></button>
            </div>
          </div>
          <div class="row">
            <div class="text"><span class="label">Background</span></div>
            <div class="segmented" role="radiogroup" aria-label="Background">
              <button
                v-for="(label, key) in BACKGROUNDS"
                :key="key"
                role="radio"
                :aria-checked="style.background === key"
                :class="{ active: style.background === key }"
                @click="setStyle({ background: key })"
              >
                {{ label }}
              </button>
            </div>
          </div>
          <div v-if="style.background === 'box'" class="row">
            <div class="text"><label for="subtitle-box">Box opacity</label></div>
            <div class="volume slider">
              <div class="range">
                <input
                  id="subtitle-box"
                  type="range"
                  min="10"
                  max="100"
                  step="5"
                  :value="Math.round(style.boxOpacity * 100)"
                  :style="{ '--fill': `${((style.boxOpacity * 100 - 10) / 90) * 100}%` }"
                  @input="setStyle({ boxOpacity: Number(($event.target as HTMLInputElement).value) / 100 })"
                />
              </div>
              <span class="value">{{ Math.round(style.boxOpacity * 100) }}%</span>
            </div>
          </div>
          <div class="row">
            <div class="text">
              <label for="subtitle-position">Height</label>
              <p>From the bottom: a little up keeps them clear of a tile's controls.</p>
            </div>
            <div class="volume slider">
              <div class="range">
                <input
                  id="subtitle-position"
                  type="range"
                  min="0"
                  max="30"
                  step="1"
                  :value="style.position"
                  :style="{ '--fill': `${(style.position / 30) * 100}%` }"
                  @input="setStyle({ position: Number(($event.target as HTMLInputElement).value) })"
                />
              </div>
              <span class="value">{{ style.position }}%</span>
            </div>
          </div>
        </div>
      </template>

      <template v-if="tab === 'updates'">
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
              <p>When Hydra starts and once a day after, with one request to GitHub. Hydra never updates itself.</p>
            </div>
            <input
              type="checkbox"
              class="switch"
              :checked="settings.checkUpdates"
              @change="emit('change', { checkUpdates: ($event.target as HTMLInputElement).checked })"
            />
          </label>
        </div>

      </template>

      <template v-if="tab === 'troubleshooting'">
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
          <div class="row">
            <div class="text">
              <span class="label">Log file</span>
              <p>hydra.log says what went wrong; attach it to a bug report.</p>
            </div>
            <div class="actions">
              <button class="button" @click="emit('openLog')">Open folder</button>
            </div>
          </div>
        </div>

        <h3>Help</h3>
        <div class="card">
          <div class="row">
            <div class="text">
              <span class="label">Keyboard shortcuts</span>
              <p>Press <kbd>?</kbd> anywhere to see them.</p>
            </div>
            <div class="actions">
              <button class="button" @click="emit('showShortcuts')">Show</button>
            </div>
          </div>
        </div>
      </template>
    </div>
  </Modal>
</template>

<style scoped>
/* As tall as the tallest tab, so switching doesn't move the dialog. */
.pane {
  min-height: 352px;
}

.tabs {
  display: flex;
  gap: 2px;
  padding: 3px;
  margin-bottom: 14px;
  border-radius: 8px;
  background: #242424;
  border: 1px solid #2e2e2e;
}

.tabs button {
  position: relative;
  flex: 1;
  padding: 6px 10px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: #aaa;
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.tabs button:hover {
  color: #eee;
}

.tabs button.active {
  background: #3a3a3a;
  color: #fff;
}

/* An update is available (useUpdates.ts), as on the gear. */
.tabs .dot {
  display: inline-block;
  width: 7px;
  height: 7px;
  margin-left: 6px;
  vertical-align: 1px;
  border-radius: 50%;
  background: #6a5cff;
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

kbd {
  display: inline-block;
  min-width: 1.4em;
  padding: 0 4px;
  border: 1px solid #555;
  border-bottom-width: 2px;
  border-radius: 4px;
  background: #2e2e2e;
  color: #eee;
  font-size: 11px;
  line-height: 1.5;
  text-align: center;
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

select {
  height: 28px;
  padding: 0 6px;
  border: 1px solid #444;
  border-radius: 5px;
  background: #2e2e2e;
  color: #eee;
  font: inherit;
  font-size: 13px;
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

/* Settings › Subtitles. */
.slider {
  flex: none;
  width: 180px;
}

.preview {
  position: relative;
  height: 72px;
  margin-bottom: 10px;
  border-radius: 8px;
  border: 1px solid #2e2e2e;
  background: linear-gradient(135deg, #3b5b7a, #6d4f7c 55%, #a9774f);
  overflow: hidden;
}

.preview span {
  position: absolute;
  left: 50%;
  transform: translateX(-50%);
  padding: 1px 6px;
  white-space: nowrap;
  font-family: sans-serif;
}

.preview .reset {
  position: absolute;
  top: 8px;
  right: 8px;
  height: 24px;
  padding: 0 10px;
  font-size: 12px;
}

.swatches {
  display: flex;
  gap: 8px;
}

.swatches button {
  width: 22px;
  height: 22px;
  padding: 0;
  border: 2px solid #444;
  border-radius: 50%;
  cursor: pointer;
}

.swatches button.active {
  border-color: #6a5cff;
  box-shadow: 0 0 0 2px rgba(106, 92, 255, 0.4);
}

.segmented {
  display: flex;
  gap: 2px;
  padding: 2px;
  border-radius: 6px;
  background: #1c1c1c;
  border: 1px solid #333;
}

.segmented button {
  padding: 4px 10px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: #aaa;
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.segmented button.active {
  background: #3a3a3a;
  color: #fff;
}

.value {
  width: 3.2em;
  text-align: right;
  font-variant-numeric: tabular-nums;
  color: #ccc;
}
</style>
