import { reactive, ref } from "vue";
import { invoke, Channel } from "./bridge";
import { parseFailure } from "./failure";
import { isVideoLink, linkTime, videoId, videoKey, volumeKey, youtubePosters } from "./links";
import { log, logError, tell } from "./log";
import { pickHeight } from "./quality";
import { savedCompressed, savedPositions, savedQualities, savedVolumes, serializedSave } from "./saved";
import { addSkip, inAdBreak, recheckDelay, reconnectDelay, tileLabel, worthResuming, type PlayerEvent, type SkipRun, type Platform, type TileState } from "./types";
import { showFrame, type Frame } from "./video";
import { twitchOffline, twitchStartedAt, twitchVideoThumbnail } from "./uptime";

const LOADING_TIMEOUT_MS = 15000;
// YouTube's loading includes yt-dlp looking the video up, which can take
// longer than that while YouTube makes it prove it isn't a bot. Giving up
// would only start the lookup over.
const YOUTUBE_LOADING_TIMEOUT_MS = 45000;
// A playing tile whose position hasn't moved for this long has died quietly.
const STALL_MS = 20000;
// How long after an ad break starts the stream can still be playing what it
// had before.
const AD_BREAK_SETTLE_MS = 5000;
// How far behind the saved position of a playing video can be.
const SAVE_POSITION_MS = 5000;
// What a new mpv player starts at.
const PLAYER_START_VOLUME = 100;
// Matches volume-max in player.rs.
const MAX_VOLUME = 150;

/** One timer per tile: setting it again replaces it. */
function tileTimers() {
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  function clear(id: string) {
    clearTimeout(timers.get(id));
    timers.delete(id);
  }
  function set(id: string, ms: number, run: () => void) {
    clear(id);
    timers.set(
      id,
      setTimeout(() => {
        timers.delete(id);
        run();
      }, ms)
    );
  }
  return { set, clear };
}

/** The open tiles and everything they can do.
 * defaultVolume, maxHeight: for channels without their own (Settings).
 * settingsLoaded: resolves once that's known; tiles wait for it. */
