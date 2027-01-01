// npm run smoke: builds a release exe and drives it through its main
// features on both renderers, and through streams that fail, all at once.
// Works offline; about half a minute plus the build. See app.mjs.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fakeTools, launch, release, segments, serve, sleep, testVideo, windowState } from "./app.mjs";

const LENGTH = 90;
const spec = { size: "1280x720", fps: 30, seconds: LENGTH, bitrate: "2M" };
const video = testVideo({ name: "smoke-video", ...spec });
const small = testVideo({ name: "smoke-360p", ...spec, size: "640x360" });
const live = testVideo({ name: "smoke-live", live: true, ...spec });
const liveSegments = segments(live, 12);

// A live stream that quietly stops: after a few seconds its playlist no
// longer grows, with nothing else to say so.
let liveStart = null;
function livePlaylist() {
  liveStart ??= Date.now();
  const first = Math.min(Math.floor((Date.now() - liveStart) / 1000), liveSegments.length - 4);
  const pieces = liveSegments.slice(first, first + 4).map((f) => `#EXTINF:1.0,\n${f.split(/[\\/]/).pop()}`);
  return `#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:${first}\n${pieces.join("\n")}\n`;
}
const server = await serve([video, small, live, ...liveSegments], { "/live.m3u8": livePlaylist });

const V = '[data-tile-id="video"]';
const L = '[data-tile-id="live"]';
const q = (sel) => `document.querySelector('${sel}')`;
const seconds = (t) => t.split(":").reduce((a, b) => a * 60 + Number(b), 0);

