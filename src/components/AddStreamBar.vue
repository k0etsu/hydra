<script setup lang="ts">
import { logError } from "../log";
import { computed, onMounted, ref, watch } from "vue";
import { invoke, onWindowChange } from "../bridge";
import { parseInput, splitInput } from "../links";
import { favoriteKey } from "../useFavorites";
import type { Favorite, Platform } from "../types";

// updateAvailable: a dot on the gear (useUpdates.ts). suggestions:
// favorites, then recent channels, the latest first.
const props = defineProps<{ favoritesOpen: boolean; updateAvailable: boolean; suggestions: Favorite[] }>();
const emit = defineEmits<{
  add: [platform: Platform, channel: string];
  open: [favorite: Favorite];
  toggleFavorites: [];
  openSettings: [];
}>();

const channel = ref("");
const input = ref<HTMLInputElement>();

const SUGGESTIONS_SHOWN = 6;
const focused = ref(false);
// Esc hides them until the text changes; -1: none picked (Enter adds the text).
const dismissed = ref(false);
const picked = ref(-1);

/** What a channel is called, without its link around it. */
function label(f: Favorite): string {
  return f.channel.replace(/^https:\/\/www\.youtube\.com\//, "").replace(/\/live$/, "");
}

const shown = computed(() => {
  const text = channel.value.trim().toLowerCase();
  if (!focused.value || dismissed.value || !text || splitInput(text).length > 1) return [];
  const seen = new Set<string>();
  return props.suggestions
    .filter((f) => {
      const key = favoriteKey(f);
      if (seen.has(key)) return false;
      seen.add(key);
      return label(f).toLowerCase().includes(text) || !!f.name?.toLowerCase().includes(text);
    })
    .slice(0, SUGGESTIONS_SHOWN);
});

watch(channel, () => {
  dismissed.value = false;
  picked.value = -1;
});

function onKeydown(e: KeyboardEvent) {
  const count = shown.value.length;
  if (!count) return;
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    // Past either end: back to the typed text.
    const next = picked.value + (e.key === "ArrowDown" ? 1 : -1);
    picked.value = next >= count ? -1 : next < -1 ? count - 1 : next;
    e.preventDefault();
  } else if (e.key === "Escape") {
    dismissed.value = true;
    e.stopPropagation();
  }
}

function open(f: Favorite) {
  emit("open", f);
  channel.value = "";
}

/** The box, ready for typing, with text in it if given (a bare name
 * pasted on the window, to confirm with Enter). */
function focus(text?: string) {
  if (text !== undefined) channel.value = text;
  input.value?.focus();
}
defineExpose({ focus });

// This bar is also the window's title bar (window.rs draws none): its empty
// space drags the window (CSS app-region), and it has the window buttons.
const maximized = ref(false);
onWindowChange((info) => (maximized.value = info.maximized));
onMounted(async () => {
  const state = await invoke<{ maximized: boolean }>("window_control", { action: "state" }).catch(() => null);
  if (state) maximized.value = state.maximized;
});

function windowAction(action: "minimize" | "toggleMaximize" | "close") {
  void invoke("window_control", { action }).catch((e) => logError("window_control failed", e));
}

function submit() {
  const suggestion = shown.value[picked.value];
  if (suggestion) return open(suggestion);
  for (const item of splitInput(channel.value)) emit("add", ...parseInput(item));
  channel.value = "";
}
</script>

<template>
  <form class="add-bar" @submit.prevent="submit">
    <img class="icon" src="/hydra.svg" alt="" />
    <button
      type="button"
      class="menu"
      :class="{ active: favoritesOpen }"
      title="Favorites"
      @click="emit('toggleFavorites')"
    >
      ☰
    </button>
    <div class="entry">
      <input
        ref="input"
        v-model="channel"
        placeholder="Twitch name, @YouTube handle, or link"
        @focus="focused = true"
        @blur="focused = false"
        @keydown="onKeydown"
      />
      <button type="submit" class="add" title="Add stream (Enter)">+</button>
      <ul v-if="shown.length" class="suggestions">
        <li
          v-for="(f, i) in shown"
          :key="favoriteKey(f)"
          :class="{ picked: i === picked }"
          @mousedown.prevent="open(f)"
          @mousemove="picked = i"
        >
          <span class="name">{{ f.name ?? label(f) }}</span>
          <span v-if="f.name && f.name.toLowerCase() !== label(f).toLowerCase()" class="sub">{{ label(f) }}</span>
          <span class="platform">{{ f.platform === "twitch" ? "Twitch" : "YouTube" }}</span>
        </li>
      </ul>
    </div>
    <div class="caption">
      <button
        type="button"
        class="settings"
        :title="updateAvailable ? 'Settings (update available)' : 'Settings'"
        @click="emit('openSettings')"
      >
        <span v-if="updateAvailable" class="update-dot"></span>
        <svg viewBox="0 0 24 24">
          <circle cx="12" cy="12" r="3" />
          <path
            d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"
          />
        </svg>
      </button>
      <button type="button" title="Minimize" @click="windowAction('minimize')">
        <svg viewBox="0 0 10 10"><path d="M0 5.5h10" /></svg>
      </button>
      <button type="button" :title="maximized ? 'Restore' : 'Maximize'" @click="windowAction('toggleMaximize')">
        <svg v-if="maximized" viewBox="0 0 10 10">
          <path d="M2.5 2.5V0.5h7v7h-2" />
          <rect x="0.5" y="2.5" width="7" height="7" />
        </svg>
        <svg v-else viewBox="0 0 10 10"><rect x="0.5" y="0.5" width="9" height="9" /></svg>
      </button>
      <button type="button" class="close" title="Close" @click="windowAction('close')">
        <svg viewBox="0 0 10 10"><path d="M0 0l10 10M10 0L0 10" /></svg>
      </button>
    </div>
  </form>
