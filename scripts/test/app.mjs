// Runs the release build for the smoke test and benchmark, straight from the
// build folder (so a Hydra you have open from release/ isn't in the way):
// its own data and temp folders, local test videos instead of the network,
// and input over the DevTools protocol, so it doesn't touch your own Hydra,
// mouse or keyboard.
import { execFile, execFileSync, spawn } from "node:child_process";
import { createReadStream, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createServer as createSocket } from "node:net";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";

const root = join(import.meta.dirname, "..", "..");
// HYDRA_EXE: another build, e.g. an older release to compare with.
const exe = process.env.HYDRA_EXE ?? join(root, "host", "target", "release", "hydra.exe");
const ffmpeg = join(root, "host", "tools", "streamlink", "ffmpeg", "ffmpeg.exe");
const cache = join(root, "node_modules", ".cache", "hydra-test");

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** A generated test video, kept between runs. The tags are the ones mpv's
 * YouTube support sets, so Hydra treats it as an upload, or, with live, as a
 * live stream. With subtitles, it has an English and a French track. */
export function testVideo({ name, size, fps, seconds, bitrate, live = false, subtitles = false }) {
  const file = join(cache, `${name}.mkv`);
  if (existsSync(file)) return file;
  mkdirSync(cache, { recursive: true });
  const partial = join(cache, `${name}.partial.mkv`);
  const subs = subtitles ? ["English", "French"].map((language) => subtitleFile(language, seconds)) : [];
  execFileSync(ffmpeg, [
    "-loglevel", "error", "-y",
    "-f", "lavfi", "-i", `testsrc2=size=${size}:rate=${fps}:duration=${seconds}`,
    "-f", "lavfi", "-i", `sine=frequency=440:duration=${seconds}`,
    ...subs.flatMap((s) => ["-i", s]),
    ...(subtitles ? ["-map", "0", "-map", "1", "-map", "2", "-map", "3", "-c:s", "srt",
      "-metadata:s:s:0", "language=eng", "-metadata:s:s:1", "language=fre"] : []),
    "-c:v", "libx264", "-preset", "ultrafast", "-g", String(fps), "-pix_fmt", "yuv420p",
    "-b:v", bitrate, "-minrate", bitrate, "-maxrate", bitrate, "-bufsize", bitrate, "-x264-params", "nal-hrd=cbr",
    "-c:a", "aac",
    "-metadata", "uploader=Test channel", "-metadata", `title=${name}`,
    ...(live ? ["-metadata", "ytdl_is_live=true"] : []),
    partial,
  ]);
  renameSync(partial, file);
  return file;
}

/** A cue every two seconds: "English 1", "English 2"… */
function subtitleFile(language, seconds) {
  const time = (s) => `00:${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")},000`;
  const cues = Array.from({ length: seconds / 2 }, (_, i) => `${i + 1}\n${time(i * 2)} --> ${time(i * 2 + 2)}\n${language} ${i + 1}\n`);
  const file = join(cache, `${language}.srt`);
  writeFileSync(file, cues.join("\n"));
  return file;
}

/** One-second pieces of a video, for a live playlist. */
export function segments(video, count) {
  const dir = join(cache, `${basename(video, ".mkv")}-${count}-segments`);
  if (!existsSync(dir)) {
    const partial = mkdtempSync(join(cache, "partial-"));
    execFileSync(ffmpeg, ["-loglevel", "error", "-i", video, "-t", String(count), "-c", "copy", "-f", "segment",
      "-segment_time", "1", "-segment_format", "mpegts", join(partial, "seg%03d.ts")]);
    renameSync(partial, dir);
  }
  return Array.from({ length: count }, (_, i) => join(dir, `seg${String(i).padStart(3, "0")}.ts`));
}

/** The stand-in tools folder with fake-streamlink.rs. */
export function fakeTools() {
  const dir = join(cache, "tools");
  const source = join(import.meta.dirname, "fake-streamlink.rs");
  const out = join(dir, "streamlink.exe");
  if (!existsSync(out) || statSync(out).mtimeMs < statSync(source).mtimeMs) {
    mkdirSync(dir, { recursive: true });
    execFileSync("rustc", ["-O", "-o", out, source], { cwd: dir });
  }
  return dir;
}

/** Serves files with range requests, so mpv can seek. pages: path -> function
 * returning a text body. */