async function run(name, env, settings = {}) {
  const app = await launch({
    env,
    settings,
    tiles: [
      { id: "video", url: server.url(video) },
      { id: "live", url: server.url(live) },
    ],
  });
  const position = async () => seconds((await app.evaluate(`${q(V + " .tile-time")}.textContent`)).split("/")[0].trim());
  const paused = () => app.evaluate(`!!${q(V + " button.paused")}`);
  const near = async (want, what) => {
    let at;
    for (let i = 0; i < 30; i++, await sleep(100)) if (Math.abs((at = await position()) - want) <= 2) return;
    assert.fail(`${what}: at ${at}s, expected about ${want}s`);
  };
  const steps = {
    async "video loads paused at the start"() {
      await app.until(`${q(V + " button.paused")} && ${q(V + " .timeline")}`, "the paused video");
      assert.equal(await position(), 0);
      assert.equal(await app.evaluate(`${q(V + " .length")}.textContent`), "1:30");
    },
    async "live stream plays, without a timeline"() {
      await app.until(`!${q(L + " .tile-overlay")}`, "the live tile");
      assert.equal(await app.evaluate(`!!${q(L + " .timeline")} || !!${q(L + " button.paused")}`), false);
    },
    async "uses the expected renderer"() {
      const text = await app.until(`${q(V + " .debug-info")}?.textContent`);
      assert.match(text, env.HYDRA_FORCE_SW ? /^software render/ : /^GPU/);
      // ANGLE's decoder, which hands frames over without a copy.
      if (settings.angle) await app.until(`${q(V + " .debug-info")}?.textContent.startsWith("GPU · d3d11va ·")`, "d3d11va");
    },
    async "play button plays and selects"() {
      await app.click(`${V} button.paused`);
      await app.until(`${q(V)}.classList.contains("focused") && !${q(V + " button.paused")}`, "playback");
      const from = await position();
      await sleep(2200);
      assert.ok((await position()) > from, "position should advance");
    },
    async "space pauses, clicking the selected video plays"() {
      await app.key(" ");
      await app.until(`${q(V + " button.paused")}`, "pause");
      const at = await position();
      await sleep(1200);
      assert.equal(await position(), at);
      await app.click(V, { fx: 0.25, fy: 0.3 });
      await app.until(`!${q(V + " button.paused")}`, "playing again");
      await app.key(" ");
      await app.until(`${q(V + " button.paused")}`, "pause");
    },
    async "clicking a paused video in another tile selects and plays it"() {
      await app.click(L, { fx: 0.25, fy: 0.3 });
      await app.until(`${q(L)}.classList.contains("focused")`, "the live tile selected");
      await app.click(V, { fx: 0.25, fy: 0.3 });
      await app.until(`${q(V)}.classList.contains("focused") && !${q(V + " button.paused")}`, "the video selected and playing");
      await app.key(" ");
      await app.until(`${q(V + " button.paused")}`, "pause");
    },
    async "arrow keys skip"() {
      let at = await position();
      for (const [key, by] of [["ArrowRight", 5], ["ArrowLeft", -5], ["ArrowUp", 60], ["ArrowDown", -60]]) {
        await app.key(key);
        await near((at = Math.max(0, at + by)), key);
      }
    },
    async "skips in a row show how far they went in all"() {
      await new Promise((r) => setTimeout(r, 1000));
      const at = await position();
      for (let i = 0; i < 4; i++) await app.key("ArrowRight");
      await app.until(`${q(V + " .flash")}?.textContent === "+20 s"`, "+20 s");
      await near(at + 20, "four skips");
    },
    async "timeline click jumps"() {
      await app.click(`${V} .timeline`, { fx: 0.5 });
      await near(LENGTH / 2, "timeline");
      assert.ok(await paused(), "should stay paused");
    },
    async "video ends, reload plays it again"() {
      await app.click(`${V} .timeline`, { fx: 0.99 });
      await app.key(" ");
      await app.until(`${q(V + " .tile-overlay")}?.textContent.includes("ended")`, "the end");
      await app.click(`${V} [title="Reload stream"]`);
      await app.until(`!${q(V + " .tile-overlay")}`, "reload");
      await sleep(2200);
      assert.ok(!(await paused()) && (await position()) > 0, "should play after a reload");
    },
    async "a live tile can't be paused"() {
      await app.click(L, { fx: 0.25, fy: 0.3 });
      await app.key(" ");
      await sleep(300);
      assert.equal(await app.evaluate(`!!${q(L + " button.paused")}`), false);
      assert.equal(await app.evaluate(`!!${q(V + ' [title="Unmute"]')}`), true, "the video should be muted now");
    },
    async "rapid commands land in the order they were sent"() {
      for (let round = 1; round <= 5; round++) {
        await app.evaluate(
          `Promise.all(Array.from({ length: 40 }, (_, i) => window.__hostBridge.invoke("save_volumes", { volumes: { x: i } })))`
        );
        assert.deepEqual(app.dataFile("volumes.json"), { x: 39 });
      }
    },
    async "scrolling sets and saves the volume"() {
      await app.wheel(V, -5);
      await app.until(`${q(V + " .volume")}.title.startsWith("Volume 90%")`, "volume 90%");
      await sleep(300);
      assert.deepEqual(Object.values(app.dataFile("volumes.json")), [90]);
    },
    async "pressing the volume slider or timeline starts no text selection or drag"() {
      // The press's default action: selecting text, or dragging a selection
      // there is, which took the drag away from the slider.
      const pressed = (selector) =>
        app.evaluate(`(() => {
          const e = new PointerEvent("pointerdown", { button: 0, bubbles: true, cancelable: true, pointerId: 1 });
          ${q(selector)}.dispatchEvent(e);
          ${q(selector)}.dispatchEvent(new PointerEvent("pointerup", { button: 0, bubbles: true, pointerId: 1 }));
          return e.defaultPrevented;
        })()`);
      assert.equal(await pressed(V + " .volume"), true);
      assert.equal(await pressed(V + " .timeline"), true);
    },
    async "right-click menu opens and Esc closes it"() {
      await app.click(V, { fx: 0.25, fy: 0.3, button: "right" });
      await app.until(`${q("[role=menu]")}?.innerText.includes("Copy link")`, "the menu");
      await app.key("Escape");
      await app.until(`!${q("[role=menu]")}`, "the menu to close");
    },
    async "fullscreen and back"() {
      const size = "innerWidth + 'x' + innerHeight";
      const before = await app.evaluate(size);
      await app.key("f");
      await app.until(`innerWidth === screen.width && innerHeight === screen.height`, "fullscreen");
      assert.equal(await app.evaluate(`${q(V)}.getBoundingClientRect().width`), 0, "other tiles should hide");
      await app.key("Escape");
      await app.until(`${size} === ${JSON.stringify(before)}`, "the window's old size");
    },
    async "a tile fills the window and back"() {
      const size = "innerWidth + 'x' + innerHeight";
      const before = await app.evaluate(size);
      await app.key("d");
      await app.until(`${q(V)}.getBoundingClientRect().width === 0`, "other tiles to hide");
      assert.equal(await app.evaluate(size), before, "the window should keep its size");
      assert.ok(await app.evaluate(`${q('[title="Settings"]')}.getBoundingClientRect().width > 0`), "the title bar should stay");
      await app.key("d");
      await app.until(`${q(V)}.getBoundingClientRect().width > 0`, "all tiles again");
    },
    async "dialogs open and close"() {
      await app.click('[title="Settings"]');
      await app.until(q(".dialog"), "Settings");
      await app.key("Escape");
      await app.until(`!${q(".dialog")}`, "Settings to close");
      await app.key("?");
      await app.until(q(".dialog"), "the shortcuts");
      await app.key("?");
      await app.until(`!${q(".dialog")}`, "the shortcuts to close");
    },
    async "ctrl+arrows select tiles, with shift they move"() {
      const order = () => app.evaluate(`[...document.querySelectorAll("[data-tile-id]")].map((t) => t.dataset.tileId).join()`);
      const selected = () => app.evaluate(`document.querySelector(".tile.focused")?.dataset.tileId`);
      await app.key("ArrowLeft", { ctrl: true });
      assert.equal(await selected(), "video");
      await app.key("ArrowRight", { ctrl: true });
      assert.equal(await selected(), "live");
      await app.key("ArrowLeft", { ctrl: true, shift: true });
      await app.until(`${JSON.stringify("live,video")} === [...document.querySelectorAll("[data-tile-id]")].map((t) => t.dataset.tileId).join()`, "the swap");
      assert.equal(await selected(), "live");
      await sleep(300);
      assert.deepEqual(app.dataFile("layout.json").map((t) => t.id), ["live", "video"]);
      await app.key("ArrowLeft", { ctrl: true, shift: true });
      await sleep(200);
      assert.equal(await order(), "live,video", "nothing further left");
    },
    async "selecting another tile pauses a video, if the setting is on"() {
      const playThenLeave = async () => {
        // Selected and playing.
        if (await paused()) await app.click(`${V} button.paused`);
        else await app.click(V, { fx: 0.25, fy: 0.3 });
        await app.until(`${q(V)}.classList.contains("focused") && !${q(V + " button.paused")}`, "playback");
        await app.click(L, { fx: 0.25, fy: 0.3 });
        await app.until(`${q(L)}.classList.contains("focused")`, "the live tile selected");
        await sleep(800);
      };
      await playThenLeave();
      assert.equal(await paused(), false, "off: it keeps playing");
      await app.click('[title="Settings"]');
      await app.until(q(".dialog"), "Settings");
      await app.evaluate(`[...document.querySelectorAll(".toggle-row")].find((r) => r.innerText.includes("Pause when you select")).querySelector("input").id = "pause-on-leave"`);
      await app.click("#pause-on-leave");
      await app.key("Escape");
      await app.until(`!${q(".dialog")}`, "Settings to close");
      await playThenLeave();
      await app.until(q(V + " button.paused"), "the video to pause");
      await sleep(300);
      assert.equal(app.dataFile("settings.json").pauseOnLeave, true);
    },
    async "one big tile with the others along the bottom"() {
      const order = () => app.evaluate(`[...document.querySelectorAll("[data-tile-id]")].map((t) => t.dataset.tileId).join()`);
      const height = (sel) => app.evaluate(`${q(sel)}.getBoundingClientRect().height`);
      await app.key("s");
      await app.until(`${q(L)}.getBoundingClientRect().height > 2 * ${q(V)}.getBoundingClientRect().height`, "the selected tile big");
      assert.equal(await order(), "live,video");
      await app.click(V, { fx: 0.25, fy: 0.3 });
      await app.until(`${q(V)}.classList.contains("focused") && ${q(V)}.getBoundingClientRect().height > 2 * ${q(L)}.getBoundingClientRect().height`, "the clicked tile swapped in");
      assert.equal(await order(), "video,live");
      await app.key("ArrowRight", { ctrl: true });
      await app.until(`${q(L)}.classList.contains("focused") && ${q(L)}.getBoundingClientRect().height > 2 * ${q(V)}.getBoundingClientRect().height`, "the next tile brought in");
      await sleep(300);
      assert.equal(app.dataFile("settings.json").spotlight, true);
      await app.key("s");
      await app.until(`Math.abs(${q(L)}.getBoundingClientRect().height - ${q(V)}.getBoundingClientRect().height) < 2`, "the grid again");
      assert.equal(Math.round(await height(L)), Math.round(await height(V)));
    },
    async "a live stream that's behind catches up"() {
      await app.until(`${q(L + " .debug-info")}?.textContent.includes("catching up")`, "catching up", 30000);
    },
    async "the chat panel makes room at the right, and goes again"() {
      const gridWidth = `${q(".grid-area")}.getBoundingClientRect().width`;
      const before = await app.evaluate(gridWidth);
      await app.key("t");
      await app.until(q(".chat"), "the chat panel");
      assert.ok((await app.evaluate(gridWidth)) < before - 200, "the tiles should make room");
      assert.match(await app.evaluate(`${q(".chat")}.innerText`), /no live chat/);
      assert.deepEqual(await app.evaluate(`window.__hostBridge.invoke("chat_memory")`), { mb: 0, processes: [] });
      const edge = await app.evaluate(`(() => { const r = ${q(".chat .edge")}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + 200]; })()`);
      await app.drag(edge, [edge[0] - 100, edge[1]]);
      await sleep(300);
      assert.equal(app.dataFile("settings.json").chatWidth, 440);
      assert.equal(app.dataFile("settings.json").chatOpen, true);
      await app.key("t");
      await app.until(`!${q(".chat")}`, "the chat panel to go");
      assert.equal(await app.evaluate(gridWidth), before);
    },
    async "the decoder list follows the ANGLE switch"() {
      const angle = !!settings.angle;
      const options = () => app.evaluate(`[...${q("#decoder")}.options].map((o) => o.textContent)`);
      const pick = (label) =>
        app.evaluate(`(() => { const s = ${q("#decoder")}; s.value = [...s.options].find((o) => o.textContent === "${label}").value; s.dispatchEvent(new Event("change")); })()`);
      const flipAngle = async () => {
        await app.evaluate(`[...document.querySelectorAll(".toggle-row")].find((r) => r.innerText.includes("Draw with ANGLE")).querySelector("input").id = "angle"`);
        await app.click("#angle");
        await sleep(300);
      };
      await app.click('[title="Settings"]');
      await app.until(q(".dialog"), "Settings");
      await app.evaluate(`[...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim() === "Advanced").click()`);
      await app.until(q("#decoder"), "the Advanced tab");
      assert.equal((await options()).includes("d3d11va"), angle);
      if (!angle) await flipAngle();
      assert.ok((await options()).includes("d3d11va"), "ANGLE on offers d3d11va");
      await pick("d3d11va");
      await sleep(300);
      assert.equal(app.dataFile("settings.json").decoder, "d3d11va");
      await flipAngle();
      assert.ok(!(await options()).includes("d3d11va"), "ANGLE off doesn't");
      assert.equal(app.dataFile("settings.json").angle, false);
      assert.equal(app.dataFile("settings.json").decoder, null, "d3d11va goes back to Automatic");
      if (angle) await flipAngle();
      await app.key("Escape");
      await app.until(`!${q(".dialog")}`, "Settings to close");
      assert.equal(app.dataFile("settings.json").angle, angle);
    },
    async "switching to Chatterino's chat closes the chat"() {
      const flip = async () => {
        await app.click('[title="Settings"]');
        await app.until(q(".dialog"), "Settings");
        await app.evaluate(`[...document.querySelectorAll(".toggle-row")].find((r) => r.innerText.includes("Chat from Chatterino")).querySelector("input").id = "chat-in-chatterino"`);
        await app.click("#chat-in-chatterino");
        await app.key("Escape");
        await app.until(`!${q(".dialog")}`, "Settings to close");
        await sleep(300);
      };
      await app.key("t");
      await app.until(q(".chat"), "the chat panel");
      await flip();
      await app.until(`!${q(".chat")}`, "the chat panel to go");
      assert.equal(app.dataFile("settings.json").chatOpen, false);
      assert.equal(app.dataFile("settings.json").chatInChatterino, true);
      await flip();
      assert.equal(app.dataFile("settings.json").chatInChatterino, false);
    },
    async "removing a tile saves the layout"() {
      await app.click(`${L} [title="Remove tile"]`);
      await app.until(`!${q(L)}`, "the tile to go");
      await sleep(300);
      assert.deepEqual(app.dataFile("layout.json").map((t) => t.id), ["video"]);
    },
    async "closes completely"() {
      const { code, ms } = await app.close();
      assert.equal(code, 0);
      assert.ok(ms < 5000, `took ${ms} ms`);
      assert.ok(app.dataFile("window.json").right > 0);
    },
  };
  return report(name, app, steps);
}

