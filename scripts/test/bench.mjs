// npm run bench: what Hydra costs with 1, 4 and 9 tiles of 1080p60 video, and
// with 4 paused ones. For comparing before and after a change on the same PC;
// close other heavy programs first. `npm run bench -- sw` measures the
// software renderer; a number (`-- 4`) measures only that many tiles. Hydra's
// environment variables apply, like HYDRA_HWDEC. See app.mjs.
import { execFile } from "node:child_process";
import { cpus } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { launch, serve, sleep, testVideo } from "./app.mjs";

const run = promisify(execFile);
const video = testVideo({ name: "bench-1080p60-8M", size: "1920x1080", fps: 60, seconds: 240, bitrate: "8M" });
const server = await serve([video]);
const env = process.argv.includes("sw") ? { HYDRA_FORCE_SW: "1" } : {};

const only = Number(process.argv.slice(2).find((a) => /^\d+$/.test(a)));
const runs = only ? [[`${only} tiles`, only, true]] : [["1 tile", 1, true], ["4 tiles", 4, true], ["9 tiles", 9, true], ["4 paused", 4, false]];

const rows = {};
try {
  for (const [name, count, play] of runs) {
    const app = await launch({ env, tiles: Array.from({ length: count }, (_, i) => ({ id: `t${i}`, url: server.url(video, `?${i}`) })) });
    try {
      const window = app.sinceStart();
      await app.until(`document.querySelectorAll("button.paused").length === ${count}`, "all tiles", 30000);
      const ready = app.sinceStart();
      if (play) await app.evaluate(`document.querySelectorAll("button.paused").forEach((b) => b.click())`);
      await sleep(5000); // buffers fill, playback settles
      const { stdout } = await run("powershell", ["-NoProfile", "-File", join(import.meta.dirname, "usage.ps1"), "-Id", String(app.pid)]);
      const u = JSON.parse(stdout);
      const debug = await app.evaluate(`document.querySelector(".debug-info").textContent`);
      const { ms } = await app.close();
      rows[name] = {
        "CPU cores": u.cores.toFixed(2), "CPU %": u.cpuPercent.toFixed(1), "GPU %": u.gpuPercent.toFixed(1), "decode %": u.decodePercent.toFixed(1),
        "hydra MB": Math.round(u.hydraMB), "total MB": Math.round(u.totalMB), "VRAM MB": Math.round(u.vramMB),
        "window s": (window / 1000).toFixed(1), "tiles ready s": (ready / 1000).toFixed(1), "close s": (ms / 1000).toFixed(1), via: debug,
      };
    } finally {
      await app.dispose();
    }
  }
} finally {
  server.close();
}
console.log(`${cpus()[0].model.trim()}, ${cpus().length} threads; 1080p60 H.264 at 8 Mbps`);
console.table(rows);
