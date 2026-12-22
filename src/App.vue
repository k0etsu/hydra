<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import TileGrid from "./components/TileGrid.vue";
import AddStreamBar from "./components/AddStreamBar.vue";
import FavoritesPanel from "./components/FavoritesPanel.vue";
import { useTiles } from "./useTiles";
import { useSettings, type Settings } from "./useSettings";
import SettingsModal from "./components/SettingsModal.vue";
import ShortcutsModal from "./components/ShortcutsModal.vue";
import ContextMenu from "./components/ContextMenu.vue";
import { tell } from "./log";
import { Channel } from "./bridge";
import { useShortcuts } from "./useShortcuts";
import { useTileMenu } from "./useTileMenu";
import { useUpdates } from "./useUpdates";
import { placeAllVideos } from "./video";
import { favoriteFor, favoriteKey, useFavorites, useRecent } from "./useFavorites";
import { parseInput, readStreams } from "./links";
import type { Favorite, TileState } from "./types";

const { settings, loaded: settingsLoaded, update: updateSettings } = useSettings();
const updates = useUpdates(settings, updateSettings, settingsLoaded);

const tileActions = useTiles({
  defaultVolume: () => settings.defaultVolume,
  maxHeight: () => settings.maxHeight,
  settingsLoaded,
});
const { tiles, selectedId, focus, reload, togglePause } = tileActions;

const favs = useFavorites();
const { recent, remember } = useRecent();
const favoritesOpen = ref(false);
const settingsOpen = ref(false);
const shortcutsOpen = ref(false);

function openLog() {
  void tell("open_data_folder");
}

function showShortcuts() {
  settingsOpen.value = false;
  shortcutsOpen.value = true;
}

function changeSettings(changes: Partial<Settings>) {
  const before = settings.maxHeight;
  updateSettings(changes);
  if (changes.maxHeight !== undefined) tileActions.applyDefaultQuality(before, changes.maxHeight);
  if (changes.defaultVolume !== undefined) void tileActions.applyDefaultVolume(changes.defaultVolume);
}

const LIVE_RECHECK_MS = 120_000;
let lastChecked = 0;
let recheckTimer: ReturnType<typeof setInterval> | undefined;

function refreshFavorites() {
  lastChecked = Date.now();
  favs.refresh();
}

// Check who's live when the panel opens (unless that just happened), and
// keep checking while it stays open.
watch(favoritesOpen, (open) => {
  clearInterval(recheckTimer);
  if (!open) return;
  if (Date.now() - lastChecked > LIVE_RECHECK_MS / 2) refreshFavorites();
  recheckTimer = setInterval(refreshFavorites, LIVE_RECHECK_MS);
});
onUnmounted(() => clearInterval(recheckTimer));

/** The channel a tile has open live. A video belongs to a channel (that's
 * what its ♡ saves) but isn't its stream. */
function openChannel(t: TileState): string | null {
  const f = t.live === false ? null : favoriteFor(t);
  return f && favoriteKey(f);
}

function tileForFavorite(f: Favorite) {
  const key = favoriteKey(f);
  return tiles.find((t) => openChannel(t) === key);
}

const openKeys = computed(
  () => new Set(tiles.map(openChannel).filter((key) => key !== null))
);

/** Opens a favorite as a new tile — or, if it's already open, focuses it. */
function openFavorite(f: Favorite) {
  const existing = tileForFavorite(f);
  if (existing) void focus(existing.id);
  else void tileActions.addStream(f.platform, f.channel);
}

function toggleFavorite(id: string) {
  const tile = tiles.find((t) => t.id === id);
  if (tile) favs.toggle(tile);
}

// F: the selected tile fills the screen (borderless window over the whole
// monitor, nothing else shown); F or Esc restores.
const fullscreenId = ref<string | null>(null);

function setFullscreen(id: string | null) {
  fullscreenId.value = id;
  if (id) favoritesOpen.value = false;
  void tell("set_fullscreen", { on: id !== null });
}

// Removing the fullscreen tile (or a page reload's restore) leaves nothing
// to show; drop back to the grid.
watch(
  () => fullscreenId.value !== null && !tiles.some((t) => t.id === fullscreenId.value),
  (gone) => gone && setFullscreen(null)
);

/** A click on a tile selects it. On a video that's already selected it
 * pauses or plays, so switching between tiles never pauses anything. */
function clickTile(id: string) {
  const tile = tiles.find((t) => t.id === id);
  if (selectedId.value === id && tile?.status === "playing" && tile.live === false) void togglePause(id);
  else void focus(id);
}