async function report(name, app, steps) {
  const lines = [];
  let failed = 0;
  try {
    for (const [step, fn] of Object.entries(steps)) {
      try {
        await fn();
        lines.push(`  ok    ${step}`);
      } catch (e) {
        failed++;
        lines.push(`  FAIL  ${step}\n        ${e.message.split("\n").join("\n        ")}`);
      }
    }
  } finally {
    await app.dispose();
  }
  console.log(`${name}: ${failed ? `${failed} failed` : "all passed"}\n${lines.join("\n")}`);
  return failed;
}

/** Streams that don't play: offline, broken off, gone. */
async function runFailures() {
  const streams = mkdtempSync(join(tmpdir(), "hydra-streams-"));
  const answer = (channel, json) => writeFileSync(join(streams, `${channel}.json`), JSON.stringify(json));
  const goLive = (channel, url) => answer(channel, { streams: { best: { url } }, metadata: { author: channel, title: "Live now" } });
  answer("nonet", { error: "Unable to open URL: getaddrinfo failed https://media.example.com/ip/1.2.3.4/x" });
  goLive("quiet", `${server.origin}/live.m3u8`);
  answer("ads", { streams: { best: { url: server.url(live) } }, metadata: { author: "ads", title: "Ads" }, adBreak: 60 });
  answer("7", {
    streams: { "360p30": { url: server.url(small) }, "720p30": { url: server.url(video) }, best: { url: server.url(video) } },
    metadata: { author: "vod", title: "Two qualities" },
  });
  answer("8", { streams: { best: { url: server.url(video) } }, metadata: { author: "vod", title: "A thumbnail" } });
  const app = await launch({
    env: { HYDRA_TOOLS: fakeTools(), HYDRA_FAKE_STREAMS: streams },
    tiles: [
      { id: "later", platform: "twitch", channel: "later" },
      { id: "nonet", platform: "twitch", channel: "nonet" },
      { id: "gone", platform: "twitch", channel: "https://www.twitch.tv/videos/404" },
      { id: "quiet", platform: "twitch", channel: "quiet" },
      { id: "vod", platform: "twitch", channel: "https://www.twitch.tv/videos/7" },
      { id: "ads", platform: "twitch", channel: "ads" },
    ],
  });
  await app.evaluate(`(() => {
    const bridge = window.__hostBridge, invoke = bridge.invoke;
    window.__bounds = [];
    bridge.invoke = (cmd, args) => (cmd === "set_gpu_bounds" && window.__bounds.push(args.tileId), invoke(cmd, args));
  })()`);
  // Live for an hour, a minute and a bit. Videos have a thumbnail.
  const poster = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='640' height='360'/>";
  await app.answer("https://gql.twitch.tv/*", {
    data: { user: { stream: { createdAt: new Date(Date.now() - 3665_000).toISOString() } }, video: { previewThumbnailURL: poster } },
  });
  const tile = (id) => `[data-tile-id="${id}"]`;
  const overlay = (id) => `(${q(tile(id) + " .tile-overlay")}?.innerText ?? "playing")`;
  const says = (id, text, ms) => app.until(`${overlay(id)}.includes(${JSON.stringify(text)})`, `${id} to say "${text}"`, ms);
  try {
    return await report("Streams", app, {
      async "an offline channel says so"() {
        await says("later", "later is offline");
      },
      async "and shows its picture once it's live"() {
        goLive("later", server.url(live));
        await app.click(`${tile("later")} [title="Reload stream"]`);
        await says("later", "playing");
        // The picture is placed by the host, outside the page. Fullscreen
        // moves it, so the page has to say where to.
        await app.evaluate("window.__bounds.length = 0");
        await app.click(tile("later"), { fx: 0.25, fy: 0.3 });
        await app.key("f");
        await app.until(`window.__bounds.includes("later")`, "the video to be placed", 3000);
        await app.key("Escape");
        await app.until("innerHeight < screen.height", "the window's old size");
      },
      async "says how long the stream has been live"() {
        await app.until(`${q(tile("later") + " .tile-uptime")}?.textContent.startsWith("1:01:")`, "the uptime");
      },
      async "a lost connection is explained and retried"() {
        await says("nonet", "Reconnecting");
        await says("nonet", "No connection");
        goLive("nonet", server.url(live));
        await says("nonet", "playing", 20000);
      },
      async "an ad break says so"() {
        await says("ads", "The stream is back in about 1:00");
      },
      async "a deleted video says so"() {
        await says("gone", "This video isn't available");
      },
      async "quality can be changed in place"() {
        const height = (h) => app.until(`${q(tile("vod") + " .debug-info")}.textContent.endsWith("· ${h}p")`, `${h}p`);
        const time = `${q(tile("vod") + " .tile-time")}?.textContent`;
        const choose = async (label) => {
          await app.click(tile("vod"), { fx: 0.25, fy: 0.3, button: "right" });
          for (const text of ["Quality", label]) {
            await app.until(
              `document.querySelector("[data-pick]")?.removeAttribute("data-pick"), [...document.querySelectorAll("[role=menuitem]")].find((b) => b.innerText.replace("✓", "").trim().startsWith("${text}"))?.setAttribute("data-pick", "") === undefined && !!document.querySelector("[data-pick]")`,
              text
            );
            await app.click("[data-pick]");
          }
        };
        await height(720);
        await app.click(`${tile("vod")} .timeline`, { fx: 0.5 });
        await app.until(`${time}.startsWith("0:45")`, "the middle");
        await choose("360p");
        await height(360);
        await app.until(`${time}.startsWith("0:45") && ${q(tile("vod") + " button.paused")}`, "still paused in the middle");
        await sleep(300);
        assert.deepEqual(app.dataFile("qualities.json"), { "twitch:https://www.twitch.tv/videos/7": 360 });
        await choose("Default (720p)");
        await height(720);
        await app.evaluate(`document.querySelector('[title="Settings"]').click()`);
        await app.until(q("#max-height"), "Settings");
        await app.evaluate(`(() => { const s = ${q("#max-height")}; s.value = "480"; s.dispatchEvent(new Event("change")); })()`);
        await height(360);
        await app.key("Escape");
      },
      async "a stream that quietly stops is noticed"() {
        await says("quiet", "playing");
        writeFileSync(join(streams, "quiet.json"), JSON.stringify({ error: "No playable streams found on this URL" }));
        await says("quiet", "quiet is offline", 45000);
      },
      async "a video shows its thumbnail until it plays"() {
        await app.evaluate(`(() => {
          const input = document.querySelector(".add-bar input");
          input.value = "https://www.twitch.tv/videos/8";
          input.dispatchEvent(new Event("input"));
          input.closest("form").requestSubmit();
        })()`);
        const shown = `[...document.querySelectorAll(".poster")].find((p) => p.src.startsWith("data:image/svg"))`;
        await app.until(shown, "the thumbnail");
        await app.until(`${shown}.closest(".tile").querySelector("button.paused")`, "loaded, paused");
        await app.evaluate(`${shown}.closest(".tile").querySelector("button.paused").click()`);
        await app.until(`!${shown}`, "the thumbnail gone once it plays");
      },
      async "the log tells the story without private links"() {
        const log = app.log();
        for (const part of [/Hydra \S+ starting/, /twitch later on gpu/, /quiet: stalled at/, /nonet: reconnecting/, /ads: ad break of 60s/])
          assert.match(log, part);
        assert.ok(!log.includes("1.2.3.4"), "links should be cut");
      },
    });
  } finally {
    rmSync(streams, { recursive: true, force: true });
  }
}

