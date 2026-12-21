<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from "vue";
import { debugText, formatTime, isVod, tileLabel, type TileState } from "../types";
import TileControls from "./TileControls.vue";
import PlaybackOverlay from "./PlaybackOverlay.vue";
import Timeline from "./Timeline.vue";
import { useIdle } from "../useIdle";
import type { FramePayload } from "../useTiles";

// favorite: null while the tile's channel isn't known yet (a YouTube video
// link, until mpv reports its channel) — see favoriteFor in useFavorites.ts.
const props = defineProps<{ tile: TileState; favorite: boolean | null; selected: boolean; debug: boolean }>();
const emit = defineEmits<{
  remove: [id: string];
  reload: [id: string];
  focus: [id: string];
  toggleMute: [id: string];
  play: [id: string];
  seekTo: [id: string, seconds: number];
  toggleFavorite: [id: string];
  volume: [id: string, level: number];
  resize: [id: string, width: number, height: number];
  frameConsumed: [id: string];
  registerFrameHandler: [id: string, cb: (frame: FramePayload) => void];
}>();

// Resting the pointer hides it and the hover bar (see useIdle.ts).
const { idle, wake, leave } = useIdle(() => props.tile.status === "playing");

const canvasRef = ref<HTMLCanvasElement | null>(null);
let ctx: CanvasRenderingContext2D | null = null;
let resizeObserver: ResizeObserver | null = null;

// Reverted JPEG decoding (createImageBitmap) — the encoder-side CPU cost
// (pure-Rust, no system libjpeg-turbo available) made playback worse, not
// better, on top of an already CPU-constrained decode pipeline. Back to raw
// RGBA; see the matching revert note in mpv.rs's encode_frame.
//
// Base64 decode is new with the Option B IPC bridge (bridge.ts/host.rs):
// WebView2's PostWebMessageAsJson can only carry JSON, not a raw binary
// buffer like Tauri's old Channel<Response> did — known CPU cost regression,
// see the matching note in mpv.rs's encode_frame.
//
// The naive atob()+charCodeAt loop below is a classic JS perf trap: atob()
// itself is native, but the subsequent per-byte JS loop is not, and its cost
// scales with pixel count — exactly why playback got choppier as tiles got
// bigger (fewer tiles / larger window). WebView2's Chromium is new enough to
// have the native Uint8Array.fromBase64 (decodes in native code, no JS loop
// at all); fall back to the manual loop only if it's ever unavailable.
const hasNativeBase64 = typeof (Uint8Array as unknown as { fromBase64?: unknown }).fromBase64 === "function";

