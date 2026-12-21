<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { placeVideo } from "../video";

// Marks the place of a video that the host shows below the page (video.ts).
// Nothing in a tile may paint an opaque background here.
const props = defineProps<{ id: string }>();
const area = ref<HTMLElement | null>(null);
let stop = () => {};
onMounted(() => (stop = placeVideo(props.id, area.value!)));
onBeforeUnmount(() => stop());
</script>

<template>
  <div ref="area" class="video-area"></div>
</template>

<style scoped>
.video-area {
  width: 100%;
  height: 100%;
}
</style>