/** Videos continue where you left them. */
async function runPositions() {
  const streams = mkdtempSync(join(tmpdir(), "hydra-streams-"));
  const best = { url: server.url(video) };
  writeFileSync(join(streams, "7.json"), JSON.stringify({ streams: { best }, metadata: { author: "vod", title: "A video" } }));
  const env = { HYDRA_TOOLS: fakeTools(), HYDRA_FAKE_STREAMS: streams };
  const link = "https://www.twitch.tv/videos/7";
  const tiles = [
    { id: "vod", platform: "twitch", channel: link },
    { id: "video", url: server.url(video) },
  ];
  const time = (tile) => `${q(tile + " .tile-time")}?.textContent.split(" ")[0]`;
  const D = '[data-tile-id="vod"]';
  const isAt = (app, tile, from, to) =>
    app.until(`((t) => t && t >= "${from}" && t <= "${to}")(${time(tile)})`, `${from} to ${to}`).catch(async (e) => {
      throw new Error(`${e.message}, at ${await app.evaluate(time(tile))}`);
    });
  const loadsPaused = (app, tile) => app.until(`${q(tile + " button.paused")} && ${q(tile + " .timeline")}`, "the paused video");
  const add = async (app, input) => {
    await app.click(`[data-tile-id] [title="Remove tile"]`);
    await app.until("!document.querySelector('[data-tile-id]')", "the tile to go");
    await app.evaluate(`(() => { const i = document.querySelector(".add-bar input"); i.value = ${JSON.stringify(input)}; i.dispatchEvent(new Event("input")); i.closest("form").requestSubmit(); })()`);
  };
  let saved;
  try {
    const first = await launch({ env, tiles });
    const failed = await report("Positions", first, {
      async "are saved"() {
        for (const tile of [D, V]) {
          await loadsPaused(first, tile);
          await first.click(`${tile} .timeline`, { fx: 0.75 });
          await isAt(first, tile, "1:06", "1:08");
        }
        await sleep(5500);
        saved = first.dataFile("positions.json");
        // In the order they last moved, which two paused videos can do either way.
        assert.deepEqual(saved.map(([key]) => key).sort(), ["twitch:7", `youtube:${server.url(video)}`].sort());
        for (const [, at] of saved) assert.ok(Math.abs(at - 67.5) < 2, `${at}`);
      },
    });
    if (!saved) return failed;
    const second = await launch({ env, tiles, files: { "positions.json": saved } });
    return failed + (await report("Positions, next start", second, {
      async "videos are back where they were, paused"() {
        for (const tile of [D, V]) {
          await loadsPaused(second, tile);
          await isAt(second, tile, "1:06", "1:08");
        }
        await sleep(1000);
        for (const tile of [D, V]) await isAt(second, tile, "1:06", "1:08");
      },
      async "reload starts over"() {
        await second.click(`${V} [title="Reload stream"]`);
        await isAt(second, V, "0:00", "0:05");
        await second.click(`${V} [title="Remove tile"]`);
      },
      async "the same video added again continues"() {
        await add(second, "https://m.twitch.tv/videos/7");
        await loadsPaused(second, "[data-tile-id]");
        await isAt(second, "[data-tile-id]", "1:06", "1:08");
      },
      async "a link's own time counts first"() {
        await add(second, `${link}?t=1m2s`);
        await loadsPaused(second, "[data-tile-id]");
        await isAt(second, "[data-tile-id]", "1:01", "1:03");
      },
      async "a video that's over is forgotten"() {
        await second.click("[data-tile-id] .timeline", { fx: 0.95 });
        await isAt(second, "[data-tile-id]", "1:24", "1:27");
        await sleep(5500);
        assert.deepEqual(second.dataFile("positions.json"), []);
      },
    }));
  } finally {
    rmSync(streams, { recursive: true, force: true });
  }
}

