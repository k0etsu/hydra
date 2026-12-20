// Replaces @tauri-apps/api/core's invoke()/Channel — this app no longer has
// a wry-hosted webview for Tauri's ipc:// protocol to intercept (see
// src-tauri/src/host.rs and bridge.rs for why: the main window is now a
// manually composition-hosted WebView2, not one wry/Tauri created). Built
// directly on WebView2's own chrome.webview.postMessage/PostWebMessageAsJson
// primitives — the injected init script (BRIDGE_INIT_JS in host.rs) installs
// window.__hostBridge before any page script runs.

declare global {
  interface Window {
    __hostBridge: {
      invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown>;
      registerChannel(channelId: number, cb: (payload: unknown) => void): void;
    };
  }
}

let nextChannelId = 1;

export function invoke<T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return window.__hostBridge.invoke(cmd, args) as Promise<T>;
}

/** Drop-in replacement for @tauri-apps/api/core's Channel: passing an
 * instance as an invoke() arg serializes to its numeric id (via toJSON),
 * matching how the existing frontend code already uses it. */
export class Channel<T = unknown> {
  readonly id: number;
  onmessage: (payload: T) => void = () => {};

  constructor() {
    this.id = nextChannelId++;
    window.__hostBridge.registerChannel(this.id, (payload) => this.onmessage(payload as T));
  }

  toJSON(): number {
    return this.id;
  }
}

export interface WindowInfo {
  x: number;
  y: number;
  width: number;
  height: number;
  scale: number;
  maximized: boolean;
}

// Channel id 0 is reserved on the Rust side (bridge::WINDOW_CHANNEL_ID) for
// window position/size/DPI push notifications — never allocated to a normal
// per-tile Channel since those start at 1.
// The host keeps one callback per channel, so this one fans out.
const windowListeners: ((info: WindowInfo) => void)[] = [];
export function onWindowChange(cb: (info: WindowInfo) => void): void {
  if (windowListeners.length === 0) {
    window.__hostBridge.registerChannel(0, (payload) => {
      for (const l of windowListeners) l(payload as WindowInfo);
    });
  }
  windowListeners.push(cb);
}

/** Wraps a save so at most one runs at a time. A call made while one is in
 * flight doesn't start a second, overlapping write (the host runs each IPC
 * call on its own thread, so they could finish out of order); it just
 * makes the in-flight one save again once it finishes, so the latest
 * state always lands last. */
export function serializedSave(save: () => Promise<unknown>): () => Promise<void> {
  let running: Promise<void> | null = null;
  let again = false;
  return function run(): Promise<void> {
    if (running) {
      again = true;
      return running;
    }
    running = (async () => {
      do {
        again = false;
        try {
          await save();
        } catch (e) {
          console.error("save failed", e);
        }
      } while (again);
      running = null;
    })();
    return running;
  };
}
