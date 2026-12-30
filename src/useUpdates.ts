import { logError } from "./log";
import { computed, ref } from "vue";
import { Channel, invoke } from "./bridge";
import type { Settings } from "./useSettings";

const CURRENT_VERSION = __APP_VERSION__;
const RELEASES_API = "https://api.github.com/repos/k0etsu/hydra/releases/latest";
const RELEASES_PAGE = "https://github.com/k0etsu/hydra/releases/latest";
const CHECK_EVERY_MS = 24 * 60 * 60 * 1000;
// The release's zip for this PC (release.yml).
const ASSET = /-windows-x64\.zip$/;

interface Release {
  tag_name: string;
  html_url: string;
  assets: { name: string; browser_download_url: string; size: number; digest: string | null }[];
}

/** Updating in place (host/src/update.rs): downloading, then ready to
 * restart into the new version. */
export type UpdateStage =
  | { step: "idle" }
  | { step: "downloading"; done: number; size: number }
  | { step: "ready" }
  | { step: "failed"; message: string };

/** Whether version a ("0.3.0") is newer than b. A release is newer than its
 * own candidates ("1.0.0-rc.1"). */
export function isNewer(a: string, b: string): boolean {
  const [coreA, candidateA] = a.split("-");
  const [coreB, candidateB] = b.split("-");
  const pa = coreA.split(".").map((n) => parseInt(n, 10) || 0);
  const pb = coreB.split(".").map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    if ((pa[i] ?? 0) !== (pb[i] ?? 0)) return (pa[i] ?? 0) > (pb[i] ?? 0);
  }
  return !candidateA && !!candidateB;
}

/** Looks for a newer Hydra release: every time Hydra starts and once a day
 * while it stays open, in the background, with one request to GitHub's public API (which
 * leaves out pre-releases). Never interrupts anything: a newer release only
 * puts a dot on the gear, and the Updates section in Settings says more. */
export function useUpdates(
  settings: Settings,
  update: (changes: Partial<Settings>) => void,
  settingsLoaded: Promise<unknown>
) {
  const checking = ref(false);
  const failed = ref(false);
  const stage = ref<UpdateStage>({ step: "idle" });

  const available = computed(() => !!settings.latestVersion && isNewer(settings.latestVersion, CURRENT_VERSION));
  const showDot = computed(
    () => settings.checkUpdates && available.value && settings.latestVersion !== settings.skippedVersion
  );

  async function check() {
    if (checking.value) return;
    checking.value = true;
    failed.value = false;
    try {
      await latestRelease();
    } catch (e) {
      logError("update check failed", e);
      failed.value = true;
    } finally {
      checking.value = false;
    }
  }

  // Development builds don't check by themselves (Check now still works).
  const autoCheck = () => settings.checkUpdates && !import.meta.env.DEV;
  // Every launch: a release can come out at any time, and one request per
  // start is nothing.
  void settingsLoaded.then(() => {
    if (autoCheck()) void check();
  });
  // And daily while Hydra stays open, which can be for days.
  setInterval(() => {
    if (autoCheck() && (settings.lastUpdateCheck === null || Date.now() - settings.lastUpdateCheck > CHECK_EVERY_MS)) {
      void check();
    }
  }, 60 * 60 * 1000);

  async function latestRelease(): Promise<Release> {
    const res = await fetch(RELEASES_API, { headers: { Accept: "application/vnd.github+json" } });
    if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
    const release = (await res.json()) as Release;
    update({
      lastUpdateCheck: Date.now(),
      latestVersion: release.tag_name.replace(/^v/, ""),
      latestUrl: release.html_url,
    });
    return release;
  }

  /** Downloads the latest release next to Hydra, for restart() to switch to. */
  async function download() {
    if (stage.value.step === "downloading") return;
    stage.value = { step: "downloading", done: 0, size: 0 };
    try {
      const asset = (await latestRelease()).assets.find((a) => ASSET.test(a.name));
      if (!asset?.digest) throw new Error("the release has no download for Windows");
      const events = new Channel<{ downloaded: number; size: number }>();
      events.onmessage = ({ downloaded, size }) => (stage.value = { step: "downloading", done: downloaded, size });
      await invoke("download_update", { url: asset.browser_download_url, digest: asset.digest, size: asset.size, events });
      stage.value = { step: "ready" };
    } catch (e) {
      logError("update download failed", e);
      stage.value = { step: "failed", message: e instanceof Error ? e.message : String(e) };
    }
  }

  /** Closes Hydra, which the new version replaces and then opens again. */
  function restart() {
    invoke("apply_update").catch((e) => {
      logError("apply_update failed", e);
      stage.value = { step: "failed", message: e instanceof Error ? e.message : String(e) };
    });
  }

  function openRelease() {
    const url = settings.latestUrl ?? RELEASES_PAGE;
    invoke("open_url", { url }).catch((e) => logError("open_url failed", e));
  }

  function skip() {
    update({ skippedVersion: settings.latestVersion });
  }

  return { currentVersion: CURRENT_VERSION, checking, failed, available, showDot, stage, check, download, restart, openRelease, skip };
}

export type Updates = ReturnType<typeof useUpdates>;
