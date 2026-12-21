import { log, logError } from "./log";
import { parseFailure } from "./failure";
import { reactive, ref, shallowReactive } from "vue";
import { invoke, Channel, onWindowChange, serializedSave } from "./bridge";
import { isVideoLink, volumeKey } from "./links";
import { pickHeight } from "./quality";
import { tileLabel, type PlayerEvent, type Platform, type TileState } from "./types";

// Frame payload shape over the bridge (see mpv.rs's encode_frame): unlike
// Tauri's old Channel<Response>, which could ship this as a raw binary
// buffer through wry's ipc:// protocol, WebView2's PostWebMessageAsJson only
// carries JSON — the pixel bytes are base64-encoded. Known regression, see
// the matching comment in mpv.rs.
export interface FramePayload {
  width: number;
  height: number;
  data: string;
}

interface TileChannels {
  frames: Channel<FramePayload>;
  events: Channel<PlayerEvent>;
  onFrame: (frame: FramePayload) => void;
}

const RECONNECT_BASE_DELAY_MS = 3000;
const RECONNECT_MAX_DELAY_MS = 30000;
const LOADING_TIMEOUT_MS = 15000;
const OFFLINE_RECHECK_MS = 60000;
// A playing tile whose position hasn't moved for this long has died quietly.
const STALL_MS = 20000;
// What a new mpv player starts at.
const PLAYER_START_VOLUME = 100;
// Matches volume-max in the players' mpv options.
const MAX_VOLUME = 150;

/** defaultVolume, maxHeight: for channels without their own (Settings).
 * settingsLoaded: resolves once that's known; tiles wait for it. */
