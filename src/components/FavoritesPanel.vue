<script setup lang="ts">
import { computed } from "vue";
import type { Favorite } from "../types";
import { favoriteKey, type LiveState } from "../useFavorites";

const props = defineProps<{
  favorites: Favorite[];
  live: Map<string, LiveState>;
  // favoriteKey()s of channels already open in a tile.
  openKeys: Set<string>;
  // Debug info on tiles (renderer and decoder).
  debug: boolean;
}>();
const emit = defineEmits<{
  open: [favorite: Favorite];
  remove: [favorite: Favorite];
  refresh: [];
  "update:debug": [on: boolean];
}>();

const ORDER: Record<LiveState["status"], number> = { live: 0, checking: 1, unknown: 2, offline: 3 };

// Live first, then alphabetical.
const rows = computed(() =>
  props.favorites
    .map((f) => {
      const key = favoriteKey(f);
      return { f, key, state: props.live.get(key) ?? { status: "unknown" as const }, isOpen: props.openKeys.has(key) };
    })
    .sort(
      (a, b) =>
        ORDER[a.state.status] - ORDER[b.state.status] ||
        (a.f.name ?? a.f.channel).localeCompare(b.f.name ?? b.f.channel)
    )
);

const STATUS_LABEL: Record<LiveState["status"], string> = {
  live: "Live",
  offline: "Offline",
  checking: "Checking…",
  unknown: "Couldn't check",
};
</script>

<template>
  <aside class="favorites">
    <header>
      <span>Favorites</span>
      <button title="Check who's live" @click="emit('refresh')">⟳</button>
    </header>
    <p v-if="favorites.length === 0" class="empty">Hover a tile and click ♡ to save its channel here.</p>
    <ul v-else>
      <li
        v-for="row in rows"
        :key="row.key"
        :class="{ open: row.isOpen }"
        :title="row.isOpen ? 'Already open' : 'Open'"
        @click="emit('open', row.f)"
      >
        <span class="dot" :class="row.state.status" :title="STATUS_LABEL[row.state.status]"></span>
        <span class="text">
          <span class="name">{{ row.f.name ?? row.f.channel }}</span>
          <span class="sub">
            <template v-if="row.isOpen">Open · </template>
            {{ row.state.status === "live" && row.state.title ? row.state.title : STATUS_LABEL[row.state.status] }}
          </span>
        </span>
        <span class="platform">{{ row.f.platform === "twitch" ? "Twitch" : "YouTube" }}</span>
        <button class="remove" title="Remove from favorites" @click.stop="emit('remove', row.f)">✕</button>
      </li>
    </ul>
    <footer>
      <label title="Show each tile's renderer and decoder when hovering it">
        <input type="checkbox" :checked="debug" @change="emit('update:debug', ($event.target as HTMLInputElement).checked)" />
        Show debug info
      </label>
    </footer>
  </aside>
</template>

<style scoped>
.favorites {
  position: absolute;
  top: 0;
  left: 0;
  bottom: 0;
  width: 300px;
  z-index: 10;
  display: flex;
  flex-direction: column;
  background: #1a1a1a;
  border-right: 1px solid #333;
  box-shadow: 4px 0 16px rgba(0, 0, 0, 0.5);
}

header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 12px;
  font-weight: 600;
  border-bottom: 1px solid #333;
}

button {
  background: rgba(255, 255, 255, 0.1);
  border: none;
  color: #fff;
  border-radius: 3px;
  padding: 2px 6px;
  cursor: pointer;
}

button:hover {
  background: rgba(255, 255, 255, 0.25);
}

.empty {
  padding: 12px;
  color: #888;
  font-size: 0.9em;
}

ul {
  list-style: none;
  margin: 0;
  padding: 4px 0;
  overflow-y: auto;
}

footer {
  margin-top: auto;
  padding: 8px 12px;
  border-top: 1px solid #333;
  font-size: 0.85em;
  color: #aaa;
}

footer label {
  display: flex;
  align-items: center;
  gap: 6px;
  cursor: pointer;
}

li {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 12px;
  cursor: pointer;
}

li:hover {
  background: #262626;
}

li.open {
  opacity: 0.6;
}

.dot {
  flex: none;
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: #555;
}

.dot.live {
  background: #e5484d;
  box-shadow: 0 0 6px #e5484d;
}

.dot.checking {
  background: #888;
  animation: pulse 1s ease-in-out infinite alternate;
}

.dot.unknown {
  background: transparent;
  border: 1px solid #666;
}

@keyframes pulse {
  to {
    opacity: 0.3;
  }
}

.text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
}

.name,
.sub {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sub {
  font-size: 0.8em;
  color: #999;
}

.platform {
  flex: none;
  font-size: 0.7em;
  color: #777;
}

.remove {
  visibility: hidden;
}

li:hover .remove {
  visibility: visible;
}
</style>