/** Ways to add streams besides typing one: several at once, pasting,
 * dropping, the keys to the add box, and its suggestions. */
async function runAdding() {
  const streams = mkdtempSync(join(tmpdir(), "hydra-streams-"));
  for (const channel of ["gamma", "epsilon"]) {
    const best = { url: server.url(live) };
    writeFileSync(join(streams, `${channel}.json`), JSON.stringify({ streams: { best }, metadata: { author: channel, title: channel } }));
  }
  const app = await launch({ env: { HYDRA_TOOLS: fakeTools(), HYDRA_FAKE_STREAMS: streams }, tiles: [{ id: "video", url: server.url(video) }] });
  const channels = async (want) => {
    const now = () => app.dataFile("layout.json").map((t) => t.channel);
    for (let i = 0; i < 30 && JSON.stringify(now()) !== JSON.stringify(want); i++) await sleep(100);
    assert.deepEqual(now(), want);
  };
  const input = q(".add-bar input");
  const inBox = () => app.evaluate(`[document.activeElement === ${input}, ${input}.value]`);
  const type = (text) => app.evaluate(`(() => { const i = ${input}; i.focus(); i.value = ${JSON.stringify(text)}; i.dispatchEvent(new Event("input")); })()`);
  const link = (url) => ({ items: [{ mimeType: "text/uri-list", data: url }, { mimeType: "text/plain", data: url }] });
  const first = server.url(video);
  try {
    return await report("Adding", app, {
      async "/ and Ctrl+L go to the add box"() {
        await app.until(`${q(V)}`, "the tile");
        // Keys only reach a page that's had the keyboard, which a window
        // opened while someone uses the PC may not have been given yet: a
        // click in the box gives it, and Esc leaves the box again.
        await app.click(".add-bar input");
        await app.key("Escape");
        assert.deepEqual(await inBox(), [false, ""]);
        await app.key("/");
        assert.deepEqual(await inBox(), [true, ""]);
        await app.key("Escape");
        assert.deepEqual(await inBox(), [false, ""]);
        await app.key("l", { ctrl: true });
        assert.deepEqual(await inBox(), [true, ""]);
        await app.key("Escape");
      },
      async "several at once"() {
        await type("alpha, beta");
        await app.evaluate(`${input}.closest("form").requestSubmit()`);
        await channels([first, "alpha", "beta"]);
        for (let i = 0; i < 2; i++) await app.click(`[data-tile-id]:last-child [title="Remove tile"]`);
        await channels([first]);
      },
      async "a pasted link is added"() {
        await app.evaluate("document.activeElement.blur()");
        await app.paste("https://www.twitch.tv/gamma");
        await channels([first, "gamma"]);
      },
      async "a pasted name waits in the box, other text is ignored"() {
        await app.paste("delta");
        assert.deepEqual(await inBox(), [true, "delta"]);
        await type("");
        await app.evaluate("document.activeElement.blur()");
        await app.paste("hello there, see https://example.com/");
        await sleep(300);
        assert.deepEqual(await inBox(), [false, ""]);
        await channels([first, "gamma"]);
      },
      async "suggests channels watched lately"() {
        await app.until(`${q("[data-tile-id]:last-child .tile-title")}?.textContent === "gamma"`, "gamma to play");
        assert.deepEqual(app.dataFile("recent.json"), [{ platform: "twitch", channel: "gamma", name: "gamma" }]);
        await type("GAM");
        await app.until(`${q(".suggestions li")}?.textContent.includes("gamma")`, "the suggestion");
        await app.key("ArrowDown");
        await app.key("Enter");
        // It's open already: Enter selects its tile.
        await app.until(`${q("[data-tile-id]:last-child")}.classList.contains("focused")`, "gamma selected");
        assert.deepEqual(await inBox(), [true, ""]);
        await channels([first, "gamma"]);
        await app.key("Escape");
      },
      async "a link dropped in a tile's middle, or with Shift, plays there; elsewhere it's added"() {
        const T = "[data-tile-id]:first-child";
        const replacing = (tile) => `${q(tile)}.classList.contains("drop-target") && !!${q(".drop-middle.active")}`;
        await app.drop(V, { ...link("https://www.twitch.tv/epsilon"), over: () => app.until(replacing(V), "the tile lit up") });
        await channels(["epsilon", "gamma"]);
        const adding = `!!${q(".drop-hint")} && !${q(T)}.classList.contains("drop-target")`;
        await app.drop(T, { ...link("@zeta"), fx: 0.1, fy: 0.1, over: () => app.until(adding, "the drop hint") });
        await channels(["epsilon", "gamma", "@zeta"]);
        await app.drop(T, { ...link("twitch.tv/eta"), fx: 0.1, fy: 0.1, shift: true, over: () => app.until(replacing(T), "the tile lit up") });
        await channels(["eta", "gamma", "@zeta"]);
        await app.drop(".add-bar", { ...link("@theta") });
        await channels(["eta", "gamma", "@zeta", "@theta"]);
        assert.equal(await app.evaluate(`!!${q(".drop-hint")} || !!${q(".drop-middle")}`), false);
      },
      async "a dropped file isn't opened in Hydra's place"() {
        assert.ok(!app.log().includes("dropping links in won't work"), "the window takes drops");
        await app.drop(".add-bar", { files: [join(streams, "gamma.json")] });
        await sleep(500);
        assert.equal(await app.evaluate("location.href"), "https://hydra.example/index.html");
        await channels(["eta", "gamma", "@zeta", "@theta"]);
      },
    });
  } finally {
    rmSync(streams, { recursive: true, force: true });
  }
}

