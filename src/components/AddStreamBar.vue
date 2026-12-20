<script setup lang="ts">
import { ref } from "vue";
import type { Platform } from "../types";

const emit = defineEmits<{
  add: [platform: Platform, channel: string];
}>();

const platform = ref<Platform>("twitch");
const channel = ref("");

function submit() {
  const name = channel.value.trim().replace(/^https?:\/\/(www\.)?(twitch\.tv|youtube\.com)\//, "");
  if (!name) return;
  emit("add", platform.value, name);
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
