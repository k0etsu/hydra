// Puts the pinned libmpv build (libmpv.json) at src-tauri/resources/libmpv-2.dll.
//
// zhongfly/mpv-winbuild only keeps about a month of daily builds, so the
// pinned archive is mirrored as a release of this repo (mirrorTag) and
// fetched from there first; zhongfly's original is the fallback. Either way
// the archive must match the pinned SHA-256.
//
//   node scripts/fetch-libmpv.mjs            fetch + extract
//   node scripts/fetch-libmpv.mjs --mirror   also create the mirror release
//                                            if it's missing (CI; needs gh
//                                            and GH_TOKEN)
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import sevenZip from "7zip-bin";

const root = join(import.meta.dirname, "..");
const pin = JSON.parse(readFileSync(join(root, "libmpv.json"), "utf8"));
const mirror = process.argv.includes("--mirror");
const work = mkdtempSync(join(tmpdir(), "hydra-libmpv-"));
const archive = join(work, pin.asset);
const ghEnv = { ...process.env, GH_PROMPT_DISABLED: "1" };

function gh(args) {
  return execFileSync("gh", args, { env: ghEnv, stdio: ["ignore", "pipe", "pipe"] }).toString();
}

async function fetchUrl(url) {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  writeFileSync(archive, Buffer.from(await res.arrayBuffer()));
}

/** Returns where the archive came from: "mirror" or "upstream". */
async function download() {
  // gh can read the mirror while the repo is private; a plain URL can't.
  if (process.env.GH_TOKEN) {
    try {
      gh(["release", "download", pin.mirrorTag, "-R", pin.mirrorRepo, "-p", pin.asset, "-D", work, "--clobber"]);
      return "mirror";
    } catch {
      // Not mirrored yet.
    }
  }
  const sources = [
    ["mirror", `https://github.com/${pin.mirrorRepo}/releases/download/${pin.mirrorTag}/${pin.asset}`],
    ["upstream", `https://github.com/${pin.source}/releases/download/${pin.release}/${pin.asset}`],
  ];
  const errors = [];
  for (const [from, url] of sources) {
    try {
      await fetchUrl(url);
      return from;
    } catch (e) {
      errors.push(`${url}: ${e.message}`);
    }
  }
  throw new Error(`couldn't download ${pin.asset}:\n  ${errors.join("\n  ")}`);
}

try {
  const from = await download();
  const sha256 = createHash("sha256").update(readFileSync(archive)).digest("hex");
  if (sha256 !== pin.sha256) {
    throw new Error(`${pin.asset} has SHA-256 ${sha256}, expected ${pin.sha256} (libmpv.json)`);
  }
  console.log(`downloaded ${pin.asset} from ${from} (SHA-256 ok)`);

  if (mirror && from !== "mirror") {
    const notes = [
      `Mirror of [${pin.asset}](https://github.com/${pin.source}/releases/tag/${pin.release}) from ${pin.source}, the libmpv build Hydra ships (GPL-3.0; see THIRD_PARTY_NOTICES.md).`,
      "",
      `- mpv source: https://github.com/mpv-player/mpv/commit/${pin.mpvCommit}`,
      `- Build log: ${pin.buildRun}`,
      `- SHA-256: \`${pin.sha256}\``,
    ].join("\n");
    gh([
      "release", "create", pin.mirrorTag, archive,
      "-R", pin.mirrorRepo,
      "--title", `libmpv ${pin.release}`,
      "--notes", notes,
      // Not a Hydra release: keep it off the repo's "Latest" spot.
      "--prerelease",
      "--latest=false",
    ]);
    console.log(`mirrored to ${pin.mirrorRepo} release ${pin.mirrorTag}`);
  }

  const resources = join(root, "src-tauri", "resources");
  mkdirSync(resources, { recursive: true });
  execFileSync(sevenZip.path7za, ["e", archive, `-o${resources}`, "libmpv-2.dll", "-y"], { stdio: "ignore" });
  if (!existsSync(join(resources, "libmpv-2.dll"))) throw new Error(`libmpv-2.dll not found in ${pin.asset}`);
  console.log(`extracted libmpv-2.dll (mpv ${pin.mpvCommit.slice(0, 10)}) to ${resources}`);
} finally {
  rmSync(work, { recursive: true, force: true });
}
