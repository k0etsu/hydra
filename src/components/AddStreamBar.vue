<script setup lang="ts">
import { ref } from "vue";
import type { Platform } from "../types";

const emit = defineEmits<{
  add: [platform: Platform, channel: string];
}>();

const platform = ref<Platform>("twitch");
const channel = ref("");

/** A pasted link decides the platform itself: Twitch links become the
 * channel name, YouTube links are kept whole (mpv resolves them via yt-dlp,
 * see streamlink.rs). Anything else is a name for the selected platform. */
function parse(input: string): [Platform, string] {
  try {
    const url = new URL(/^https?:\/\//.test(input) ? input : `https://${input}`);
    const host = url.hostname.replace(/^(www|m)\./, "");
    if (host === "twitch.tv") {
      const name = url.pathname.split("/")[1];
      if (name) return ["twitch", name];
    }
    if (host === "youtube.com" || host === "youtu.be") return ["youtube", url.href];
  } catch {
    // not a URL
  }
  return [platform.value, input];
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
    <select v-model="platform">
      <option value="twitch">Twitch</option>
      <option value="youtube">YouTube</option>
    </select>
    <input v-model="channel" placeholder="channel name or URL" />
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

.add-bar input,
.add-bar select {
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
</style>
