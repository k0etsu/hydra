<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { debugText, formatTime, inAdBreak, isVod, tileLabel, type TileState } from "../types";
import GpuVideo from "./GpuVideo.vue";
import SwVideo from "./SwVideo.vue";
import TileControls from "./TileControls.vue";
import PlaybackOverlay from "./PlaybackOverlay.vue";
import Timeline from "./Timeline.vue";
import { useIdle } from "../useIdle";
import { formatUptime, now } from "../uptime";
import { isRecording, isVideoLink } from "../links";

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
}>();

// Resting the pointer hides it and the hover bar (see useIdle.ts).
const { idle, wake, leave } = useIdle(() => props.tile.status === "playing");

const adBreak = computed(() => (props.tile.status === "playing" || props.tile.status === "loading") && inAdBreak(props.tile));

// A video's thumbnail, until it first plays or skips: mpv may not have
// drawn anything yet. The next one is tried if one fails, or is YouTube's
// placeholder for a size the video doesn't have.
const posterTry = ref(0);
watch(() => props.tile.poster, () => (posterTry.value = 0));
const poster = computed(() => {
  const { tile } = props;
  const showing = (tile.status === "loading" || tile.status === "playing") && !tile.started && tile.live !== true;
  return showing ? tile.poster?.[posterTry.value] : undefined;
});
function posterLoaded(e: Event) {
  if ((e.target as HTMLImageElement).naturalWidth <= 120) posterTry.value++;
}

// Scrolling over the tile: 2% per notch, up is louder.
/** When a scheduled stream starts: the time today, else the day too, and
 * the year if it isn't this one. */
function formatStart(at: number): string {
  const [start, today] = [new Date(at), new Date()];
  const time = { hour: "numeric", minute: "2-digit" } as const;
  if (start.toDateString() === today.toDateString()) return start.toLocaleTimeString(undefined, time);
  const year = start.getFullYear() === today.getFullYear() ? {} : ({ year: "numeric" } as const);
  return start.toLocaleString(undefined, { month: "short", day: "numeric", ...year, ...time });
}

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
    <GpuVideo v-if="tile.renderer === 'gpu'" :id="tile.id" />
    <SwVideo v-else-if="tile.renderer === 'sw'" :id="tile.id" />
    <Transition name="poster">
      <img v-if="poster" :key="poster" class="poster" :src="poster" alt="" @load="posterLoaded" @error="posterTry++" />
    </Transition>

    <div v-if="adBreak" class="tile-overlay ad">
      <span class="headline">Ad break</span>
      <span class="detail">
        Hydra skips Twitch's ads.
        {{ tile.adBreak?.seconds ? `The stream is back in about ${formatTime(tile.adBreak.seconds)}.` : "The stream is back when they're over." }}
      </span>
    </div>
    <div
      v-else-if="tile.status !== 'playing'"
      class="tile-overlay"
      :class="[tile.status, { pictured: tile.status === 'offline' && tile.thumbnail }]"
      :style="
        tile.status === 'offline' && tile.thumbnail
          ? { backgroundImage: `linear-gradient(rgba(0, 0, 0, 0.5), rgba(0, 0, 0, 0.5)), url(${JSON.stringify(tile.thumbnail)})` }
          : undefined
      "
    >
      <span v-if="tile.status === 'loading'">Loading {{ tileLabel(tile) }}…</span>
      <template v-else-if="tile.status === 'reconnecting'">
        <span>Reconnecting…</span>
        <span v-if="tile.errorMessage" class="detail">{{ tile.errorMessage }}</span>
        <span v-if="tile.nextCheckAt" class="detail">Trying again at {{ formatStart(tile.nextCheckAt) }}</span>
      </template>
      <template v-else-if="tile.status === 'offline'">
        <img v-if="!tile.thumbnail && tile.avatar" class="avatar" :src="tile.avatar" alt="" />
        <span class="headline">{{ tile.errorMessage }}</span>
        <span class="detail">
          <template v-if="tile.scheduledAt">
            {{ isVideoLink(tile) ? "" : "Next stream " }}{{ formatStart(tile.scheduledAt) }} ·
          </template>
          <template v-if="tile.nextCheckAt">Checking again at {{ formatStart(tile.nextCheckAt) }}</template>
          <template v-else>Checking every minute</template>
        </span>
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
      </span>
      <span v-if="isVod(tile)" class="tile-time">{{ formatTime(tile.position ?? 0) }} / {{ formatTime(tile.duration ?? 0) }}</span>
      <span
        v-else-if="tile.live && tile.startedAt && tile.status === 'playing'"
        class="tile-time tile-uptime"
        :title="`Live since ${new Date(tile.startedAt).toLocaleString()}`"
        >{{ formatUptime((now - tile.startedAt) / 1000) }}</span
      >
      <TileControls
        :favorite="favorite"
        :no-favorite="isRecording(tile)"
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
  border: 2px solid transparent;
  border-radius: 4px;
  overflow: hidden;
  min-width: 0;
  min-height: 0;
}

.tile.focused {
  border-color: #6a5cff;
}

/* Letterboxed like the video, which fades in from below it. */
.poster {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: contain;
  background: #000;
  pointer-events: none;
}

.poster-leave-active {
  transition: opacity 0.4s ease-out;
}

.poster-leave-to {
  opacity: 0;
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

/* Gone offline / ended / ads: fade the frozen last frame well back. */
.tile-overlay.offline,
.tile-overlay.ended,
.tile-overlay.ad {
  background: rgba(0, 0, 0, 0.75);
  animation: fade-in 0.8s ease-out;
}

/* An offline channel's own picture, when it has no other. */
.avatar {
  width: min(96px, 30%);
  aspect-ratio: 1;
  margin-bottom: 6px;
  border-radius: 50%;
  object-fit: cover;
}

/* The offline picture (thumbnail in types.ts), darkened under the text,
   and letterboxed like the video. */
.tile-overlay.pictured {
  background-size: auto, contain;
  background-repeat: no-repeat;
  background-position: center;
  background-color: #000;
  text-shadow: 0 1px 3px rgba(0, 0, 0, 0.9);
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
  /* In 5 steps, about 30 a second, rather than a frame at the monitor's
     rate (144 Hz and up): the pointer crossing tiles fades two bars at a
     time, and this took 60% less of the page's GPU time. It still reads as
     a fade. */
  transition: opacity 0.15s steps(5);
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

/* Debug info (Settings), on hover. */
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
  transition: opacity 0.15s steps(5);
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

/* A video's position and length, or how long a stream has been live, by
   the volume slider. */
.tile-time {
  flex: none;
  margin-right: 4px;
  color: #fff;
  font-size: 0.8em;
  opacity: 0.85;
  font-variant-numeric: tabular-nums;
}
</style>
