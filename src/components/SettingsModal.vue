<script setup lang="ts">
import { computed, ref } from "vue";
import type { Settings } from "../useSettings";
import type { Updates } from "../useUpdates";
import { decoderAfterAngle, decoderOptions } from "../decoders";
import Modal from "./Modal.vue";

// Opened from the gear in the title bar.
const props = defineProps<{ settings: Settings; updates: Updates }>();
// Updating in place, if it has begun.
const stage = computed(() => props.updates.stage.value);
const emit = defineEmits<{
  change: [changes: Partial<Settings>];
  close: [];
  showShortcuts: [];
  openLog: [];
}>();

// Matches volume-max in the players' mpv options.
const MAX_VOLUME = 150;

const TABS = {
  general: "General",
  updates: "Updates",
  troubleshooting: "Troubleshooting",
  advanced: "Advanced",
} as const;
const tab = ref<keyof typeof TABS>("general");

const decoders = computed(() => decoderOptions(props.settings.angle, props.settings.decoder));

function changeAngle(angle: boolean) {
  emit("change", { angle, decoder: decoderAfterAngle(angle, props.settings.decoder) });
}

function changeDecoder(index: number) {
  emit("change", { decoder: decoders.value[index].value });
}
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

        <h3>Chat</h3>
        <div class="card">
          <label class="row toggle-row">
            <div class="text">
              <span class="label">Chat from Chatterino</span>
              <p>
                The chat panel (T) shows a Chatterino split instead of Twitch's and YouTube's own chat, and Shift+T has
                Chatterino's /watching split follow the tile you select. Changing this closes the chat.
              </p>
            </div>
            <input
              type="checkbox"
              class="switch"
              :checked="settings.chatInChatterino"
              @change="emit('change', { chatInChatterino: ($event.target as HTMLInputElement).checked })"
            />
          </label>
        </div>

      </template>

      <template v-if="tab === 'updates'">
        <div class="card">
          <div v-if="updates.available.value" class="row highlight">
            <div class="text">
              <span class="label">Hydra {{ settings.latestVersion }} is available</span>
              <p v-if="stage.step === 'downloading'">
                Downloading…
                <template v-if="stage.size">{{ Math.floor((stage.done / stage.size) * 100) }}% of {{ Math.round(stage.size / 1e6) }} MB</template>
              </p>
              <p v-else-if="stage.step === 'ready'">Ready. Hydra closes and opens again to finish, with your tiles as they are.</p>
              <p v-else-if="stage.step === 'failed'">Couldn't update: {{ stage.message }}</p>
              <p v-else>
                You have {{ updates.currentVersion }}.
                <template v-if="settings.skippedVersion === settings.latestVersion">You chose to skip this version.</template>
              </p>
            </div>
            <div class="actions">
              <button
                v-if="stage.step === 'idle' && settings.skippedVersion !== settings.latestVersion"
                class="button"
                @click="updates.skip()"
              >
                Skip
              </button>
              <button class="button" title="Opens the release page in your browser" @click="updates.openRelease()">
                What's new
              </button>
              <button v-if="stage.step === 'ready'" class="button primary" @click="updates.restart()">Restart to update</button>
              <button
                v-else
                class="button primary"
                :disabled="stage.step === 'downloading'"
                title="Downloads it next to Hydra, then asks to restart"
                @click="updates.download()"
              >
                {{ stage.step === "failed" ? "Try again" : "Update" }}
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
      <template v-if="tab === 'advanced'">
        <h3>Decoding</h3>
        <div class="card">
          <label class="row toggle-row">
            <div class="text">
              <span class="label">Draw with ANGLE</span>
              <p>
                Tiles not on nvdec draw through Direct3D, so d3d11va hands frames over without copying them: much less
                CPU and GPU on AMD and Intel cards.
              </p>
            </div>
            <input
              type="checkbox"
              class="switch"
              :checked="settings.angle"
              @change="changeAngle(($event.target as HTMLInputElement).checked)"
            />
          </label>
          <div class="row">
            <div class="text">
              <label for="decoder">Decoder</label>
              <p>
                Automatic uses nvdec on NVIDIA while video memory allows, else
                {{ settings.angle ? "d3d11va" : "d3d11va-copy" }}. Any other goes for every tile.
              </p>
            </div>
            <select
              id="decoder"
              :value="decoders.findIndex((o) => o.value === settings.decoder)"
              @change="changeDecoder(Number(($event.target as HTMLSelectElement).value))"
            >
              <option v-for="(o, i) in decoders" :key="o.value ?? ''" :value="i">{{ o.label }}</option>
            </select>
          </div>
          <p class="note">Tiles you add use these right away; the open ones when Hydra next starts.</p>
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

.note {
  margin: 0;
  padding: 10px 14px;
  border-top: 1px solid #2e2e2e;
  font-size: 12px;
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

.value {
  width: 3.2em;
  text-align: right;
  font-variant-numeric: tabular-nums;
  color: #ccc;
}
</style>
