<script setup lang="ts">
// Frame shared by Hydra's dialogs (Settings, Keyboard shortcuts): dimmed
// backdrop, title and ✕. A click on the backdrop closes it; Esc is handled
// in App.vue.
defineProps<{ title: string; width?: number }>();
const emit = defineEmits<{ close: [] }>();
</script>

<template>
  <div class="backdrop" @pointerdown.self="emit('close')">
    <section class="dialog" role="dialog" :aria-label="title" :style="{ width: `min(${width ?? 480}px, calc(100% - 32px))` }">
      <header>
        <h2>{{ title }}</h2>
        <button class="close" title="Close (Esc)" @click="emit('close')">
          <svg viewBox="0 0 10 10"><path d="M0 0l10 10M10 0L0 10" /></svg>
        </button>
      </header>
      <div class="body">
        <slot />
      </div>
    </section>
  </div>
</template>

<style scoped>
.backdrop {
  position: fixed;
  inset: 0;
  z-index: 100;
  display: flex;
  align-items: center;
  justify-content: center;
  background: rgba(0, 0, 0, 0.6);
}

.dialog {
  max-height: calc(100% - 32px);
  display: flex;
  flex-direction: column;
  background: #1c1c1c;
  border: 1px solid #333;
  border-radius: 10px;
  box-shadow: 0 16px 48px rgba(0, 0, 0, 0.6);
  color: #e8e8e8;
  font-size: 14px;
}

header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 14px 14px 10px 20px;
}

h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
}

.close {
  width: 30px;
  height: 30px;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: #ccc;
  cursor: pointer;
}

.close:hover {
  background: rgba(255, 255, 255, 0.08);
}

.close svg {
  width: 10px;
  height: 10px;
  stroke: currentColor;
  stroke-width: 1.2;
}

.body {
  overflow-y: auto;
  padding: 0 20px 20px;
}

/* Section headings, for whatever the dialog puts in its body. */
.body :slotted(h3) {
  margin: 14px 0 6px 2px;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: #8a8a8a;
}

.body :slotted(h3:first-child) {
  margin-top: 4px;
}
</style>
