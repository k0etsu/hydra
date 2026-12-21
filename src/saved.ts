import { invoke } from "./bridge";
import { logError } from "./log";

/** Wraps a save so at most one runs at a time. A call made while one is
 * running makes it save once more when it's done, so the latest state always
 * lands last, without a write for every step of a slider. */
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
          logError("save failed", e);
        }
      } while (again);
      running = null;
    })();
    return running;
  };
}

/** Something the host keeps in a file of its own: loaded once, when it's
 * first needed, and saved after changing what get() gives out. */
function saved<T, Raw>(name: string, parse: (raw: Raw | null) => T, args: (value: T) => Record<string, unknown>) {
  let loading: Promise<T> | null = null;
  function get(): Promise<T> {
    loading ??= invoke<Raw | null>(`load_${name}`)
      .then(parse)
      .catch((e) => {
        logError(`load_${name} failed`, e);
        return parse(null);
      });
    return loading;
  }
  return { get, save: serializedSave(async () => invoke(`save_${name}`, args(await get()))) };
}

// What's remembered per channel. Keys: volumeKey in links.ts.
const numbers = (raw: Record<string, number> | null) => new Map(Object.entries(raw ?? {}));
export const savedVolumes = saved("volumes", numbers, (volumes) => ({ volumes: Object.fromEntries(volumes) }));
export const savedQualities = saved("qualities", numbers, (q) => ({ qualities: Object.fromEntries(q) }));
/** Channels with the compressor on. */
export const savedCompressed = saved(
  "compressed",
  (raw: string[] | null) => new Set(raw ?? []),
  (channels) => ({ channels: [...channels] })
);
