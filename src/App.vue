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
import { useChatterino } from "./useChatterino";
import ChatterinoPanel from "./components/ChatterinoPanel.vue";
import { useUpdates } from "./useUpdates";
import { useChat } from "./useChat";
import ChatPanel from "./components/ChatPanel.vue";
import { placeAllVideos } from "./video";
import { favoriteFor, favoriteKey, useFavorites, useRecent } from "./useFavorites";
import { parseInput, readStreams } from "./links";
import { inside, middleOf, type Box } from "./grid";
import { tileLabel, type Favorite, type TileState } from "./types";

const { settings, loaded: settingsLoaded, update: updateSettings } = useSettings();
const updates = useUpdates(settings, updateSettings, settingsLoaded);

const tileActions = useTiles({
  defaultVolume: () => settings.defaultVolume,
  maxHeight: () => settings.maxHeight,
  pauseOnLeave: () => settings.pauseOnLeave,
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
  if (changes.chatInChatterino !== undefined && changes.chatInChatterino !== settings.chatInChatterino) resetChat();
  updateSettings(changes);
  if (changes.maxHeight !== undefined) tileActions.applyDefaultQuality(before, changes.maxHeight);
  if (changes.defaultVolume !== undefined) void tileActions.applyDefaultVolume(changes.defaultVolume);
}

const LIVE_RECHECK_MS = 120_000;
let lastChecked = 0;
let recheckTimer: ReturnType<typeof setInterval> | undefined;

function refreshFavorites() {
  lastChecked = Date.now();
  void favs.refresh(tileForFavorite);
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
// monitor, nothing else shown); D: it fills the window, below the title bar.
// The same key again, or Esc, restores.
const fullscreenId = ref<string | null>(null);
const fillsMonitor = ref(false);

/** Without `monitor`, another tile takes over the way the last one filled. */
function setFullscreen(id: string | null, monitor = fullscreenId.value ? fillsMonitor.value : true) {
  fullscreenId.value = id;
  fillsMonitor.value = id !== null && monitor;
  if (id) favoritesOpen.value = false;
  void tell("set_fullscreen", { on: fillsMonitor.value });
}

// S: the selected tile big, the others in a strip along the bottom.
// Selecting a tile in the strip swaps it with the big one; a tile dragged
// into the big spot gets selected, so the big one is the one you hear.
function toggleSpotlight() {
  updateSettings({ spotlight: !settings.spotlight });
}
watch(
  () => [settings.spotlight, selectedId.value] as const,
  ([on, id]) => {
    if (on && id && tiles[0]?.id !== id) tileActions.swap(id, tiles[0].id);
  }
);
watch(
  () => settings.spotlight && tiles[0]?.id,
  (first) => {
    if (first && selectedId.value && selectedId.value !== first) void focus(first);
  }
);

// A tile added from the title bar while one fills the window is shown.
watch(
  () => tiles.length,
  (count, before) => count > before && fullscreenId.value && setFullscreen(null)
);

// Removing the fullscreen tile (or a page reload's restore) leaves nothing
// to show; drop back to the grid.
watch(
  () => fullscreenId.value !== null && !tiles.some((t) => t.id === fullscreenId.value),
  (gone) => gone && setFullscreen(null)
);

/** A click on a tile selects it. On a video it also plays it if it's
 * paused, or, once it's the selected one, pauses or plays it. */
function clickTile(id: string) {
  const tile = tiles.find((t) => t.id === id);
  const video = tile?.status === "playing" && tile.live === false;
  if (selectedId.value === id && video) return void togglePause(id);
  void focus(id);
  if (video && tile.paused) void togglePause(id);
}

/** The play button, or Play in the menu: also selects, so you hear it. */
function playVideo(id: string) {
  if (selectedId.value !== id) void focus(id);
  void togglePause(id);
}

const chat = useChat(tileActions, settings, updateSettings, fillsMonitor);
const chatterino = useChatterino(tileActions, fillsMonitor);

// T: the chat panel, with the sites' own chat, or Chatterino's if Settings
// says so. Shift+T, Chatterino's /watching following tiles, only then.
const chatPanelOpen = computed(() => (settings.chatInChatterino ? chatterino.panel.open.value : settings.chatOpen));
function toggleChatPanel(id: string | null) {
  if (settings.chatInChatterino) chatterino.panel.toggle(id);
  else chat.toggle();
}
function toggleFollow(id: string | null) {
  if (settings.chatInChatterino) chatterino.toggle(id);
}
/** Closes the chat panel and stops Chatterino following, for a switch
 * between the two kinds of chat. */
function resetChat() {
  if (settings.chatOpen) updateSettings({ chatOpen: false });
  if (chatterino.panel.open.value) chatterino.panel.toggle(null);
  if (chatterino.following.value) chatterino.toggle(null);
}

const { menu, menuItems } = useTileMenu(tileActions, {
  settings,
  fullscreenId,
  fillsMonitor,
  setFullscreen,
  playVideo,
  openFavorite,
  toggleFavorite,
  isFavorite: favs.isFavorite,
  chatInChatterino: () => settings.chatInChatterino,
  chatFollowing: chatterino.following,
  toggleChat: toggleFollow,
  chatPanelOpen,
  toggleChatPanel,
});

const addBar = ref<InstanceType<typeof AddStreamBar>>();

/** / or Ctrl+L, or a name pasted on the window: the add box, which isn't
 * there in fullscreen. */
async function focusAddBox(text?: string) {
  if (fillsMonitor.value) setFullscreen(null);
  await nextTick();
  addBar.value?.focus(text);
}

useShortcuts(tileActions, {
  menu,
  shortcutsOpen,
  settingsOpen,
  favoritesOpen,
  fullscreenId,
  fillsMonitor,
  setFullscreen,
  spotlight: () => settings.spotlight,
  toggleSpotlight,
  toggleChat: toggleFollow,
  toggleChatPanel,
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

// A link dragged in from a browser is added, unless it's dropped in the
// middle of a tile, or with Shift held anywhere on one: then it plays there
// instead. The host tells the page where the drag is and what's dropped
// (webview.rs).
interface DropTarget {
  tile: string | null;
  // The tile's middle, in the page's pixels.
  middle: Box | null;
  replace: boolean;
}
const linkDrag = ref<DropTarget | null>(null);

const anyDialog = () => settingsOpen.value || shortcutsOpen.value;

function dropTarget(x: number, y: number, shift: boolean): DropTarget {
  const tile = document.elementFromPoint(x, y)?.closest("[data-tile-id]");
  if (!tile) return { tile: null, middle: null, replace: false };
  const middle = middleOf(tile.getBoundingClientRect());
  return { tile: tile.getAttribute("data-tile-id"), middle, replace: shift || inside(middle, x, y) };
}

// The host can say where the drag is a thousand times a second (a fast
// mouse); the page shows the latest each frame.
let dragAt: [number, number, boolean] | null = null;

function dragged(x: number, y: number, shift: boolean) {
  if (anyDialog()) return;
  if (!dragAt) {
    requestAnimationFrame(() => {
      if (dragAt) linkDrag.value = dropTarget(...dragAt);
      dragAt = null;
    });
  }
  dragAt = [x, y, shift];
}

function dragEnded() {
  dragAt = null;
  linkDrag.value = null;
}

function dropped(text: string, x: number, y: number, shift: boolean) {
  dragEnded();
  const found = readStreams(text);
  if (!found || anyDialog()) return;
  const { tile, replace } = dropTarget(x, y, shift);
  // Dragged on purpose: a name counts too.
  if (!tile || !replace || found.items.length > 1) return addFound({ ...found, sure: true });
  void tileActions.replaceStream(tile, ...parseInput(found.items[0]), (newId) => {
    if (fullscreenId.value === tile) fullscreenId.value = newId;
  });
}

const drags = new Channel<{ left: true } | { x: number; y: number; shift: boolean; text?: string }>();
drags.onmessage = (news) => {
  if ("left" in news) return dragEnded();
  const [x, y] = [news.x / devicePixelRatio, news.y / devicePixelRatio];
  if (news.text === undefined) dragged(x, y, news.shift);
  else dropped(news.text, x, y, news.shift);
};
onMounted(() => void tell("listen_for_drags", { channel: drags }));

// The page's own drag events only come from DevTools (the smoke test), as
// the host keeps real drags to itself.
function onDragOver(e: DragEvent) {
  e.preventDefault();
  const types = e.dataTransfer?.types ?? [];
  if (types.includes("text/uri-list") || types.includes("text/plain")) dragged(e.clientX, e.clientY, e.shiftKey);
}

function onDrop(e: DragEvent) {
  e.preventDefault();
  const links = e.dataTransfer?.getData("text/uri-list").split(/\r?\n/).filter((l) => !l.startsWith("#")).join("\n");
  dropped(links || (e.dataTransfer?.getData("text/plain") ?? ""), e.clientX, e.clientY, e.shiftKey);
}

const dragEvents = { dragenter: onDragOver, dragover: onDragOver, drop: onDrop } as const;
onMounted(() => Object.entries(dragEvents).forEach(([name, f]) => window.addEventListener(name, f as EventListener)));
onUnmounted(() => Object.entries(dragEvents).forEach(([name, f]) => window.removeEventListener(name, f as EventListener)));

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
      v-show="!fillsMonitor"
      ref="addBar"
      :favorites-open="favoritesOpen"
      :update-available="updates.showDot.value"
      :suggestions="suggestions"
      @add="tileActions.addStream"
      @open="openFavorite"
      @toggle-favorites="favoritesOpen = !favoritesOpen"
      @open-settings="settingsOpen = true"
    />
    <div class="app-body">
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
      <template v-if="linkDrag">
        <div v-if="!linkDrag.replace" class="drop-hint">
          <span>Drop to add the stream · in the middle of a tile, or with Shift, to play it there</span>
        </div>
        <div
          v-if="linkDrag.middle"
          class="drop-middle"
          :class="{ active: linkDrag.replace }"
          :style="{
            left: `${linkDrag.middle.left}px`,
            top: `${linkDrag.middle.top}px`,
            width: `${linkDrag.middle.width}px`,
            height: `${linkDrag.middle.height}px`,
          }"
        >
          {{ linkDrag.replace ? "Drop to play it here" : "Drop here to play it in this tile" }}
        </div>
      </template>
      <div v-if="tiles.length === 0" class="empty-hint">
        Add a Twitch name, @YouTube handle, or link above, paste one, or drop one here to start watching.
      </div>
      <TileGrid
        v-else
        :tiles="tiles"
        :selected-id="selectedId"
        :fullscreen-id="fullscreenId"
        :spotlight="settings.spotlight"
        :debug="settings.debugInfo"
        :link-over-id="linkDrag?.replace ? linkDrag.tile : null"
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
    <ChatPanel
      v-if="chat.visible.value"
      :url="chat.url.value"
      :restarting="chat.restarting.value"
      :label="chat.tile.value && tileLabel(chat.tile.value)"
      :width="settings.chatWidth"
      @resize="(chatWidth) => updateSettings({ chatWidth })"
      @close="chat.toggle()"
    />
    <ChatterinoPanel
      v-else-if="chatterino.panel.visible.value"
      :label="chatterino.panel.channel.value"
      :message="chatterino.panel.message.value"
      :notice="chatterino.panel.notice.value"
      :hidden="settingsOpen || shortcutsOpen || chatterino.panel.message.value !== null"
      :width="settings.chatWidth"
      @resize="(chatWidth) => updateSettings({ chatWidth })"
      @close="chatterino.panel.toggle(null)"
      @dismiss="chatterino.panel.notice.value = null"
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

.app-body {
  display: flex;
  flex: 1;
  min-height: 0;
}

.grid-area {
  position: relative;
  flex: 1;
  min-width: 0;
}

.drop-hint {
  position: absolute;
  inset: 8px;
  z-index: 5;
  display: flex;
  align-items: flex-start;
  justify-content: center;
  border: 2px dashed #6a5cff;
  border-radius: 8px;
  background: rgba(17, 17, 17, 0.25);
  pointer-events: none;
}

.drop-hint span,
.drop-middle {
  font-size: 15px;
  background: rgba(17, 17, 17, 0.85);
  border-radius: 6px;
}

.drop-hint span {
  margin-top: 12px;
  padding: 6px 12px;
}

.drop-middle {
  position: fixed;
  z-index: 6;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 8px;
  text-align: center;
  border: 2px dashed #888;
  background: rgba(17, 17, 17, 0.6);
  pointer-events: none;
}

.drop-middle.active {
  border: 2px solid #fff;
  background: rgba(106, 92, 255, 0.6);
}

.empty-hint {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: #888;
}
</style>
