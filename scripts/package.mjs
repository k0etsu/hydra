// Assembles a self-contained release folder after `npm run build` and
// `cargo build --release` (run both via `npm run package`):
//
//   release/hydra/hydra.exe
//   release/hydra/ui/                    built frontend (dist/)
//   release/hydra/resources/libmpv-2.dll
//   release/hydra/tools/                 streamlink, yt-dlp, Deno (fetch-tools.mjs)
//   release/hydra/chatterino/hydra-youtube-chat/  the Chatterino plugin for YouTube chat
//   release/hydra/LICENSE.txt, THIRD_PARTY_NOTICES.md
//   release/hydra/THIRD_PARTY_LICENSES.txt  license texts (licenses.mjs)
//
// hydra.exe looks for ui/ and resources/ next to itself — see ui_dir() in
// lib.rs and dll_path() in commands.rs.
import { cpSync, existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { licenses } from "./licenses.mjs";

const root = join(import.meta.dirname, "..");
const out = join(root, "release", "hydra");
const sources = {
  exe: join(root, "host", "target", "release", "hydra.exe"),
  ui: join(root, "dist"),
  dll: join(root, "host", "resources", "libmpv-2.dll"),
  tools: join(root, "host", "tools"),
  plugin: join(root, "chatterino-plugin"),
  license: join(root, "LICENSE"),
  notices: join(root, "THIRD_PARTY_NOTICES.md"),
};

for (const [name, path] of Object.entries(sources)) {
  if (!existsSync(path)) {
    console.error(`missing ${name}: ${path}`);
    process.exit(1);
  }
}

const licenseTexts = licenses();
rmSync(out, { recursive: true, force: true });
mkdirSync(join(out, "resources"), { recursive: true });
cpSync(sources.exe, join(out, "hydra.exe"));
cpSync(sources.ui, join(out, "ui"), { recursive: true });
cpSync(sources.dll, join(out, "resources", "libmpv-2.dll"));
cpSync(sources.tools, join(out, "tools"), {
  recursive: true,
  filter: (src) => !src.endsWith(".pins.json"),
});
cpSync(sources.plugin, join(out, "chatterino", "hydra-youtube-chat"), { recursive: true });
cpSync(sources.license, join(out, "LICENSE.txt"));
cpSync(sources.notices, join(out, "THIRD_PARTY_NOTICES.md"));
writeFileSync(join(out, "THIRD_PARTY_LICENSES.txt"), licenseTexts);
console.log(`packaged ${out}`);
