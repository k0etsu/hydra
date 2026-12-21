<script setup lang="ts">
import { onMounted, ref } from "vue";
import { invoke, onWindowChange } from "../bridge";
import type { Platform } from "../types";

// updateAvailable: a dot on the gear (useUpdates.ts).
defineProps<{ favoritesOpen: boolean; updateAvailable: boolean }>();
const emit = defineEmits<{
  add: [platform: Platform, channel: string];
  toggleFavorites: [];
  openSettings: [];
}>();

const channel = ref("");

// This bar is also the window's title bar (host.rs draws none): its empty
// space drags the window (CSS app-region), and it has the window buttons.
const maximized = ref(false);
onWindowChange((info) => (maximized.value = info.maximized));
onMounted(async () => {
  const state = await invoke<{ maximized: boolean }>("window_control", { action: "state" }).catch(() => null);
  if (state) maximized.value = state.maximized;
});

function windowAction(action: "minimize" | "toggleMaximize" | "close") {
  void invoke("window_control", { action }).catch((e) => console.error("window_control failed", e));
}

/** The input alone decides the platform: "@handle" is a YouTube channel,
 * a bare name is a Twitch channel, and links speak for themselves —
 * Twitch links become the channel name, YouTube video links are kept whole
 * (mpv resolves them via yt-dlp, see streamlink.rs), and YouTube channel
 * links become that channel's /live page. */
function parse(input: string): [Platform, string] {
  if (input.startsWith("@")) return ["youtube", input];
  try {
    const url = new URL(/^https?:\/\//.test(input) ? input : `https://${input}`);
    const host = url.hostname.replace(/^(www|m)\./, "");
    // A VOD (/videos/…) or clip plays as that link; anything else is a channel.
    if (host === "clips.twitch.tv") return ["twitch", url.href];
    if (host === "twitch.tv") {
      if (/^\/(videos\/|[^/]+\/clip\/)/.test(url.pathname)) return ["twitch", url.href];
      const name = url.pathname.split("/")[1];
      if (name) return ["twitch", name];
    }
    if (host === "youtube.com") {
      const channelPath = url.pathname.match(/^\/(@[^/]+|channel\/[^/]+|c\/[^/]+|user\/[^/]+)/)?.[1];
      if (channelPath) return ["youtube", `https://www.youtube.com/${channelPath}/live`];
      return ["youtube", url.href];
    }
    if (host === "youtu.be") return ["youtube", url.href];
  } catch {
    // not a URL
  }
  return ["twitch", input];
}

function submit() {
  const input = channel.value.trim();
  if (!input) return;
  emit("add", ...parse(input));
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
      <input v-model="channel" placeholder="Twitch name, @YouTube handle, or link" />
      <button type="submit" class="add" title="Add stream (Enter)">+</button>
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
  /* Empty space drags the window; see host.rs hit_test. */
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