async function runWindow() {
  const PLACE = [140, 120, 1100, 760];
  let saved;
  const first = await launch({ tiles: [] });
  const failed = await report("Window", first, {
    async "has Windows' edges and the page's title bar"() {
      const { rect, client, scale } = await windowState(first, "-Do", "move", "-Rect", PLACE.join());
      assert.deepEqual(rect, PLACE);
      // No caption above the page, only the frame at the sides and bottom.
      assert.ok(rect[3] - client[1] < 12 * scale, `${rect} ${client}`);
      const [w, h] = PLACE.slice(2);
      const bar = Math.round(18 * scale);
      const menu = await first.evaluate(`(() => { const r = document.querySelector("button.menu").getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
      const side = (rect[2] - client[0]) / 2;
      const points = [[w / 2, 2], [2, h / 2], [w - 2, h / 2], [w / 2, h - 2], [2, 2], [side + 140 * scale, bar], [side + menu[0] * scale, menu[1] * scale], [w / 2, h / 2]];
      const { hits } = await windowState(first, "-Hit", points.map((p) => p.map(Math.round).join()).join(" "));
      // Top, left, right, bottom, top left, caption, a button, the page.
      assert.deepEqual(hits, [12, 10, 11, 15, 13, 2, 1, 1]);
    },
    async "the page follows its size"() {
      const { client, scale } = await windowState(first);
      const size = await first.evaluate("[innerWidth, innerHeight]");
      assert.deepEqual(size.map((n) => Math.round(n * scale)), client);
    },
    async "maximizes, and restores"() {
      const max = await windowState(first, "-Do", "maximize");
      assert.ok(max.maximized);
      const size = await first.evaluate("[innerWidth, innerHeight]");
      assert.deepEqual(size.map((n) => Math.round(n * max.scale)), max.client);
      assert.deepEqual((await windowState(first, "-Do", "restore")).rect, PLACE);
    },
    async "comes back from fullscreen where it was"() {
      const set = (on) => first.evaluate(`window.__hostBridge.invoke("set_fullscreen", { on: ${on} })`);
      await set(true);
      const { rect, client } = await windowState(first);
      assert.deepEqual(client, rect.slice(2), "no frame");
      await set(false);
      assert.deepEqual((await windowState(first)).rect, PLACE);
    },
    async "is saved when closing"() {
      await windowState(first, "-Do", "maximize");
      assert.equal((await first.close()).code, 0);
      saved = first.dataFile("window.json");
      assert.equal(saved.maximized, true);
    },
  });
  if (!saved) return failed;
  const second = await launch({ tiles: [], files: { "window.json": saved } });
  return failed + (await report("Window, next start", second, {
    async "is maximized again, over its old place"() {
      assert.ok((await windowState(second)).maximized);
      assert.deepEqual((await windowState(second, "-Do", "restore")).rect, PLACE);
    },
  }));
}

/** A copy like a release's updating itself to a newer one, served from
 * here as GitHub would. */
async function runUpdate() {
  const dir = mkdtempSync(join(tmpdir(), "hydra-update-"));
  const copy = (to) => {
    mkdirSync(join(to, "resources"), { recursive: true });
    cpSync(release.exe, join(to, "hydra.exe"));
    cpSync(release.ui, join(to, "ui"), { recursive: true });
  };
  const installed = join(dir, "installed");
  copy(installed);
  copy(join(dir, "next", "hydra"));
  writeFileSync(join(dir, "next", "hydra", "new.txt"), "from the update");
  const zip = join(dir, "hydra-v99.0.0-windows-x64.zip");
  const tar = join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe");
  execFileSync(tar, ["-a", "-c", "-f", zip, "-C", join(dir, "next"), "hydra"]);
  const digest = `sha256:${createHash("sha256").update(readFileSync(zip)).digest("hex")}`;
  const files = await serve([zip]);
  const exe = join(installed, "hydra.exe");
  const running = () =>
    execFileSync("powershell", ["-NoProfile", "-Command", `(Get-Process hydra -ErrorAction SilentlyContinue | ? Path -eq '${exe}').Id`], { encoding: "utf8" })
      .split(/\s+/)
      .filter(Boolean);

  const app = await launch({ tiles: [], program: exe, settings: { latestVersion: "99.0.0" } });
  await app.answer("https://api.github.com/*", {
    tag_name: "v99.0.0",
    html_url: "https://github.com/k0etsu/hydra/releases/tag/v99.0.0",
    assets: [{ name: basename(zip), browser_download_url: files.url(zip), size: readFileSync(zip).length, digest }],
  });
  const button = (text) => `[...document.querySelectorAll("button")].find((b) => b.textContent.trim() === ${JSON.stringify(text)})`;
  try {
    return await report("Updating", app, {
      async "downloads the update"() {
        await app.evaluate(`document.querySelector('[title^="Settings"]').click()`);
        await app.until(button("Updates"), "Settings");
        await app.evaluate(`${button("Updates")}.click()`);
        await app.until(button("Update"), "the Update button");
        await app.evaluate(`${button("Update")}.click()`);
        await app.until(button("Restart to update"), "the download", 30000);
        assert.ok(!existsSync(join(installed, "new.txt")), "nothing changes before the restart");
      },
      async "restarts into it, and cleans up"() {
        await app.evaluate(`${button("Restart to update")}.click()`);
        const done = () =>
          existsSync(join(installed, "new.txt")) &&
          !existsSync(join(installed, "update")) &&
          !readdirSync(installed).some((name) => name.endsWith(".old")) &&
          running().length > 0;
        for (let i = 0; !done(); i++) {
          if (i > 120) assert.fail(`not updated: ${readdirSync(installed).join(", ")}`);
          await sleep(250);
        }
        assert.match(app.log(), /\[update\] done/);
        assert.equal((app.log().match(/--- Hydra .* starting/g) ?? []).length, 2, "started again");
        for (const pid of running()) process.kill(Number(pid));
      },
    });
  } finally {
    for (const pid of running()) process.kill(Number(pid));
    await sleep(1000);
    files.close();
    rmSync(dir, { recursive: true, force: true });
  }
}

const results = await Promise.allSettled([
  run("GPU renderer", {}), run("Software renderer", { HYDRA_FORCE_SW: "1" }),
  // No tile fits nvdec with this little video memory.
  run("GPU renderer with ANGLE", { HYDRA_VRAM_MB: "1000" }, { angle: true }),
  runFailures(),
  runWindow(),
  runPositions(),
  runAdding(),
  runUpdate(),
]);
server.close();
for (const r of results) if (r.status === "rejected") console.error(r.reason);
process.exitCode = results.every((r) => r.status === "fulfilled" && r.value === 0) ? 0 : 1;
