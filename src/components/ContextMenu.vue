<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";

export interface MenuItem {
  label: string;
  // Shortcut shown on the right.
  keys?: string;
  // Starts a new group (a divider above it).
  divider?: boolean;
  // One of several choices: a tick if it's the current one.
  chosen?: boolean;
  // Opens these in a menu of their own beside it instead of doing something.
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

// The choices of one item, beside it: to the right, or to the left if
// there's no room.
const subRef = ref<HTMLElement | null>(null);
const openLabel = ref<string | null>(null);
const subPos = ref({ x: 0, y: 0 });
const choices = computed(() => props.items.find((i) => i.choices && i.label === openLabel.value)?.choices ?? null);

async function fit() {
  await nextTick();
  const { width, height } = menuRef.value!.getBoundingClientRect();
  pos.value = {
    x: Math.max(4, Math.min(props.x, window.innerWidth - width - 4)),
    y: Math.max(4, Math.min(props.y, window.innerHeight - height - 4)),
  };
}

async function openChoices(item: MenuItem, button: HTMLElement) {
  if (openLabel.value === item.label) return;
  openLabel.value = item.label;
  await nextTick();
  const by = button.getBoundingClientRect();
  const { width, height } = subRef.value!.getBoundingClientRect();
  const right = by.right + 2;
  subPos.value = {
    x: right + width <= window.innerWidth - 4 ? right : Math.max(4, by.left - width - 2),
    // Its first choice level with the item.
    y: Math.max(4, Math.min(by.top - 5, window.innerHeight - height - 4)),
  };
}

function hover(item: MenuItem, e: MouseEvent) {
  if (item.choices) void openChoices(item, e.currentTarget as HTMLElement);
  else openLabel.value = null;
}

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

function choose(item: MenuItem, e: MouseEvent) {
  if (item.choices) return void openChoices(item, e.currentTarget as HTMLElement);
  close();
  item.run?.();
}
</script>

<template>
  <div class="layer" @pointerdown="layerDown" @click="close" @wheel.passive="close"></div>
  <div ref="menuRef" class="menu" role="menu" :style="{ left: `${pos.x}px`, top: `${pos.y}px` }">
    <template v-for="item in items" :key="item.label">
      <div v-if="item.divider" class="divider"></div>
      <button
        role="menuitem"
        :class="{ open: item.label === openLabel }"
        :aria-haspopup="item.choices ? 'menu' : undefined"
        @click="choose(item, $event)"
        @mouseenter="hover(item, $event)"
      >
        <span><span v-if="item.chosen !== undefined" class="tick">{{ item.chosen ? "✓" : "" }}</span>{{ item.label }}</span>
        <span v-if="item.keys || item.choices" class="keys">{{ item.keys ?? "›" }}</span>
      </button>
    </template>
  </div>
  <div v-if="choices" ref="subRef" class="menu" role="menu" :style="{ left: `${subPos.x}px`, top: `${subPos.y}px` }">
    <button v-for="item in choices" :key="item.label" role="menuitem" @click="choose(item, $event)">
      <span><span v-if="item.chosen !== undefined" class="tick">{{ item.chosen ? "✓" : "" }}</span>{{ item.label }}</span>
    </button>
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
button.open,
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
