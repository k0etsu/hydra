// How the page talks to the host (host/src/ipc.rs), which adds
// window.__hostBridge before any of the page's scripts run.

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

/** For messages from the host. Passed as an argument of invoke(), it turns
 * into its number (toJSON), which the host sends to. */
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

// The host announces changes of the window's size, position and scale on
// channel 0; those of tiles start at 1. The host keeps one callback per
// channel, so this one fans out. Returns the function that stops `cb`.
const windowListeners = new Set<(info: WindowInfo) => void>();
let windowChannel = false;
export function onWindowChange(cb: (info: WindowInfo) => void): () => void {
  if (!windowChannel) {
    windowChannel = true;
    window.__hostBridge.registerChannel(0, (payload) => {
      for (const l of windowListeners) l(payload as WindowInfo);
    });
  }
  windowListeners.add(cb);
  return () => windowListeners.delete(cb);
}
