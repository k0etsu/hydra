<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { tell } from "../log";
import { onFrames, type Frame } from "../video";

// Paints a software-rendered video, frame by frame (video.ts).
const props = defineProps<{ id: string }>();
const canvas = ref<HTMLCanvasElement | null>(null);
let ctx: CanvasRenderingContext2D | null = null;
let stop = () => {};

const observer = new ResizeObserver(([entry]) => {
  const { width, height } = entry.contentRect;
  void tell("resize_tile", { tileId: props.id, width: Math.round(width), height: Math.round(height) });
});

// Uint8Array.fromBase64 is too new for TypeScript's types. Decoding in a loop
// takes far longer, the more so the bigger the tile.
const { fromBase64 } = Uint8Array as unknown as { fromBase64?: (data: string) => Uint8Array<ArrayBuffer> };

function decode(data: string): Uint8ClampedArray<ArrayBuffer> {
  if (fromBase64) return new Uint8ClampedArray(fromBase64.call(Uint8Array, data).buffer);
  return Uint8ClampedArray.from(atob(data), (c) => c.charCodeAt(0));
}

function paint({ width, height, data }: Frame) {
  if (!canvas.value || !ctx) return;
  if (canvas.value.width !== width) canvas.value.width = width;
  if (canvas.value.height !== height) canvas.value.height = height;
  ctx.putImageData(new ImageData(decode(data), width, height), 0, 0);
}

onMounted(() => {
  ctx = canvas.value!.getContext("2d");
  stop = onFrames(props.id, paint);
  observer.observe(canvas.value!);
});
onBeforeUnmount(() => {
  observer.disconnect();
  stop();
});
</script>

<template>
  <canvas ref="canvas"></canvas>
</template>

<style scoped>
canvas {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: contain;
  background: #111;
}
</style>
