import { invoke } from "./bridge";

/** Writes to Hydra's log file (src-tauri/src/log.rs). */
export function log(message: string) {
  void invoke("log", { message }).catch(() => {});
}

export function logError(what: string, ...details: unknown[]) {
  console.error(what, ...details);
  log([what, ...details.map(String)].join(" "));
}

/** Errors nothing else caught. */
export function logUncaught() {
  window.addEventListener("error", (e) => logError("uncaught:", e.message, `${e.filename}:${e.lineno}`));
  window.addEventListener("unhandledrejection", (e) => logError("unhandled:", e.reason));
}

/** invoke(), for commands whose failure is only worth a line in the log. */
export async function tell(cmd: string, args?: Record<string, unknown>): Promise<void> {
  try {
    await invoke(cmd, args);
  } catch (e) {
    logError(`${cmd} failed`, e);
  }
}