/** The play button, or Play in the menu: also selects, so you hear it. */
function playVideo(id: string) {
  if (selectedId.value !== id) void focus(id);
  void togglePause(id);
}

const { menu, menuItems } = useTileMenu(tileActions, {
  settings,
  fullscreenId,
  setFullscreen,
  playVideo,
  openFavorite,
  toggleFavorite,
  isFavorite: favs.isFavorite,
});

const addBar = ref<InstanceType<typeof AddStreamBar>>();

/** / or Ctrl+L, or a name pasted on the window: the add box, which isn't
 * there in fullscreen. */
async function focusAddBox(text?: string) {
  if (fullscreenId.value) setFullscreen(null);
  await nextTick();
  addBar.value?.focus(text);
}

useShortcuts(tileActions, {
  menu,
  shortcutsOpen,
  settingsOpen,
  favoritesOpen,
  fullscreenId,
  setFullscreen,
  focusAddBox: () => void focusAddBox(),
});

// The add box suggests favorites, then channels watched lately: each tile's
// channel once it has played (a typo never does).
const suggestions = computed(() => [...favs.favorites, ...[...recent].reverse()]);
watch(
  () => tiles.map((t) => (t.author ? favoriteFor(t) : null)).filter((f) => f !== null),
  (now, before) => {
    const known = new Set(before?.map(favoriteKey));
    for (const f of now) if (!known.has(favoriteKey(f))) remember(f);
  }
);

/** Streams that didn't come through the add box. A name might be any word
 * someone copied, so it waits in the box for Enter. */
function addFound(found: { items: string[]; sure: boolean }) {
  if (!found.sure) return void focusAddBox(found.items.join(" "));
  if (fullscreenId.value) setFullscreen(null);
  for (const item of found.items) void tileActions.addStream(...parseInput(item));
}

// Ctrl+V anywhere but a text box adds what's pasted, if it names streams.
function onPaste(e: ClipboardEvent) {
  const target = e.target as HTMLElement;
  if (target.closest("input, textarea, select") || target.isContentEditable) return;
  if (settingsOpen.value || shortcutsOpen.value) return;
  const found = readStreams(e.clipboardData?.getData("text/plain") ?? "");
  if (!found) return;
  e.preventDefault();
  addFound(found);
}
onMounted(() => window.addEventListener("paste", onPaste));
onUnmounted(() => window.removeEventListener("paste", onPaste));

// A link dragged in from a browser: dropped on a tile, it plays there
// instead; anywhere else, it's added. The page sees the drag go by, to show
// where it would go, and the host hands over what's dropped (webview.rs).
const linkDrag = ref<{ over: string | null } | null>(null);
// The drag left the window (or ended) unless it shows up again right away:
// moving between elements leaves one before entering the next.
let leftTimer: ReturnType<typeof setTimeout> | undefined;
const LEFT_MS = 150;

const anyDialog = () => settingsOpen.value || shortcutsOpen.value;
const tileAt = (el: Element | null) => el?.closest("[data-tile-id]")?.getAttribute("data-tile-id") ?? null;

function onDragOver(e: DragEvent) {
  // Never open what's dragged in in Hydra's place.
  e.preventDefault();
  clearTimeout(leftTimer);
  const types = e.dataTransfer?.types ?? [];
  const text = types.includes("text/uri-list") || types.includes("text/plain");
  linkDrag.value = text && !anyDialog() ? { over: tileAt(e.target as Element) } : null;
}

function onDragLeave() {
  clearTimeout(leftTimer);
  leftTimer = setTimeout(() => (linkDrag.value = null), LEFT_MS);
}

function dropped(text: string, tile: string | null) {
  clearTimeout(leftTimer);
  linkDrag.value = null;
  const found = readStreams(text);
  if (!found || anyDialog()) return;
  // Dragged on purpose: a name counts too.
  if (!tile || found.items.length > 1) return addFound({ ...found, sure: true });
  void tileActions.replaceStream(tile, ...parseInput(found.items[0]), (newId) => {
    if (fullscreenId.value === tile) fullscreenId.value = newId;
  });
}

const drops = new Channel<{ text: string; x: number; y: number }>();
drops.onmessage = ({ text, x, y }) =>
  dropped(text, tileAt(document.elementFromPoint(x / devicePixelRatio, y / devicePixelRatio)));
onMounted(() => void tell("listen_for_drops", { channel: drops }));

// The page's own drop only comes from DevTools (the smoke test): the host
// keeps the real ones.
function onDrop(e: DragEvent) {
  e.preventDefault();
  const links = e.dataTransfer?.getData("text/uri-list").split(/\r?\n/).filter((l) => !l.startsWith("#")).join("\n");
  dropped(links || (e.dataTransfer?.getData("text/plain") ?? ""), tileAt(e.target as Element));
}