</template>

<style scoped>
.add-bar {
  position: relative;
  display: flex;
  align-items: center;
  height: 32px;
  flex: none;
  background: #1a1a1a;
  border-bottom: 1px solid #333;
  /* Empty space drags the window; see hit_test in window.rs. */
  app-region: drag;
  user-select: none;
}

.add-bar button,
.add-bar input {
  app-region: no-drag;
}

.icon {
  width: 18px;
  height: 18px;
  margin: 0 6px 0 11px;
  flex: none;
}

.menu {
  box-sizing: border-box;
  height: 24px;
  width: 30px;
  padding: 0;
  border-radius: 4px;
  background: #222;
  border: 1px solid #444;
  color: #eee;
  cursor: pointer;
}

.menu:hover,
.menu.active {
  background: #333;
}

/* Centered in the window, shrinking before it would reach the buttons on
   either side (the gear and window buttons are the wider group, 4 x 46px). */
.entry {
  position: absolute;
  left: 50%;
  transform: translateX(-50%);
  width: min(560px, calc(100% - 2 * 196px));
  min-width: 160px;
  display: flex;
}

.entry input {
  box-sizing: border-box;
  flex: 1;
  min-width: 0;
  height: 24px;
  padding: 2px 30px 2px 8px;
  border-radius: 4px;
  border: 1px solid #444;
  background: #222;
  color: #eee;
}

/* Chromium's default focus ring draws near-black here, hiding the border. */
.entry input:focus {
  outline: none;
  border-color: #6a5cff;
}

.entry .add {
  position: absolute;
  right: 2px;
  top: 2px;
  width: 20px;
  height: 20px;
  padding: 0;
  border-radius: 3px;
  border: none;
  background: #6a5cff;
  color: #fff;
  font-size: 14px;
  line-height: 1;
  cursor: pointer;
}

.entry .add:hover {
  background: #7d70ff;
}

.suggestions {
  position: absolute;
  top: 28px;
  left: 0;
  right: 0;
  z-index: 20;
  margin: 0;
  padding: 4px 0;
  list-style: none;
  background: #222;
  border: 1px solid #444;
  border-radius: 4px;
  box-shadow: 0 4px 12px rgba(0, 0, 0, 0.5);
  app-region: no-drag;
}

.suggestions li {
  display: flex;
  align-items: baseline;
  gap: 8px;
  padding: 5px 10px;
  font-size: 13px;
  cursor: pointer;
}

.suggestions li.picked {
  background: #333;
}

.suggestions .sub {
  color: #999;
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.suggestions .platform {
  margin-left: auto;
  color: #888;
  font-size: 11px;
}

.caption {
  display: flex;
  align-self: stretch;
  margin-left: auto;
}

.caption button {
  width: 46px;
  padding: 0;
  border: none;
  background: transparent;
  color: #ddd;
  display: flex;
  align-items: center;
  justify-content: center;
}

.caption button:hover {
  background: rgba(255, 255, 255, 0.1);
}

.caption button.close:hover {
  background: #c42b1c;
  color: #fff;
}

.caption svg {
  width: 10px;
  height: 10px;
  stroke: currentColor;
  stroke-width: 1;
  fill: none;
}

.caption .settings {
  position: relative;
}

.update-dot {
  position: absolute;
  top: 7px;
  right: 13px;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #6a5cff;
  box-shadow: 0 0 0 2px #1a1a1a;
}

/* Drawn on a 24-unit grid, unlike the 10-unit window-button icons. */
.caption .settings svg {
  width: 15px;
  height: 15px;
  stroke-width: 1.6;
  stroke-linecap: round;
  stroke-linejoin: round;
}
</style>
