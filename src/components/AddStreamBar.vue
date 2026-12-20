<script setup lang="ts">
import { ref } from "vue";
import type { Platform } from "../types";

defineProps<{ favoritesOpen: boolean }>();
const emit = defineEmits<{
  add: [platform: Platform, channel: string];
  toggleFavorites: [];
}>();

const channel = ref("");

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
    if (host === "twitch.tv") {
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
    <button
      type="button"
      class="menu"
      :class="{ active: favoritesOpen }"
      title="Favorites"
      @click="emit('toggleFavorites')"
    >
      ☰
    </button>
    <input v-model="channel" placeholder="Twitch name, @YouTube handle, or link" />
    <button type="submit">Add stream</button>
  </form>
</template>

<style scoped>
.add-bar {
  display: flex;
  gap: 6px;
  padding: 8px;
  background: #1a1a1a;
  border-bottom: 1px solid #333;
}

.add-bar input {
  padding: 4px 8px;
  border-radius: 4px;
  border: 1px solid #444;
  background: #222;
  color: #eee;
}

.add-bar input {
  flex: 1;
}

.add-bar button {
  padding: 4px 12px;
  border-radius: 4px;
  border: none;
  background: #6a5cff;
  color: #fff;
  cursor: pointer;
}

.add-bar button:hover {
  background: #7d70ff;
}

.add-bar button.menu {
  padding: 4px 10px;
  background: #222;
  border: 1px solid #444;
}

.add-bar button.menu:hover,
.add-bar button.menu.active {
  background: #333;
}
</style>