export function useTiles(options: {
  defaultVolume: () => number;
  maxHeight: () => number;
  pauseOnLeave: () => boolean;
  settingsLoaded: Promise<unknown>;
}) {
  const tiles = reactive<TileState[]>([]);
  // The outlined tile: the one last clicked. Separate from audio, so muting
  // it (M) keeps it selected and it can be unmuted again.
  const selectedId = ref<string | null>(null);

  // mpv can get stuck loading without an error, so that counts as a failure
  // after a while.
  const loadingTimers = tileTimers();
  // The next automatic retry.
  const retryTimers = tileTimers();
  // Failures in a row, for waiting longer each time.
  const retryCounts = new Map<string, number>();

  function scheduleRetry(id: string, delay: number) {
    retryTimers.set(id, delay, () => void reload(id, false));
  }

  /** The channel isn't live, or a scheduled stream hasn't started (`when`
   * says when it does): say so, and quietly check again periodically so the
   * tile starts playing by itself once the stream goes live. */
  function markOffline(id: string, when?: string) {
    const tile = findTile(id);
    if (!tile) return;
    loadingTimers.clear(id);
    retryCounts.delete(id);
    if (tile.status !== "offline") log(`${tile.channel}: ${when ? `not live yet: ${when}` : "offline"}`);
    tile.status = "offline";
    tile.errorMessage = when ?? `${tileLabel(tile)} is offline`;
    scheduleRecheck(tile);
    if (!described.has(id)) void describeOffline(id, !!when);
  }

  function scheduleRecheck(tile: TileState) {
    const now = Date.now();
    // Up to 15 s later, so tiles opened together don't all ask at once.
    const delay = recheckDelay(isVideoLink(tile) ? tile.scheduledAt : undefined, now) + Math.random() * 15000;
    tile.nextCheckAt = delay > 120000 ? now + delay : undefined;
    scheduleRetry(tile.id, delay);
  }

  // Tiles that have been asked about (describeOffline): once is enough.
  const described = new Set<string>();

  /** What an offline tile can show instead of nothing: who it is, and a
   * picture. Twitch says for its channels; yt-dlp for YouTube's: a video
   * whose stream hasn't started, which mpv can't open to find out, or a
   * channel's next scheduled stream, else its avatar. */
  async function describeOffline(id: string, scheduled: boolean) {
    const tile = findTile(id);
    if (!tile) return;
    described.add(id);
    try {
      if (tile.platform === "twitch" && !tile.channel.startsWith("http")) {
        const { name, image, avatar, lastTitle } = await twitchOffline(tile.channel);
        const now = findTile(id);
        if (!now) return;
        now.author ??= name;
        now.title ??= lastTitle;
        now.thumbnail = image;
        now.avatar = avatar;
      } else if (tile.platform === "youtube" && (scheduled || !isVideoLink(tile))) {
        type Found = {
          author: string;
          title?: string | null;
          channelUrl?: string | null;
          thumbnail?: string | null;
          avatar?: string | null;
          starts?: number | null;
        };
        const found = await invoke<Found>(scheduled && isVideoLink(tile) ? "upcoming_video" : "youtube_offline", {
          channel: tile.channel,
        });
        const now = findTile(id);
        if (!now) return;
        now.author ??= found.author;
        now.title ??= found.title ?? undefined;
        now.channelUrl ??= found.channelUrl ?? undefined;
        now.thumbnail = found.thumbnail ?? undefined;
        now.avatar = found.avatar ?? undefined;
        now.scheduledAt = found.starts ? found.starts * 1000 : undefined;
        if (now.status === "offline") scheduleRecheck(now);
      }
      // By the name it goes by, now that it's known.
      const now = findTile(id);
      if (now?.status === "offline" && !scheduled) now.errorMessage = `${tileLabel(now)} is offline`;
    } catch (e) {
      log(`${tile.channel}: couldn't find out more about it while it's offline: ${e}`);
    }
  }

  /** Schedules an automatic reconnect, waiting longer each time (reconnectDelay). */
  function scheduleReconnect(id: string, reason = "", slowDown = false) {
    const tile = findTile(id);
    if (!tile) return;
    loadingTimers.clear(id);
    tile.status = "reconnecting";
    tile.errorMessage = reason || undefined;
    const attempt = (retryCounts.get(id) ?? 0) + 1;
    retryCounts.set(id, attempt);
    const delay = reconnectDelay(attempt, slowDown);
    tile.nextCheckAt = delay > 60000 ? Date.now() + delay : undefined;
    log(`${tile.channel}: reconnecting in ${delay / 1000}s (attempt ${attempt}) ${reason}`);
    scheduleRetry(id, delay);
  }

  /** Loading failed, or the stream broke off (see failure.ts). */
  function fail(id: string, error: unknown) {
    const tile = findTile(id);
    if (!tile) return;
    const { kind, message } = parseFailure(error);
    if (kind === "offline" || kind === "scheduled") {
      markOffline(id, kind === "scheduled" ? message : undefined);
    } else if (kind === "fatal") {
      loadingTimers.clear(id);
      retryTimers.clear(id);
      log(`${tile.channel}: gave up: ${message}`);
      tile.status = "error";
      tile.errorMessage = message;
    } else {
      scheduleReconnect(id, message, kind === "wait");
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
      if (inAdBreak(tile)) continue;
      log(`${tile.channel}: stalled at ${tile.position}s`);
      lastMoved.delete(tile.id);
      void reload(tile.id, false);
    }
  }, 5000);

  function findTile(id: string): TileState | undefined {
    return tiles.find((t) => t.id === id);
  }

  let savingPositions = false;
  /** Remembers where a video is, for the next time it's opened. */
  async function rememberPosition(tile: TileState) {
    if (tile.status !== "playing" || tile.live !== false || !tile.duration || !isVideoLink(tile)) return;
    const position = tile.position ?? 0;
    const resume = worthResuming(position, tile.duration);
    const key = videoKey(tile);
    const saved = await savedPositions.get();
    const changed = saved.delete(key) || resume; // put back as the last one
    if (resume) saved.set(key, position);
    if (!changed || savingPositions) return;
    savingPositions = true;
    setTimeout(() => {
      savingPositions = false;
      void savedPositions.save();
    }, SAVE_POSITION_MS);
  }

  /** Where a video starts. The time in a link counts when you add it; after
   * a restart, where you were does. */
  async function startPosition(video: Pick<TileState, "platform" | "channel">, restored: boolean) {
    if (!isVideoLink(video)) return undefined;
    const inLink = linkTime(video.channel);
    const left = (await savedPositions.get()).get(videoKey(video));
    return restored ? left ?? inLink : inLink ?? left;
  }

  async function newTile(id: string, platform: Platform, channel: string, restored = false): Promise<TileState> {
    await options.settingsLoaded;
    const key = volumeKey(platform, channel);
    const volume = (await savedVolumes.get()).get(key) ?? options.defaultVolume();
    const quality = (await savedQualities.get()).get(key) ?? null;
    const compressor = (await savedCompressed.get()).has(key);
    const position = await startPosition({ platform, channel }, restored);
    const poster = findPoster(id, platform, channel);
    return { id, platform, channel, muted: true, volume, quality, compressor, position, poster, status: "loading" };
  }

  /** A video's thumbnails: YouTube's are at known addresses, a Twitch VOD's
   * comes from Twitch, a moment later. */
  function findPoster(id: string, platform: Platform, channel: string): string[] | undefined {
    const video = isVideoLink({ platform, channel }) ? videoId({ platform, channel }) : undefined;
    if (!video) return undefined;
    if (platform === "youtube") return youtubePosters(video);
    twitchVideoThumbnail(video).then(
      (url) => {
        const tile = findTile(id);
        if (tile && url) tile.poster = [url];
      },
      (e) => log(`${channel}: couldn't ask Twitch for the video's thumbnail: ${e}`)
    );
    return undefined;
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
    const saved = await savedQualities.get();
    const key = volumeKey(tile.platform, tile.channel);
    if (quality === null) saved.delete(key);
    else saved.set(key, quality);
    void savedQualities.save();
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
    const saved = await savedCompressed.get();
    if (on) saved.add(volumeKey(tile.platform, tile.channel));
    else saved.delete(volumeKey(tile.platform, tile.channel));
    void savedCompressed.save();
  }

  async function setVolume(id: string, level: number) {
    const tile = findTile(id);
    if (!tile) return;
    const volume = Math.round(Math.min(Math.max(level, 0), MAX_VOLUME));
    if (volume === tile.volume) return;
    tile.volume = volume;
    // Always kept, even when it equals the default: a volume you picked
    // shouldn't move when the default changes.
    (await savedVolumes.get()).set(volumeKey(tile.platform, tile.channel), volume);
    void savedVolumes.save();
    await tell("set_volume", { tileId: id, level: volume / 100 });
  }

  /** The default volume changed: tiles whose channel has no volume of its
   * own follow it right away. */
  async function applyDefaultVolume(level: number) {
    const saved = await savedVolumes.get();
    for (const tile of tiles) {
      if (saved.has(volumeKey(tile.platform, tile.channel)) || tile.volume === level) continue;
      tile.volume = level;
      void tell("set_volume", { tileId: tile.id, level: level / 100 });
    }
  }

  const persist = serializedSave(() =>
    invoke("save_layout", {
      tiles: tiles.map((t) => ({ id: t.id, platform: t.platform, channel: t.channel })),
    })
  );

  async function startPlayback(tileId: string) {
    // Always mutate through the reactive proxy the tiles array hands back —
    // holding on to the plain object passed into push() bypasses Vue's
    // reactivity (writes land on the raw target, no re-render is triggered).
    const tile = findTile(tileId);
    if (!tile) return;
    const { platform, channel } = tile;

    const frames = new Channel<Frame>();
    const events = new Channel<PlayerEvent>();
    frames.onmessage = (frame) => showFrame(tileId, frame);
    events.onmessage = (msg) => handleEvent(tileId, msg);

    tile.status = "loading";
    tile.errorMessage = undefined;
    tile.adBreak = undefined;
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
        start: tile.position ?? 0,
        maxHeight: tile.quality ?? options.maxHeight(),
      });
      startLoadingTimeout(tileId);
    } catch (e) {
      fail(tileId, e);
    } finally {
      // Removed before the host knew the tile: remove its player now.
      if (!findTile(tileId)) void tell("remove_stream", { tileId });
    }
  }

  function startLoadingTimeout(id: string) {
    const youtube = findTile(id)?.platform === "youtube";
    loadingTimers.set(id, youtube ? YOUTUBE_LOADING_TIMEOUT_MS : LOADING_TIMEOUT_MS, () => {
      const tile = findTile(id);
      // Twitch's ads before a stream: it starts once they're over.
      if (tile?.status === "loading" && inAdBreak(tile)) startLoadingTimeout(id);
      else if (tile?.status === "loading") scheduleReconnect(id);
    });
  }

  /** A new player starts muted at 100% with no compressor; apply the
   * tile's settings. A tile can be selected before it has a player
   * (replaceStream). */
  async function applyAudio(tile: TileState) {
    if (!tile.muted) await tell("set_mute", { tileId: tile.id, muted: false });
    if (tile.volume !== PLAYER_START_VOLUME) await tell("set_volume", { tileId: tile.id, level: tile.volume / 100 });
    if (tile.compressor) await tell("set_compressor", { tileId: tile.id, on: true });
  }

  function handleEvent(id: string, msg: PlayerEvent) {
    const tile = findTile(id);
    if (!tile) return;
    if (msg.event === "Renderer") {
      tile.renderer = msg.data.renderer;
      void applyAudio(tile);
    } else if (msg.event === "FileLoaded") {
      loadingTimers.clear(id);
      retryCounts.delete(id);
      tile.status = "playing";
      tile.errorMessage = undefined;
      lastMoved.delete(id);
    } else if (msg.event === "Metadata") {
      if (msg.data.author) tile.author = msg.data.author;
      if (msg.data.title) tile.title = msg.data.title;
      if (msg.data.channel_url) tile.channelUrl = msg.data.channel_url;
      if (msg.data.video_id) tile.videoId = msg.data.video_id;
      if (msg.data.live !== null) tile.live = msg.data.live;
      if (msg.data.started) tile.startedAt = msg.data.started * 1000;
      else if (msg.data.live && tile.platform === "twitch" && !tile.channel.startsWith("http")) {
        twitchStartedAt(tile.channel).then(
          (at) => at && findTile(id) && (findTile(id)!.startedAt = at),
          (e) => log(`${tile.channel}: couldn't ask Twitch when the stream began: ${e}`)
        );
      }
      // A YouTube video link that turns out to be a live stream: it was
      // loaded paused like a video, so start it.
      if (msg.data.live && isVideoLink(tile)) {
        void tell("set_paused", { tileId: id, paused: false });
      }
    } else if (msg.event === "DurationChange") {
      // mpv loses the duration for a moment mid-skip; a video keeps its own.
      if (msg.data.seconds > 0 || tile.live !== false) tile.duration = msg.data.seconds;
    } else if (msg.event === "TimeUpdate") {
      if (msg.data.seconds !== tile.position) {
        lastMoved.set(id, Date.now());
        // Moving again after an ad break (the first seconds are what was
        // already buffered).
        if (tile.adBreak && Date.now() - tile.adBreak.since > AD_BREAK_SETTLE_MS) tile.adBreak = undefined;
      }
      tile.position = msg.data.seconds;
      void rememberPosition(tile);
    } else if (msg.event === "PauseChange") {
      tile.paused = msg.data.paused;
      // Not the new player's own "not paused", before it has loaded anything.
      if (!tile.paused && tile.status === "playing") tile.started = true;
      if (lastMoved.has(id)) lastMoved.set(id, Date.now()); // not a stall
    } else if (msg.event === "Qualities") {
      tile.qualities = msg.data.heights;
    } else if (msg.event === "Height") {
      tile.height = msg.data.lines;
    } else if (msg.event === "AdBreak") {
      log(`${tile.channel}: ad break${msg.data.seconds ? ` of ${msg.data.seconds}s` : ""}`);
      tile.adBreak = { since: Date.now(), seconds: msg.data.seconds };
    } else if (msg.event === "Buffer") {
      tile.buffered = msg.data.seconds;
      tile.speed = msg.data.speed;
    } else if (msg.event === "Decoder") {
      tile.decoder = msg.data.hwdec;
    } else if (msg.event === "Ended") {
      // The stream finished; mpv is holding its last frame.
      if (tile.status !== "playing") return;
      if (isVideoLink(tile)) {
        retryTimers.clear(id);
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
    void persist();
    await startPlayback(id);
  }

  /** A tile that's gone from the list: its timers and its player. */
  async function stop(id: string) {
    described.delete(id);
    loadingTimers.clear(id);
    retryTimers.clear(id);
    retryCounts.delete(id);
    lastMoved.delete(id);
    skipRuns.delete(id);
    await persist();
    await tell("remove_stream", { tileId: id });
  }

  async function removeStream(id: string) {
    const idx = tiles.findIndex((t) => t.id === id);
    if (idx === -1) return;
    tiles.splice(idx, 1);
    if (selectedId.value === id) selectedId.value = null;
    await stop(id);
  }

  /** Another stream in a tile's place (a link dropped on it): a new tile,
   * which placed() hears about as soon as it's there. */
  async function replaceStream(id: string, platform: Platform, channel: string, placed?: (newId: string) => void) {
    const newId = crypto.randomUUID();
    const tile = await newTile(newId, platform, channel);
    const idx = tiles.findIndex((t) => t.id === id);
    if (idx === -1) return;
    tiles.splice(idx, 1, tile);
    placed?.(newId);
    if (selectedId.value === id) void focus(newId);
    void stop(id);
    await startPlayback(newId);
  }

  /** manual: from the reload button (or a fresh start), as opposed to an
   * automatic retry. A background recheck of an offline tile keeps showing
   * "offline" instead of flashing "Loading…" every minute. */
  async function reload(id: string, manual = true) {
    const tile = findTile(id);
    if (!tile) return;
    retryTimers.clear(id);
    // The reload button plays; an automatic retry leaves a paused video
    // paused, as is one that hasn't loaded yet.
    const paused = !manual && isVideoLink(tile) && (tile.paused === true || !tile.duration);
    // The button starts a video over, unless it isn't working: then, like a
    // retry, it picks it up where it broke off.
    const startOver = manual && (tile.status === "playing" || tile.status === "ended");
    const video = tile.live === undefined ? isVideoLink(tile) : !tile.live;
    const start = video && !startOver ? tile.position ?? 0 : 0;
    const quiet = !manual && tile.status === "offline";
    tile.adBreak = undefined;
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

  /** Two tiles trade places (dragging one onto the other, Ctrl+Shift+arrows). */
  function swap(aId: string, bId: string) {
    const a = tiles.findIndex((t) => t.id === aId);
    const b = tiles.findIndex((t) => t.id === bId);
    if (a === -1 || b === -1 || a === b) return;
    [tiles[a], tiles[b]] = [tiles[b], tiles[a]];
    void persist();
  }

  /** Ctrl+Left/Right in the spotlight layout: every tile moves one place,
   * the first going last (1) or the last first (-1). */
  function rotate(step: 1 | -1) {
    if (tiles.length < 2) return;
    if (step === 1) tiles.push(tiles.shift()!);
    else tiles.unshift(tiles.pop()!);
    void persist();
  }

  /** The selection moves off a tile: a video playing there pauses, if the
   * setting says so. */
  function leave(next: string | null) {
    const tile = selectedId.value === next ? undefined : findTile(selectedId.value ?? "");
    if (!options.pauseOnLeave() || tile?.status !== "playing" || tile.live !== false || tile.paused) return;
    void tell("set_paused", { tileId: tile.id, paused: true });
  }

  /** Selects a tile and plays only its audio. */
  async function focus(id: string) {
    leave(id);
    selectedId.value = id;
    for (const t of tiles) t.muted = t.id !== id;
    await tell("set_focus", { tileId: id });
  }

  /** Esc: nothing selected, nothing audible. */
  async function deselectAll() {
    leave(null);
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
    await tell("toggle_pause", { tileId: id });
  }

  const skipRuns = new Map<string, SkipRun>();

  /** Arrow keys: skip a video forward or back. */
  async function seek(id: string, seconds: number) {
    const tile = findTile(id);
    if (!tile || tile.status !== "playing" || tile.live !== false) return;
    const run = addSkip(skipRuns.get(id), seconds, Date.now(), tile.position ?? 0, tile.duration);
    skipRuns.set(id, run);
    tile.started = true;
    const shown = Math.round(run.total);
    flash(tile, shown ? `${shown < 0 ? "−" : "+"}${Math.abs(shown)} s` : "0 s");
    await tell("seek", { tileId: id, seconds });
  }

  /** The timeline: jump to a position in a video. */
  async function seekTo(id: string, seconds: number) {
    const tile = findTile(id);
    if (!tile || tile.status !== "playing" || tile.live !== false) return;
    tile.position = seconds; // the line shouldn't jump back until mpv gets there
    tile.started = true;
    await tell("seek", { tileId: id, seconds, absolute: true });
  }

  async function toggleMute(id: string) {
    const tile = findTile(id);
    if (!tile) return;
    tile.muted = !tile.muted;
    await tell("set_mute", { tileId: id, muted: tile.muted });
  }

  async function restore() {
    const saved =
      (await invoke<{ id: string; platform: Platform; channel: string }[]>("load_layout")) ?? [];
    for (const s of saved) tiles.push(await newTile(s.id, s.platform, s.channel, true));
    // All at once: one after another, every tile waited for the ones before
    // it to resolve (a YouTube channel takes ~3s), so the last tiles of a
    // big layout took the longest.
    await Promise.all(saved.map((s) => startPlayback(s.id)));
  }

  return {
    tiles,
    addStream,
    removeStream,
    replaceStream,
    reload,
    swap,
    rotate,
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
    restore,
  };
}