export function useTiles(options: { defaultVolume: () => number; maxHeight: () => number; settingsLoaded: Promise<unknown> }) {
  const tiles = reactive<TileState[]>([]);
  // Non-reactive: holds live Channel objects + per-tile frame callback, keyed by tile id.
  const channels = shallowReactive(new Map<string, TileChannels>());
  // Watchdog: mpv can silently never fire FileLoaded or FileEnded (a stalled
  // network read with no error), so a tile stuck "loading" too long is
  // treated as failed and retried, same as an explicit FileEnded-while-loading.
  const loadingTimeouts = new Map<string, ReturnType<typeof setTimeout>>();
  // Consecutive-failure count per tile, for exponential reconnect backoff —
  // a persistently-stalling stream (bad CDN edge, offline channel) would
  // otherwise retry every few seconds forever, repeatedly adding a fresh
  // streamlink+mpv load on top of whatever else is already playing.
  const retryCounts = new Map<string, number>();
  // At most one pending automatic retry per tile. Without this, a manual
  // reload during a backoff wait left the old timer running too, and each
  // failing attempt scheduled another — the retries multiplied.
  const retryTimers = new Map<string, ReturnType<typeof setTimeout>>();

  function clearRetryTimer(id: string) {
    const t = retryTimers.get(id);
    if (t) {
      clearTimeout(t);
      retryTimers.delete(id);
    }
  }

  function scheduleRetry(id: string, delay: number) {
    clearRetryTimer(id);
    retryTimers.set(
      id,
      setTimeout(() => {
        retryTimers.delete(id);
        void reload(id, false);
      }, delay)
    );
  }

  /** The channel isn't live: say so, and quietly check again periodically
   * so the tile starts playing by itself once the stream goes live. */
  function markOffline(id: string) {
    const tile = findTile(id);
    if (!tile) return;
    clearLoadingTimeout(id);
    retryCounts.delete(id);
    if (tile.status !== "offline") log(`${tile.channel}: offline`);
    tile.status = "offline";
    tile.errorMessage = `${tileLabel(tile)} is offline`;
    scheduleRetry(id, OFFLINE_RECHECK_MS);
  }
  // GPU tiles: DOM elements whose rect each tile's composition visual is
  // placed over (registered by GpuTile.vue). At most one set_gpu_bounds
  // call per tile is in flight, so a window being resized doesn't queue up
  // outdated rects. Requests arriving meanwhile mark the tile dirty instead,
  // and the latest rect is sent once the in-flight call returns.
  const gpuElements = new Map<string, HTMLElement>();
  // Last size sent per GPU tile, reused when the tile is hidden (see
  // syncBounds) so hiding and showing it doesn't resize its video.
  const lastGpuSize = new Map<string, { width: number; height: number }>();
  // The outlined tile: the one last clicked. Separate from audio, so muting
  // it (M) keeps it selected and it can be unmuted again.
  const selectedId = ref<string | null>(null);
  const boundsInFlight = new Set<string>();
  const boundsDirty = new Set<string>();

  // Window resizes and DPI changes (pushed by host.rs) can move GPU tiles
  // without resizing them, which GpuTile.vue's ResizeObserver won't see.
  onWindowChange(() => syncAllBounds());

  function clearLoadingTimeout(id: string) {
    const t = loadingTimeouts.get(id);
    if (t) {
      clearTimeout(t);
      loadingTimeouts.delete(id);
    }
  }

  /** Schedules an automatic reconnect with exponential backoff (3s, 6s, 12s... capped at 30s). */
  function scheduleReconnect(id: string, reason = "") {
    const tile = findTile(id);
    if (!tile) return;
    clearLoadingTimeout(id);
    tile.status = "reconnecting";
    tile.errorMessage = reason || undefined;
    const attempt = (retryCounts.get(id) ?? 0) + 1;
    retryCounts.set(id, attempt);
    const delay = Math.min(RECONNECT_BASE_DELAY_MS * 2 ** (attempt - 1), RECONNECT_MAX_DELAY_MS);
    log(`${tile.channel}: reconnecting in ${delay / 1000}s (attempt ${attempt}) ${reason}`);
    scheduleRetry(id, delay);
  }

  /** Loading failed, or the stream broke off (see failure.ts). */
  function fail(id: string, error: unknown) {
    const tile = findTile(id);
    if (!tile) return;
    const { kind, message } = parseFailure(error);
    if (kind === "offline") {
      markOffline(id);
    } else if (kind === "fatal") {
      clearLoadingTimeout(id);
      clearRetryTimer(id);
      log(`${tile.channel}: gave up: ${message}`);
      tile.status = "error";
      tile.errorMessage = message;
    } else {
      scheduleReconnect(id, message);
    }
  }

  // When each playing tile's position last moved. A live stream can stop
  // without mpv noticing (its playlist simply no longer grows), so a position
  // that stands still means loading it again, which also finds out whether
  // the channel is still live. Only for tiles that have reported a position.
  const lastMoved = new Map<string, number>();
  setInterval(() => {
    for (const tile of tiles) {
      const moved = lastMoved.get(tile.id);
      if (tile.status !== "playing" || tile.paused || !moved || Date.now() - moved < STALL_MS) continue;
      log(`${tile.channel}: stalled at ${tile.position}s`);
      lastMoved.delete(tile.id);
      void reload(tile.id, false);
    }
  }, 5000);

  function findTile(id: string): TileState | undefined {
    return tiles.find((t) => t.id === id);
  }

  // Loaded once, before the first tile starts (see restore/addStream).
  let volumes: Promise<Map<string, number>> | null = null;
  function loadVolumes(): Promise<Map<string, number>> {
    volumes ??= invoke<Record<string, number>>("load_volumes")
      .then((v) => new Map(Object.entries(v ?? {})))
      .catch((e) => {
        logError("load_volumes failed", e);
        return new Map<string, number>();
      });
    return volumes;
  }
  const persistVolumes = serializedSave(async () =>
    invoke("save_volumes", { volumes: Object.fromEntries(await loadVolumes()) })
  );
  // Channels with the compressor on, same keys as volumes.
  let compressed: Promise<Set<string>> | null = null;
  function loadCompressed(): Promise<Set<string>> {
    compressed ??= invoke<string[]>("load_compressed")
      .then((c) => new Set(c ?? []))
      .catch((e) => {
        logError("load_compressed failed", e);
        return new Set<string>();
      });
    return compressed;
  }
  const persistCompressed = serializedSave(async () =>
    invoke("save_compressed", { channels: [...(await loadCompressed())] })
  );

  let qualities: Promise<Map<string, number>> | null = null;
  function loadQualities(): Promise<Map<string, number>> {
    qualities ??= invoke<Record<string, number>>("load_qualities")
      .then((q) => new Map(Object.entries(q ?? {})))
      .catch((e) => {
        logError("load_qualities failed", e);
        return new Map<string, number>();
      });
    return qualities;
  }
  const persistQualities = serializedSave(async () =>
    invoke("save_qualities", { qualities: Object.fromEntries(await loadQualities()) })
  );

  async function newTile(id: string, platform: Platform, channel: string): Promise<TileState> {
    await options.settingsLoaded;
    const key = volumeKey(platform, channel);
    const volume = (await loadVolumes()).get(key) ?? options.defaultVolume();
    const quality = (await loadQualities()).get(key) ?? null;
    const compressor = (await loadCompressed()).has(key);
    return { id, platform, channel, muted: true, volume, quality, compressor, status: "loading" };
  }

  /** Loads a tile again, right where it is, if a new cap changes what it
   * plays. */
  function requality(tile: TileState, before: number, after: number) {
    const heights = tile.qualities ?? [];
    const loaded = tile.status === "playing" || tile.status === "loading";
    if (loaded && pickHeight(heights, before) !== pickHeight(heights, after)) void reload(tile.id, false);
  }

  /** Quality in the tile's menu; null follows the default again. */
  async function setQuality(id: string, quality: number | null) {
    const tile = findTile(id);
    if (!tile) return;
    const before = tile.quality ?? options.maxHeight();
    tile.quality = quality;
    requality(tile, before, quality ?? options.maxHeight());
    const saved = await loadQualities();
    const key = volumeKey(tile.platform, tile.channel);
    if (quality === null) saved.delete(key);
    else saved.set(key, quality);
    void persistQualities();
  }

  /** The default quality changed: tiles that follow it change right away. */
  function applyDefaultQuality(before: number, after: number) {
    for (const tile of tiles) if (tile.quality === null) requality(tile, before, after);
  }

  async function toggleCompressor(id: string) {
    const tile = findTile(id);
    if (!tile) return;
    const on = !tile.compressor;
    tile.compressor = on;
    try {
      await invoke("set_compressor", { tileId: id, on });
    } catch (e) {
      logError("set_compressor failed", e);
      const t = findTile(id);
      if (t) t.compressor = !on;
      return;
    }
    const saved = await loadCompressed();
    if (on) saved.add(volumeKey(tile.platform, tile.channel));
    else saved.delete(volumeKey(tile.platform, tile.channel));
    void persistCompressed();
  }

  async function setVolume(id: string, level: number) {
    const tile = findTile(id);
    if (!tile) return;
    const volume = Math.round(Math.min(Math.max(level, 0), MAX_VOLUME));
    if (volume === tile.volume) return;
    tile.volume = volume;
    // Always kept, even when it equals the default: a volume you picked
    // shouldn't move when the default changes.
    (await loadVolumes()).set(volumeKey(tile.platform, tile.channel), volume);
    void persistVolumes();
    try {
      await invoke("set_volume", { tileId: id, level: volume / 100 });
    } catch (e) {
      logError("set_volume failed", e);
    }
  }

  /** The default volume changed: tiles whose channel has no volume of its
   * own follow it right away. */
  async function applyDefaultVolume(level: number) {
    const saved = await loadVolumes();
    for (const tile of tiles) {
      if (saved.has(volumeKey(tile.platform, tile.channel)) || tile.volume === level) continue;
      tile.volume = level;
      invoke("set_volume", { tileId: tile.id, level: level / 100 }).catch((e) => logError("set_volume failed", e));
    }
  }

  const persist = serializedSave(() =>
    invoke("save_layout", {
      tiles: tiles.map((t) => ({ id: t.id, platform: t.platform, channel: t.channel })),
    })
  );

  /** Registers the canvas paint callback for a tile; called by Tile.vue on mount. */
  function setFrameHandler(id: string, cb: (frame: FramePayload) => void) {
    const ch = channels.get(id);
    if (ch) ch.onFrame = cb;
  }

  async function startPlayback(tileId: string) {
    // Always mutate through the reactive proxy the tiles array hands back —
    // holding on to the plain object passed into push() bypasses Vue's
    // reactivity (writes land on the raw target, no re-render is triggered).
    const tile = findTile(tileId);
    if (!tile) return;
    const { platform, channel } = tile;

    const frames = new Channel<FramePayload>();
    const events = new Channel<PlayerEvent>();
    const entry: TileChannels = { frames, events, onFrame: () => {} };
    channels.set(tileId, entry);

    frames.onmessage = (frame) => entry.onFrame(frame);
    events.onmessage = (msg) => handleEvent(tileId, msg);

    tile.status = "loading";
    tile.errorMessage = undefined;
    try {
      // Only confirms mpv's loadfile command was *issued* — actual playback
      // is confirmed by the FileLoaded event in handleEvent(), so status
      // stays "loading" (with its overlay) until a frame is truly coming.
      await invoke("add_stream", {
        tileId,
        platform,
        channel,
        frames,
        events,
        // Videos wait for you to start them; live streams just play.
        paused: isVideoLink(tile),
        start: 0,
        maxHeight: tile.quality ?? options.maxHeight(),
      });
      startLoadingTimeout(tileId);
    } catch (e) {
      fail(tileId, e);
    } finally {
      // Removed before the host knew the tile: remove its player now.
      if (!findTile(tileId)) void invoke("remove_stream", { tileId }).catch((e) => logError("remove_stream failed", e));
    }
  }

  function startLoadingTimeout(id: string) {
    clearLoadingTimeout(id);
    loadingTimeouts.set(
      id,
      setTimeout(() => {
        if (findTile(id)?.status === "loading") scheduleReconnect(id);
      }, LOADING_TIMEOUT_MS)
    );
  }

  /** A new player starts at 100% with no compressor; apply the tile's saved settings. */
  async function applyAudio(tile: TileState) {
    try {
      if (tile.volume !== PLAYER_START_VOLUME) await invoke("set_volume", { tileId: tile.id, level: tile.volume / 100 });
      if (tile.compressor) await invoke("set_compressor", { tileId: tile.id, on: true });
    } catch (e) {
      logError("applying saved audio settings failed", tile.id, e);
    }
  }

  function handleEvent(id: string, msg: PlayerEvent) {
    const tile = findTile(id);
    if (!tile) return;
    if (msg.event === "Renderer") {
      tile.renderer = msg.data.renderer;
      void applyAudio(tile);
      void syncBounds(id);
    } else if (msg.event === "FileLoaded") {
      clearLoadingTimeout(id);
      retryCounts.delete(id);
      tile.status = "playing";
      tile.errorMessage = undefined;
      lastMoved.delete(id);
    } else if (msg.event === "Metadata") {
      if (msg.data.author) tile.author = msg.data.author;
      if (msg.data.title) tile.title = msg.data.title;
      if (msg.data.channel_url) tile.channelUrl = msg.data.channel_url;
      if (msg.data.live !== null) tile.live = msg.data.live;
      // A YouTube video link that turns out to be a live stream: it was
      // loaded paused like a video, so start it.
      if (msg.data.live && isVideoLink(tile)) {
        invoke("set_paused", { tileId: id, paused: false }).catch((e) => logError("set_paused failed", e));
      }
    } else if (msg.event === "DurationChange") {
      // mpv loses the duration for a moment mid-skip; a video keeps its own.
      if (msg.data.seconds > 0 || tile.live !== false) tile.duration = msg.data.seconds;
    } else if (msg.event === "TimeUpdate") {
      if (msg.data.seconds !== tile.position) lastMoved.set(id, Date.now());
      tile.position = msg.data.seconds;
    } else if (msg.event === "PauseChange") {
      tile.paused = msg.data.paused;
      if (lastMoved.has(id)) lastMoved.set(id, Date.now()); // not a stall
    } else if (msg.event === "Qualities") {
      tile.qualities = msg.data.heights;
    } else if (msg.event === "Height") {
      tile.height = msg.data.lines;
    } else if (msg.event === "Decoder") {
      tile.decoder = msg.data.hwdec;
    } else if (msg.event === "Ended") {
      // The stream finished; mpv is holding its last frame.
      if (tile.status !== "playing") return;
      if (isVideoLink(tile)) {
        clearRetryTimer(id);
        tile.status = "ended";
        tile.errorMessage = `${tileLabel(tile)}: ended`;
        return;
      }
      // Shown right away; the quiet reload confirms it (and rechecks every
      // minute), or picks the stream back up if it was only a blip.
      markOffline(id);
      void reload(id, false);
    } else if (msg.event === "FileEnded") {
      // Fires both when a stream that was playing drops, AND when mpv fails
      // to start playback in the first place (bad/expired URL, network
      // hiccup, a stalled CDN edge hitting the network-timeout option) — in
      // that case FileLoaded never arrives, so status is still "loading".
      // Either way, retry (with backoff) rather than leaving the tile stuck.
      if (tile.status === "playing" || tile.status === "loading") {
        fail(id, msg.data.error);
      }
    }
  }

  async function addStream(platform: Platform, channel: string) {
    const id = crypto.randomUUID();
    tiles.push(await newTile(id, platform, channel));
    // Deliberately not awaited: restore() goes tiles.push() -> startPlayback()
    // with no gap, and only that path has been reliably rendering video on a
    // cold WebView2 profile — addStream() used to await this IPC round trip
    // (save_layout) before startPlayback(), the one structural difference
    // between the two for a single, isolated tile. Matching restore()'s
    // immediate timing here to test/fix that.
    void persist();
    await startPlayback(id);
  }

  async function removeStream(id: string) {
    const idx = tiles.findIndex((t) => t.id === id);
    if (idx === -1) return;
    tiles.splice(idx, 1);
    channels.delete(id);
    gpuElements.delete(id);
    lastGpuSize.delete(id);
    boundsDirty.delete(id);
    if (selectedId.value === id) selectedId.value = null;
    clearLoadingTimeout(id);
    clearRetryTimer(id);
    retryCounts.delete(id);
    lastMoved.delete(id);
    await persist();
    try {
      await invoke("remove_stream", { tileId: id });
    } catch (e) {
      logError("remove_stream failed", e);
    }
  }

  /** manual: from the reload button (or a fresh start), as opposed to an
   * automatic retry. A background recheck of an offline tile keeps showing
   * "offline" instead of flashing "Loading…" every minute. */
  async function reload(id: string, manual = true) {
    const tile = findTile(id);
    if (!tile) return;
    clearRetryTimer(id);
    // The reload button plays; an automatic retry leaves a paused video paused.
    const paused = !manual && isVideoLink(tile) && tile.paused === true;
    // It also picks a video up where it broke off.
    const start = !manual && tile.live === false ? tile.position ?? 0 : 0;
    const quiet = !manual && tile.status === "offline";
    if (!quiet) {
      tile.status = "loading";
      tile.errorMessage = undefined;
    }
    try {
      // As in startPlayback: this only confirms the reload command was
      // issued, not that mpv is actually playing — FileLoaded (or the
      // watchdog below) decides that.
      await invoke("reload_stream", {
        tileId: id,
        paused,
        start,
        maxHeight: tile.quality ?? options.maxHeight(),
      });
      const t = findTile(id);
      if (t && t.status === "offline") {
        t.status = "loading";
        t.errorMessage = undefined;
      }
      startLoadingTimeout(id);
    } catch (e) {
      fail(id, e);
    }
  }

  function reorder(fromId: string, toId: string) {
    const fromIdx = tiles.findIndex((t) => t.id === fromId);
    const toIdx = tiles.findIndex((t) => t.id === toId);
    if (fromIdx === -1 || toIdx === -1 || fromIdx === toIdx) return;
    const [moved] = tiles.splice(fromIdx, 1);
    tiles.splice(toIdx, 0, moved);
    void persist();
  }

  /** Selects a tile and plays only its audio. */
  async function focus(id: string) {
    selectedId.value = id;
    for (const t of tiles) t.muted = t.id !== id;
    try {
      await invoke("set_focus", { tileId: id });
    } catch (e) {
      logError("set_focus failed", e);
    }
  }

  /** Esc: nothing selected, nothing audible. */
  async function deselectAll() {
    selectedId.value = null;
    await Promise.all(tiles.filter((t) => !t.muted).map((t) => toggleMute(t.id)));
  }

  function flash(tile: TileState, text: string) {
    tile.flash = { text, n: (tile.flash?.n ?? 0) + 1 };
  }

  /** Brief feedback in the middle of a tile. */
  function flashText(id: string, text: string) {
    const tile = findTile(id);
    if (tile) flash(tile, text);
  }

  // Both only work on videos: a live stream isn't pausable, and could only
  // skip within the few seconds Hydra has buffered. They check tile.live
  // rather than isVod, as mpv can lose the duration for a moment mid-skip.

  /** Space: pause or play a video. */
  async function togglePause(id: string) {
    const tile = findTile(id);
    if (!tile || tile.status !== "playing" || tile.live !== false) return;
    try {
      await invoke("toggle_pause", { tileId: id });
    } catch (e) {
      logError("toggle_pause failed", e);
    }
  }

  /** Arrow keys: skip a video forward or back. */
  async function seek(id: string, seconds: number) {
    const tile = findTile(id);
    if (!tile || tile.status !== "playing" || tile.live !== false) return;
    flash(tile, `${seconds > 0 ? "+" : "−"}${Math.abs(seconds)} s`);
    try {
      await invoke("seek", { tileId: id, seconds });
    } catch (e) {
      logError("seek failed", e);
    }
  }

  /** The timeline: jump to a position in a video. */
  async function seekTo(id: string, seconds: number) {
    const tile = findTile(id);
    if (!tile || tile.status !== "playing" || tile.live !== false) return;
    tile.position = seconds; // the line shouldn't jump back until mpv gets there
    try {
      await invoke("seek", { tileId: id, seconds, absolute: true });
    } catch (e) {
      logError("seek failed", e);
    }
  }

  async function toggleMute(id: string) {
    const tile = findTile(id);
    if (!tile) return;
    tile.muted = !tile.muted;
    try {
      await invoke("set_mute", { tileId: id, muted: tile.muted });
    } catch (e) {
      logError("set_mute failed", e);
    }
  }

  async function resizeTile(id: string, width: number, height: number, attempt = 0) {
    try {
      await invoke("resize_tile", { tileId: id, width, height });
    } catch {
      // The most common cause here isn't a torn-down tile — it's the
      // opposite: Tile.vue's ResizeObserver fires almost immediately on
      // mount, often before add_stream (still resolving via the slow
      // streamlink subprocess) has registered the tile on the Rust side.
      // Silently dropping that meant the mpv instance kept its 1x1 default
      // size forever, rendering a single flat-color pixel stretched over
      // the whole tile until something else (e.g. a window resize)
      // happened to fire the observer again. Retry briefly instead.
      if (attempt < 15 && findTile(id)) {
        setTimeout(() => resizeTile(id, width, height, attempt + 1), 300);
      }
    }
  }

  async function frameConsumed(id: string) {
    try {
      await invoke("frame_consumed", { tileId: id });
    } catch (e) {
      logError("frame_consumed failed", id, e);
    }
  }

  function registerGpuElement(id: string, el: HTMLElement) {
    gpuElements.set(id, el);
    void syncBounds(id);
  }

  function unregisterGpuElement(id: string) {
    gpuElements.delete(id);
    boundsDirty.delete(id);
  }

  /** Converts a GPU tile's DOM rect to client-area physical pixels and
   * moves/resizes its video visual to match. */
  async function syncBounds(id: string) {
    if (boundsInFlight.has(id)) {
      boundsDirty.add(id);
      return;
    }
    const el = gpuElements.get(id);
    // Not yet known to be a GPU tile on the Rust side — startPlayback()
    // syncs once add_stream says so.
    if (!el || findTile(id)?.renderer !== "gpu") return;
    const rect = el.getBoundingClientRect();
    let x: number, y: number, width: number, height: number;
    if (rect.width < 1 || rect.height < 1) {
      // Hidden (e.g. another tile is fullscreen). The video is a native
      // layer, not part of the DOM, so it wouldn't hide with the element —
      // park it far off-screen at its last size instead.
      const last = lastGpuSize.get(id);
      if (!last) return;
      ({ width, height } = last);
      x = -100_000;
      y = -100_000;
    } else {
      const scale = window.devicePixelRatio;
      x = Math.round(rect.left * scale);
      y = Math.round(rect.top * scale);
      width = Math.round(rect.right * scale) - x;
      height = Math.round(rect.bottom * scale) - y;
      lastGpuSize.set(id, { width, height });
    }

    boundsInFlight.add(id);
    try {
      await invoke("set_gpu_bounds", { tileId: id, x, y, width, height });
    } catch (e) {
      logError("set_gpu_bounds failed", id, e);
    } finally {
      boundsInFlight.delete(id);
    }
    if (boundsDirty.delete(id)) void syncBounds(id);
  }

  /** Call whenever any tile might have moved, to reposition every GPU tile. */
  function syncAllBounds() {
    for (const id of gpuElements.keys()) void syncBounds(id);
  }

  async function restore() {
    const saved =
      (await invoke<{ id: string; platform: Platform; channel: string }[]>("load_layout")) ?? [];
    for (const s of saved) tiles.push(await newTile(s.id, s.platform, s.channel));
    // All at once: one after another, every tile waited for the ones before
    // it to resolve (a YouTube channel takes ~3s), so the last tiles of a
    // big layout took the longest.
    await Promise.all(saved.map((s) => startPlayback(s.id)));
  }

  return {
    tiles,
    addStream,
    removeStream,
    reload,
    reorder,
    focus,
    selectedId,
    deselectAll,
    toggleMute,
    togglePause,
    flashText,
    seek,
    seekTo,
    setVolume,
    applyDefaultVolume,
    setQuality,
    applyDefaultQuality,
    toggleCompressor,
    resizeTile,
    frameConsumed,
    setFrameHandler,
    registerGpuElement,
    unregisterGpuElement,
    syncBounds,
    syncAllBounds,
    restore,
  };
}
