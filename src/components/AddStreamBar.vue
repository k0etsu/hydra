<script setup lang="ts">
import { ref } from "vue";
import type { Platform } from "../types";

const emit = defineEmits<{
  add: [platform: Platform, channel: string, useGpu: boolean];
}>();

const platform = ref<Platform>("twitch");
const channel = ref("");
const useGpu = ref(false);

function submit() {
  const name = channel.value.trim().replace(/^https?:\/\/(www\.)?(twitch\.tv|youtube\.com)\//, "");
  if (!name) return;
  emit("add", platform.value, name, useGpu.value);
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
    <label class="gpu-toggle" title="Option A: real GPU-hardware-decoded video via a native overlay window, instead of the default software-render pipeline">
      <input type="checkbox" v-model="useGpu" />
      GPU (experimental)
    </label>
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

.gpu-toggle {
  display: flex;
  align-items: center;
  gap: 4px;
  color: #aaa;
  font-size: 0.85em;
  white-space: nowrap;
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
