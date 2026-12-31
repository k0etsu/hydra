<script setup lang="ts">
import Modal from "./Modal.vue";

// "?" toggles this (App.vue); also opened from Settings. Keep in sync with
// onKeydown in useShortcuts.ts and the shortcuts table in the README.
const emit = defineEmits<{ close: [] }>();

const groups: { title: string; note?: string; items: { keys: string[]; action: string }[] }[] = [
  {
    title: "Selected tile",
    note: "Click a tile to select it.",
    items: [
      { keys: ["M"], action: "Mute or unmute" },
      { keys: ["C"], action: "Audio compressor on or off" },
      { keys: ["T"], action: "Its Twitch or YouTube chat in a panel at the right, from Chatterino; T again hides it" },
      { keys: ["Shift", "T"], action: "Chatterino's /watching split follows as you select tiles; again stops" },
      { keys: ["F"], action: "Fullscreen, or back" },
      { keys: ["D"], action: "Fill the window, or back" },
      { keys: ["Ctrl", "Arrows"], action: "Select the next tile that way (one big tile: ← → bring in the next)" },
      { keys: ["Ctrl", "Shift", "Arrows"], action: "Move it that way, swapping places" },
    ],
  },
  {
    title: "Videos",
    note: "On a selected video (VOD), not a live stream.",
    items: [
      { keys: ["Space"], action: "Pause or play" },
      { keys: ["←", "→"], action: "Skip back or forward 5 s" },
      { keys: ["↓", "↑"], action: "Skip back or forward 60 s" },
    ],
  },
  {
    title: "Mouse",
    items: [
      { keys: ["Click"], action: "Select a tile and hear only it" },
      { keys: ["Click"], action: "A paused video: select and play it; a selected one: pause or play" },
      { keys: ["Right-click"], action: "A tile's menu" },
      { keys: ["Scroll"], action: "Over a tile: volume ±2%" },
      { keys: ["Drag"], action: "A tile onto another: swap them" },
      { keys: ["Drag"], action: "A link from your browser: add it" },
      { keys: ["Shift", "Drag"], action: "A link onto a tile (or into its middle): play it there" },
      { keys: ["Double-click"], action: "The title bar: maximize or restore" },
    ],
  },
  {
    title: "App",
    items: [
      { keys: ["/"], action: "Go to the add box (also Ctrl+L)" },
      { keys: ["Ctrl", "V"], action: "Add the pasted link or @handle" },
      { keys: ["S"], action: "The selected tile big, the rest along the bottom, or back" },
      { keys: ["?"], action: "Show or hide this panel" },
      { keys: ["Esc"], action: "Leave fullscreen or the filled window, close a panel, or deselect and mute all" },
    ],
  },
];
</script>

<template>
  <Modal title="Keyboard shortcuts" :width="440" @close="emit('close')">
    <template v-for="group in groups" :key="group.title">
      <h3>{{ group.title }}</h3>
      <p v-if="group.note" class="note">{{ group.note }}</p>
      <dl>
        <template v-for="item in group.items" :key="item.action">
          <dt>
            <kbd v-for="key in item.keys" :key="key">{{ key }}</kbd>
          </dt>
          <dd>{{ item.action }}</dd>
        </template>
      </dl>
    </template>
  </Modal>
</template>

<style scoped>
.note {
  margin: -2px 0 6px 2px;
  font-size: 12px;
  color: #999;
}

dl {
  display: grid;
  grid-template-columns: 104px 1fr;
  align-items: center;
  gap: 7px 14px;
  margin: 0 0 4px 2px;
}

dt {
  display: flex;
  gap: 4px;
}

dd {
  margin: 0;
  color: #ddd;
}

kbd {
  display: inline-block;
  min-width: 22px;
  padding: 1px 6px;
  border: 1px solid #555;
  border-bottom-width: 2px;
  border-radius: 4px;
  background: #2a2a2a;
  color: #f2f2f2;
  font-family: inherit;
  font-size: 12px;
  line-height: 18px;
  text-align: center;
  white-space: nowrap;
}
</style>
