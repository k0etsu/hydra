<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

export interface MenuItem {
  label: string;
  // Shortcut shown on the right.
  keys?: string;
  // Starts a new group (a divider above it).
  divider?: boolean;
  // One of several choices: a tick if it's the current one.
  chosen?: boolean;
  // Opens these in the menu's place instead of doing something.
  choices?: MenuItem[];
  run?: () => void;
}

// A tile's right-click menu, at the pointer. The invisible layer behind it
// takes the click that dismisses it, so that click doesn't also select or
// pause the tile underneath. Esc is handled in App.vue.
const props = defineProps<{ x: number; y: number; items: MenuItem[] }>();
const emit = defineEmits<{ close: [] }>();

const menuRef = ref<HTMLElement | null>(null);
const pos = ref({ x: props.x, y: props.y });
const openLabel = ref<string | null>(null);
const shown = computed<MenuItem[]>(() => {
  const open = props.items.find((i) => i.choices && i.label === openLabel.value);
  return open?.choices ?? props.items;
});

async function fit() {
  await nextTick();
  const { width, height } = menuRef.value!.getBoundingClientRect();
  pos.value = {
    x: Math.max(4, Math.min(props.x, window.innerWidth - width - 4)),
    y: Math.max(4, Math.min(props.y, window.innerHeight - height - 4)),
  };
}
watch(openLabel, fit);

onMounted(() => {
  void fit();
  window.addEventListener("blur", close);
  window.addEventListener("resize", close);
});
onBeforeUnmount(() => {
  window.removeEventListener("blur", close);
  window.removeEventListener("resize", close);
});

function close() {
  emit("close");
}

// A right-click elsewhere: get out of the way right here, so the menu event
// that follows lands on the tile below and opens that tile's menu.
function layerDown(e: PointerEvent) {
  if (e.button === 2) close();
}

function choose(item: MenuItem) {
  if (item.choices) {
    openLabel.value = item.label;
    return;
  }
  close();
  item.run?.();
}
</script>

<template>
  <div class="layer" @pointerdown="layerDown" @click="close" @wheel.passive="close"></div>
  <div ref="menuRef" class="menu" role="menu" :style="{ left: `${pos.x}px`, top: `${pos.y}px` }">
    <template v-for="item in shown" :key="item.label">
      <div v-if="item.divider" class="divider"></div>
      <button role="menuitem" @click="choose(item)">
        <span><span v-if="item.chosen !== undefined" class="tick">{{ item.chosen ? "✓" : "" }}</span>{{ item.label }}</span>
        <span v-if="item.keys || item.choices" class="keys">{{ item.keys ?? "›" }}</span>
      </button>
    </template>
  </div>
</template>

<style scoped>
.layer {
  position: fixed;
  inset: 0;
  z-index: 90;
  /* Over the title bar too, instead of dragging the window. */
  app-region: no-drag;
}

.menu {
  position: fixed;
  z-index: 91;
  min-width: 210px;
  max-height: calc(100% - 8px);
  overflow-y: auto;
  padding: 4px;
  border: 1px solid #3a3a3a;
  border-radius: 8px;
  background: #1f1f1f;
  box-shadow: 0 8px 28px rgba(0, 0, 0, 0.6);
  font-size: 13px;
  user-select: none;
  app-region: no-drag;
}

button {
  display: flex;
  justify-content: space-between;
  gap: 24px;
  width: 100%;
  padding: 6px 10px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: #eee;
  font: inherit;
  text-align: left;
  white-space: nowrap;
  cursor: default;
}

button:hover,
button:focus-visible {
  outline: none;
  background: rgba(255, 255, 255, 0.1);
}

.keys {
  color: #8a8a8a;
}

.tick {
  display: inline-block;
  width: 1.4em;
}

.divider {
  height: 1px;
  margin: 4px 6px;
  background: #333;
}
</style>
