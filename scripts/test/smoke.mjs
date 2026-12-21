// npm run smoke: builds a release exe and drives it through its main
// features, on both renderers at once. Works offline; about half a minute
// plus the build. See app.mjs.
import assert from "node:assert/strict";
import { launch, serve, sleep, testVideo } from "./app.mjs";

const LENGTH = 90;
const spec = { size: "1280x720", fps: 30, seconds: LENGTH, bitrate: "2M" };
const video = testVideo({ name: "smoke-video", ...spec });
const live = testVideo({ name: "smoke-live", live: true, ...spec });
const server = await serve([video, live]);

const V = '[data-tile-id="video"]';
const L = '[data-tile-id="live"]';
const q = (sel) => `document.querySelector('${sel}')`;
const seconds = (t) => t.split(":").reduce((a, b) => a * 60 + Number(b), 0);

async function run(name, env) {
  const app = await launch({
    env,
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
    async "arrow keys skip"() {
      let at = await position();
      for (const [key, by, ctrl] of [["ArrowRight", 5], ["ArrowRight", 30, true], ["ArrowLeft", -5], ["ArrowLeft", -30, true], ["ArrowUp", 60], ["ArrowDown", -60]]) {
        await app.key(key, { ctrl });
        await near((at = Math.max(0, at + by)), `${ctrl ? "Ctrl+" : ""}${key}`);
      }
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
    async "scrolling sets and saves the volume"() {
      await app.wheel(V, -5);
      await app.until(`${q(V + " .volume")}.title.startsWith("Volume 90%")`, "volume 90%");
      await sleep(300);
      assert.deepEqual(Object.values(app.dataFile("volumes.json")), [90]);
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

const results = await Promise.allSettled([run("GPU renderer", {}), run("Software renderer", { HYDRA_FORCE_SW: "1" })]);
server.close();
for (const r of results) if (r.status === "rejected") console.error(r.reason);
process.exitCode = results.every((r) => r.status === "fulfilled" && r.value === 0) ? 0 : 1;