function decodeBase64ToBytes(data: string): Uint8ClampedArray<ArrayBuffer> {
  if (hasNativeBase64) {
    const bytes = (Uint8Array as unknown as { fromBase64: (s: string) => Uint8Array }).fromBase64(data);
    const pixels = new Uint8ClampedArray(bytes.length);
    pixels.set(bytes); // bulk memcpy, not an element-wise JS loop
    return pixels;
  }
  const binary = atob(data);
  const bytes = new Uint8ClampedArray(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

function paintFrame(frame: FramePayload) {
  const { width, height, data } = frame;
  const pixels = decodeBase64ToBytes(data);

  const canvas = canvasRef.value;
  if (!canvas || !ctx) return;
  if (canvas.width !== width) canvas.width = width;
  if (canvas.height !== height) canvas.height = height;
  ctx.putImageData(new ImageData(pixels, width, height), 0, 0);
  emit("frameConsumed", props.tile.id);
}

onMounted(() => {
  ctx = canvasRef.value?.getContext("2d") ?? null;
  emit("registerFrameHandler", props.tile.id, paintFrame);

  const container = canvasRef.value?.parentElement;
  if (container) {
    resizeObserver = new ResizeObserver((entries) => {
      const { width, height } = entries[0].contentRect;
      emit("resize", props.tile.id, Math.round(width), Math.round(height));
    });
    resizeObserver.observe(container);
  }
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
});


// Scrolling over the tile: 2% per notch, up is louder.
function onWheel(e: WheelEvent) {
  wake(e);
  if (e.deltaY === 0) return;
  emit("volume", props.tile.id, props.tile.volume + (e.deltaY < 0 ? 2 : -2));
}
</script>

<template>
  <div
    class="tile"
    :class="{ focused: selected, idle }"
    @click="emit('focus', tile.id)"
    @wheel.prevent="onWheel"
    @pointermove="wake"
    @pointerdown="wake"
    @pointerleave="leave"
  >
    <canvas ref="canvasRef" class="tile-canvas"></canvas>

    <div v-if="tile.status !== 'playing'" class="tile-overlay" :class="tile.status">
      <span v-if="tile.status === 'loading'">Loading {{ tileLabel(tile) }}…</span>
      <template v-else-if="tile.status === 'reconnecting'">
        <span>Reconnecting…</span>
        <span v-if="tile.errorMessage" class="detail">{{ tile.errorMessage }}</span>
      </template>
      <template v-else-if="tile.status === 'offline'">
        <span class="headline">{{ tile.errorMessage }}</span>
        <span class="detail">Checking every minute</span>
      </template>
      <template v-else-if="tile.status === 'ended'">
        <span class="headline">{{ tile.errorMessage }}</span>
        <span class="detail">Reload to watch again</span>
      </template>
      <template v-else-if="tile.status === 'error'">
        <span class="headline">{{ tileLabel(tile) }}</span>
        <span class="detail">{{ tile.errorMessage }}</span>
      </template>
    </div>

    <PlaybackOverlay :tile="tile" @play="emit('play', tile.id)" />

    <div v-if="debug" class="debug-info">{{ debugText(tile) }}</div>

    <div class="tile-bar" :class="{ video: isVod(tile) }" @click.stop>
      <span class="tile-label">
        <span class="tile-name">{{ tileLabel(tile) }}</span>
        <span v-if="tile.title" class="tile-title" :title="tile.title">{{ tile.title }}</span>
        <span v-if="isVod(tile)" class="tile-time">{{ formatTime(tile.position ?? 0) }} / {{ formatTime(tile.duration ?? 0) }}</span>
      </span>
      <TileControls
        :favorite="favorite"
        :muted="tile.muted"
        :volume="tile.volume"
        :compressor="tile.compressor"
        @volume="(level) => emit('volume', tile.id, level)"
        @favorite="emit('toggleFavorite', tile.id)"
        @mute="emit('toggleMute', tile.id)"
        @reload="emit('reload', tile.id)"
        @remove="emit('remove', tile.id)"
      />
    </div>

    <Timeline :tile="tile" @seek="(seconds) => emit('seekTo', tile.id, seconds)" />
  </div>
</template>

<style scoped>
.tile {
  position: relative;
  background: #000;
  border: 2px solid transparent;
  border-radius: 4px;
  overflow: hidden;
  min-width: 0;
  min-height: 0;
}

.tile.focused {
  border-color: #6a5cff;
}

.tile-canvas {
  width: 100%;
  height: 100%;
  display: block;
  object-fit: contain;
  background: #111;
}

.tile-overlay {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
  align-items: center;
  justify-content: center;
  text-align: center;
  padding: 0 12px;
  color: #eee;
  background: rgba(0, 0, 0, 0.55);
  font-size: 0.9em;
  pointer-events: none;
}

/* Gone offline / ended: fade the frozen last frame well back. */
.tile-overlay.offline,
.tile-overlay.ended {
  background: rgba(0, 0, 0, 0.75);
  animation: fade-in 0.8s ease-out;
}

.headline {
  font-size: 1.15em;
  font-weight: 600;
}

.detail {
  font-size: 0.85em;
  opacity: 0.7;
}

@keyframes fade-in {
  from {
    opacity: 0;
  }
}

.tile-bar {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 6px;
  background: linear-gradient(transparent, rgba(0, 0, 0, 0.7));
  opacity: 0;
  transition: opacity 0.15s;
}

/* Room for the timeline (Timeline.vue). */
.tile-bar.video {
  padding-bottom: 13px;
}

.tile:hover :deep(.length) {
  opacity: 0;
}

.tile:hover .tile-bar,
.tile:hover .debug-info {
  opacity: 1;
}

/* Pointer resting on the tile (useIdle.ts): the host hides the pointer,
   this hides the hover bar. */
.tile.idle .tile-bar,
.tile.idle .debug-info {
  opacity: 0;
}

/* Debug info (sidebar checkbox): renderer and decoder, on hover. */
.debug-info {
  position: absolute;
  top: 6px;
  left: 6px;
  padding: 2px 6px;
  border-radius: 3px;
  background: rgba(0, 0, 0, 0.7);
  color: #ddd;
  font: 0.7em ui-monospace, Consolas, monospace;
  pointer-events: none;
  opacity: 0;
  transition: opacity 0.15s;
}

.tile-label {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  color: #fff;
  font-size: 0.8em;
}

.tile-name,
.tile-title {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tile-title {
  font-size: 0.85em;
  opacity: 0.75;
}

.tile-time {
  font-size: 0.8em;
  opacity: 0.75;
  font-variant-numeric: tabular-nums;
}
</style>