const dragEvents = { dragenter: onDragOver, dragover: onDragOver, dragleave: onDragLeave, drop: onDrop } as const;
onMounted(() => Object.entries(dragEvents).forEach(([name, f]) => window.addEventListener(name, f as EventListener)));
onUnmounted(() => {
  Object.entries(dragEvents).forEach(([name, f]) => window.removeEventListener(name, f as EventListener));
  clearTimeout(leftTimer);
});

// A press anywhere outside the favorites panel closes it. The ☰ button
// toggles it itself, so it's left out. The press still does its normal job
// (e.g. selecting a tile).
function onPointerDownOutside(e: PointerEvent) {
  if (!favoritesOpen.value) return;
  if ((e.target as Element).closest(".favorites, .add-bar button.menu")) return;
  favoritesOpen.value = false;
}
onMounted(() => window.addEventListener("pointerdown", onPointerDownOutside, true));
onUnmounted(() => window.removeEventListener("pointerdown", onPointerDownOutside, true));

onMounted(async () => {
  // Drop anything a previous page load left running before restoring —
  // see reset_streams in commands.rs.
  await tell("reset_streams");
  tileActions.restore();
});

// Adding, removing or reordering tiles can move others without resizing them.
watch(
  () => `${tiles.map((t) => t.id).join()}|${fullscreenId.value}`,
  async () => {
    await nextTick();
    placeAllVideos();
  }
);
</script>

<template>
  <main class="app">
    <AddStreamBar
      v-show="!fullscreenId"
      ref="addBar"
      :favorites-open="favoritesOpen"
      :update-available="updates.showDot.value"
      :suggestions="suggestions"
      @add="tileActions.addStream"
      @open="openFavorite"
      @toggle-favorites="favoritesOpen = !favoritesOpen"
      @open-settings="settingsOpen = true"
    />
    <div class="grid-area">
      <FavoritesPanel
        v-if="favoritesOpen"
        :favorites="favs.favorites"
        :live="favs.live"
        :open-keys="openKeys"
        @open="openFavorite"
        @remove="favs.remove"
        @refresh="refreshFavorites"
      />
      <div v-if="tiles.length === 0" class="empty-hint">
        Add a Twitch name, @YouTube handle, or link above, paste one, or drop one here to start watching.
      </div>
      <div v-if="linkDrag && !linkDrag.over" class="drop-hint">Drop to add the stream</div>
      <TileGrid
        v-else
        :tiles="tiles"
        :selected-id="selectedId"
        :fullscreen-id="fullscreenId"
        :debug="settings.debugInfo"
        :link-over-id="linkDrag?.over ?? null"
        :is-favorite="favs.isFavorite"
        @toggle-favorite="toggleFavorite"
        @remove="tileActions.removeStream"
        @reload="reload"
        @focus="clickTile"
        @toggle-mute="tileActions.toggleMute"
        @play="playVideo"
        @seek-to="tileActions.seekTo"
        @volume="tileActions.setVolume"
        @drag-reorder="tileActions.swap"
      />
    </div>
    <ContextMenu
      v-if="menu && menuItems.length"
      :key="`${menu.id} ${menu.x} ${menu.y}`"
      :x="menu.x"
      :y="menu.y"
      :items="menuItems"
      @close="menu = null"
    />
    <Transition name="fade">
      <SettingsModal
        v-if="settingsOpen"
        :settings="settings"
        :updates="updates"
        @change="changeSettings"
        @close="settingsOpen = false"
        @show-shortcuts="showShortcuts"
        @open-log="openLog"
      />
    </Transition>
    <Transition name="fade">
      <ShortcutsModal v-if="shortcutsOpen" @close="shortcutsOpen = false" />
    </Transition>
  </main>
</template>

<style>
:root {
  color-scheme: dark;
}

/* Settings modal fade-in/out. */
.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.15s ease;
}

.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}

body {
  margin: 0;
  background: transparent;
  color: #eee;
  font-family: system-ui, sans-serif;
}

.app {
  display: flex;
  flex-direction: column;
  height: 100vh;
}

.grid-area {
  position: relative;
  flex: 1;
  min-height: 0;
}

.drop-hint {
  position: absolute;
  inset: 8px;
  z-index: 5;
  display: flex;
  align-items: center;
  justify-content: center;
  border: 2px dashed #6a5cff;
  border-radius: 8px;
  background: rgba(17, 17, 17, 0.6);
  font-size: 18px;
  pointer-events: none;
}

.empty-hint {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: #888;
}
</style>
