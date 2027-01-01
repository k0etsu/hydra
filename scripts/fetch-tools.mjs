// Puts the programs pinned in tools.json into host/tools/, which
// release builds ship next to hydra.exe (see use_bundled_tools in lib.rs):
//
//   tools/streamlink/bin/streamlink.exe   streamlink's portable build
//   tools/yt-dlp.exe
//   tools/deno.exe                        JavaScript runtime yt-dlp needs for YouTube
//   tools/angle/                          ANGLE's libEGL.dll and libGLESv2.dll (angle.rs)
//   tools/licenses/                       license files of the above
//
// Each download must match its pinned SHA-256. Skips everything when
// tools/.pins.json already matches tools.json; --force refetches.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import sevenZip from "7zip-bin";

const root = join(import.meta.dirname, "..");
const pins = readFileSync(join(root, "tools.json"), "utf8");
const { tools } = JSON.parse(pins);
const out = join(root, "host", "tools");
const stamp = join(out, ".pins.json");

if (!process.argv.includes("--force") && existsSync(stamp) && readFileSync(stamp, "utf8") === pins) {
  console.log("tools up to date");
  process.exit(0);
}

const work = mkdtempSync(join(tmpdir(), "hydra-tools-"));
try {
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  for (const tool of tools) {
    const url = `https://github.com/${tool.repo}/releases/download/${tool.tag}/${tool.asset}`;
    const res = await fetch(url);
    if (!res.ok) throw new Error(`${url}: ${res.status} ${res.statusText}`);
    const bytes = Buffer.from(await res.arrayBuffer());
    const sha256 = createHash("sha256").update(bytes).digest("hex");
    if (sha256 !== tool.sha256) throw new Error(`${tool.asset} has SHA-256 ${sha256}, expected ${tool.sha256} (tools.json)`);
    const file = join(work, tool.asset);
    writeFileSync(file, bytes);

    if (tool.install === "file") {
      cpSync(file, join(out, tool.asset));
    } else if (tool.install === "exe-from-zip") {
      execFileSync(sevenZip.path7za, ["e", file, `-o${out}`, "*.exe", "-y"], { stdio: "ignore" });
    } else if (tool.install === "files-from-zip") {
      // Just the named files, into tools/<name>.
      execFileSync(sevenZip.path7za, ["e", file, `-o${join(out, tool.name)}`, ...tool.files, "-y"], { stdio: "ignore" });
      for (const name of tool.files) {
        if (!existsSync(join(out, tool.name, name))) throw new Error(`${tool.asset} has no ${name}`);
      }
    } else if (tool.install === "folder") {
      // The archive holds one top-level folder; it becomes tools/<name>.
      const unpacked = join(work, tool.name);
      execFileSync(sevenZip.path7za, ["x", file, `-o${unpacked}`, "-y"], { stdio: "ignore" });
      const [top] = readdirSync(unpacked);
      // Copied, not renamed: the temp folder can be on another drive (it is
      // on GitHub's runners), and a rename can't cross drives.
      cpSync(join(unpacked, top), join(out, tool.name), { recursive: true });
    } else {
      throw new Error(`unknown install kind ${tool.install} for ${tool.name}`);
    }
    for (const name of tool.licenses ?? []) {
      const licenseUrl = `https://raw.githubusercontent.com/${tool.repo}/${tool.tag}/${name}`;
      const license = await fetch(licenseUrl);
      if (!license.ok) throw new Error(`${licenseUrl}: ${license.status} ${license.statusText}`);
      mkdirSync(join(out, "licenses"), { recursive: true });
      writeFileSync(join(out, "licenses", `${tool.name}-${name}`), Buffer.from(await license.arrayBuffer()));
    }
    // Licenses that aren't in the release's own repo.
    for (const licenseUrl of tool.licenseUrls ?? []) {
      const license = await fetch(licenseUrl);
      if (!license.ok) throw new Error(`${licenseUrl}: ${license.status} ${license.statusText}`);
      mkdirSync(join(out, "licenses"), { recursive: true });
      writeFileSync(join(out, "licenses", `${tool.name}-${licenseUrl.split("/").pop()}`), Buffer.from(await license.arrayBuffer()));
    }
    console.log(`${tool.name} ${tool.tag} (SHA-256 ok)`);
  }
  writeFileSync(stamp, pins);
} finally {
  rmSync(work, { recursive: true, force: true });
}