export async function serve(files, pages = {}) {
  const byName = new Map(files.map((f) => [`/${basename(f)}`, f]));
  const server = createServer((req, res) => {
    const path = new URL(req.url, "http://x").pathname;
    if (pages[path]) return res.writeHead(200, { "Content-Type": "application/vnd.apple.mpegurl" }).end(pages[path]());
    const file = byName.get(path);
    if (!file) return res.writeHead(404).end();
    const { size } = statSync(file);
    const range = req.headers.range?.match(/bytes=(\d+)-(\d*)/);
    const start = range ? Number(range[1]) : 0;
    const end = range?.[2] ? Number(range[2]) : size - 1;
    if (start >= size) return res.writeHead(416, { "Content-Range": `bytes */${size}` }).end();
    res.writeHead(range ? 206 : 200, {
      "Accept-Ranges": "bytes",
      "Content-Length": end - start + 1,
      "Content-Type": "video/x-matroska",
      ...(range ? { "Content-Range": `bytes ${start}-${end}/${size}` } : {}),
    });
    const stream = createReadStream(file, { start, end });
    stream.on("error", () => res.destroy());
    res.on("close", () => stream.destroy());
    stream.pipe(res);
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const { port } = server.address();
  return {
    origin: `http://127.0.0.1:${port}`,
    url: (file, query = "") => `http://127.0.0.1:${port}/${basename(file)}${query}`,
    close: () => (server.closeAllConnections(), server.close()),
  };
}

async function freePort() {
  const s = createSocket();
  await new Promise((r) => s.listen(0, "127.0.0.1", r));
  const { port } = s.address();
  await new Promise((r) => s.close(r));
  return port;
}

const KEYS = {
  Escape: 27, " ": 32, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Enter: 13, "/": 191,
};

/** tiles to restore at startup: [{id, url}], or {id, platform, channel}. */
/** What Windows says about a test copy's window (window.ps1). */
export function windowState(app, ...args) {
  const script = join(root, "scripts", "test", "window.ps1");
  return new Promise((resolve, reject) =>
    execFile("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, "-Id", app.pid, ...args], (e, out) =>
      e ? reject(e) : resolve(JSON.parse(out))
    )
  );
}

/** files: data files from an earlier run, by name. */
export async function launch({ tiles, env = {}, settings = {}, files = {} }) {
  if (!existsSync(exe)) throw new Error("no release build: run npm run build:release first");
  const dir = mkdtempSync(join(tmpdir(), "hydra-test-"));
  const data = join(dir, "appdata", "hydra");
  mkdirSync(data, { recursive: true });
  mkdirSync(join(dir, "temp"));
  writeFileSync(join(data, "layout.json"), JSON.stringify(tiles.map((t) => ({ id: t.id, platform: t.platform ?? "youtube", channel: t.channel ?? t.url }))));
  writeFileSync(join(data, "settings.json"), JSON.stringify({ checkUpdates: false, debugInfo: true, ...settings }));
  for (const [name, contents] of Object.entries(files)) writeFileSync(join(data, name), JSON.stringify(contents));
  writeFileSync(join(data, "yt-dlp-updated"), ""); // no yt-dlp update either

  const port = await freePort();
  const started = performance.now();
  const child = spawn(exe, [], {
    stdio: "ignore",
    env: {
      ...process.env,
      APPDATA: join(dir, "appdata"),
      TEMP: join(dir, "temp"),
      TMP: join(dir, "temp"),
      // Nor Twitch's API (stream uptimes): see answer().
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --host-resolver-rules="MAP gql.twitch.tv ~NOTFOUND"`,
      ...env,
    },
  });
  const exited = new Promise((r) => child.once("exit", (code) => r(code)));

  async function cleanUp() {
    // WebView2's processes let go of the profile a moment after the app.
    for (let i = 0; i < 20; i++) {
      try {
        return rmSync(dir, { recursive: true, force: true });
      } catch {
        await sleep(250);
      }
    }
  }

  try {
    let page;
    for (let i = 0; !page; i++) {
      if (i > 100 || child.exitCode !== null) throw new Error("Hydra didn't start");
      await sleep(150);
      const targets = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json(), () => []);
      page = targets.find((t) => t.type === "page" && t.url.startsWith("https://hydra.example"));
    }
    const ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((r, j) => ((ws.onopen = r), (ws.onerror = j)));
    let nextId = 1;
    const pending = new Map();
    const handlers = new Map();
    ws.onmessage = (e) => {
      const m = JSON.parse(e.data);
      if (m.method) return handlers.get(m.method)?.(m.params);
      pending.get(m.id)?.(m);
      pending.delete(m.id);
    };
    const send = (method, params) =>
      new Promise((resolve, reject) => {
        const id = nextId++;
        pending.set(id, (m) => (m.error ? reject(new Error(m.error.message)) : resolve(m.result)));
        ws.send(JSON.stringify({ id, method, params }));
      });

    async function evaluate(expression) {
      const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
      if (r.exceptionDetails) throw new Error(`${expression}\n${r.exceptionDetails.exception?.description}`);
      return r.result.value;
    }
    const mouse = (type, x, y, more = {}) => send("Input.dispatchMouseEvent", { type, x, y, ...more });

    const app = {
      pid: child.pid,
      sinceStart: () => performance.now() - started,
      evaluate,
      /** Waits until the expression is truthy and returns it. */
      async until(expression, what = expression, ms = 15000) {
        for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
          const v = await evaluate(expression);
          if (v) return v;
        }
        throw new Error(`timed out waiting for: ${what}`);
      },
      /** Clicks an element at a fraction of its size (default: centre). */
      async click(selector, { fx = 0.5, fy = 0.5, button = "left" } = {}) {
        const p = await evaluate(
          `(() => { const r = document.querySelector(${JSON.stringify(selector)})?.getBoundingClientRect(); return r && [r.left + r.width * ${fx}, r.top + r.height * ${fy}]; })()`
        );
        if (!p) throw new Error(`nothing to click: ${selector}`);
        await mouse("mouseMoved", ...p);
        await mouse("mousePressed", ...p, { button, clickCount: 1 });
        await mouse("mouseReleased", ...p, { button, clickCount: 1 });
      },
      async wheel(selector, notches) {
        const p = await evaluate(
          `(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 3]; })()`
        );
        for (let i = 0; i < Math.abs(notches); i++) await mouse("mouseWheel", ...p, { deltaX: 0, deltaY: notches < 0 ? 100 : -100 });
      },
      async key(key, { ctrl = false, shift = false } = {}) {
        const code = KEYS[key] ?? key.toUpperCase().charCodeAt(0);
        const event = { key, windowsVirtualKeyCode: code, modifiers: (ctrl ? 2 : 0) | (shift ? 8 : 0) };
        // Enter types a character, which is what submits a form.
        await send("Input.dispatchKeyEvent", key === "Enter" ? { type: "keyDown", text: "\r", ...event } : { type: "rawKeyDown", ...event });
        await send("Input.dispatchKeyEvent", { type: "keyUp", ...event });
      },
      /** Answers the page's requests to urlPattern ("https://gql.twitch.tv/*")
       * with json, as that server would. */
      async answer(urlPattern, json) {
        const headers = [["Content-Type", "application/json"], ["Access-Control-Allow-Origin", "*"], ["Access-Control-Allow-Headers", "*"]];
        handlers.set("Fetch.requestPaused", ({ requestId }) =>
          send("Fetch.fulfillRequest", {
            requestId,
            responseCode: 200,
            responseHeaders: headers.map(([name, value]) => ({ name, value })),
            body: Buffer.from(JSON.stringify(json)).toString("base64"),
          })
        );
        await send("Fetch.enable", { patterns: [{ urlPattern }] });
      },
      /** Pastes text, as Ctrl+V on the window would, without the clipboard. */
      paste: (text) =>
        evaluate(`(() => { const d = new DataTransfer(); d.setData("text/plain", ${JSON.stringify(text)}); document.activeElement.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); })()`),
      /** Drags something in from another app and drops it on an element, at
       * a fraction of its size (default: centre): items [{mimeType, data}],
       * or files (paths). over() runs mid-drag. */
      async drop(selector, { items = [], files, over, fx = 0.5, fy = 0.5, shift = false } = {}) {
        const p = await evaluate(
          `(() => { const r = document.querySelector(${JSON.stringify(selector)})?.getBoundingClientRect(); return r && [r.left + r.width * ${fx}, r.top + r.height * ${fy}]; })()`
        );
        if (!p) throw new Error(`nothing to drop on: ${selector}`);
        const data = { items, files, dragOperationsMask: 1 | 2 };
        const drag = (type) => send("Input.dispatchDragEvent", { type, x: p[0], y: p[1], data, modifiers: shift ? 8 : 0 });
        await drag("dragEnter");
        await drag("dragOver");
        await over?.();
        await drag("drop");
      },
      /** The page only: video is drawn outside it. */
      async screenshot(file) {
        writeFileSync(file, Buffer.from((await send("Page.captureScreenshot", {})).data, "base64"));
      },
      log: () => readFileSync(join(data, "hydra.log"), "utf8"),
      dataFile: (name) => JSON.parse(readFileSync(join(data, name), "utf8")),
      /** Closes the window like its ✕ does; returns {code, ms}. */
      async close() {
        const start = Date.now();
        await evaluate(`void window.__hostBridge.invoke("window_control", { action: "close" })`).catch(() => {});
        const code = await Promise.race([exited, sleep(10000).then(() => "still running after 10s")]);
        return { code, ms: Date.now() - start };
      },
      async dispose() {
        ws.close();
        if (child.exitCode === null) child.kill();
        await exited;
        await cleanUp();
      },
    };
    await app.until(`!!window.__hostBridge && !!document.querySelector(".add-bar")`, "the page");
    return app;
  } catch (e) {
    child.kill();
    await exited;
    await cleanUp();
    throw e;
  }
}
