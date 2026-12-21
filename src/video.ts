import { invoke, onWindowChange } from "./bridge";
import { logError, tell } from "./log";

// How a tile's video gets into its place in the page, for each renderer.

// ─── GPU (GpuVideo.vue) ─────────────────────────────────────────────────────
// The host shows the video below the page, which is see-through there. The
// page only has to say where.

interface PlacedVideo {
  el: HTMLElement;
  /** The last size sent. */
  size?: { width: number; height: number };
  // One call at a time, so a window being resized doesn't queue up outdated
  // places. If it moves meanwhile, the latest place is sent afterwards.
  sending: boolean;
  again: boolean;
}

const placed = new Map<string, PlacedVideo>();

/** Keeps a tile's video where `el` is, until the returned function is called. */
export function placeVideo(id: string, el: HTMLElement): () => void {
  placed.set(id, { el, sending: false, again: false });
  const observer = new ResizeObserver(() => void sendPlace(id));
  observer.observe(el);
  void sendPlace(id);
  return () => {
    observer.disconnect();
    placed.delete(id);
  };
}

/** For moves that don't resize the element, which it can't notice itself. */
export function placeAllVideos() {
  for (const id of placed.keys()) void sendPlace(id);
}
onWindowChange(placeAllVideos);

async function sendPlace(id: string) {
  const video = placed.get(id);
  if (!video) return;
  if (video.sending) {
    video.again = true;
    return;
  }
  const rect = video.el.getBoundingClientRect();
  let place: { x: number; y: number; width: number; height: number };
  if (rect.width < 1 || rect.height < 1) {
    // Hidden (another tile is fullscreen), which the video doesn't follow by
    // itself: park it far outside, at the same size so it isn't redrawn.
    if (!video.size) return;
    place = { x: -100_000, y: -100_000, ...video.size };
  } else {
    const scale = window.devicePixelRatio;
    const x = Math.round(rect.left * scale);
    const y = Math.round(rect.top * scale);
    video.size = { width: Math.round(rect.right * scale) - x, height: Math.round(rect.bottom * scale) - y };
    place = { x, y, ...video.size };
  }
  video.sending = true;
  await tell("set_gpu_bounds", { tileId: id, ...place });
  video.sending = false;
  if (video.again) {
    video.again = false;
    void sendPlace(id);
  }
}

// ─── Software (SwVideo.vue) ─────────────────────────────────────────────────
// The host sends every frame, and the next one once this one is painted.

export interface Frame {
  width: number;
  height: number;
  /** RGBA, as base64. */
  data: string;
}

const painters = new Map<string, (frame: Frame) => void>();

/** Has `paint` called with a tile's frames, until the returned function is
 * called. */
export function onFrames(id: string, paint: (frame: Frame) => void): () => void {
  painters.set(id, paint);
  return () => painters.delete(id);
}

export function showFrame(id: string, frame: Frame) {
  const paint = painters.get(id);
  if (!paint) return;
  try {
    paint(frame);
  } catch (e) {
    logError("painting a frame failed", e);
  }
  invoke("frame_consumed", { tileId: id }).catch(() => {}); // the tile is gone
}
