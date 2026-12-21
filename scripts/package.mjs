// Assembles a self-contained release folder after `npm run build` and
// `cargo build --release` (run both via `npm run package`):
//
//   release/hydra/hydra.exe
//   release/hydra/ui/                    built frontend (dist/)
//   release/hydra/resources/libmpv-2.dll
//   release/hydra/tools/                 streamlink, yt-dlp, Deno (fetch-tools.mjs)
//   release/hydra/LICENSE.txt, THIRD_PARTY_NOTICES.md
//
// hydra.exe looks for ui/ and resources/ next to itself — see ui_dir() in
// lib.rs and dll_path() in commands.rs.
import { cpSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dirname, "..");
const out = join(root, "release", "hydra");
const sources = {
  exe: join(root, "src-tauri", "target", "release", "hydra.exe"),
  ui: join(root, "dist"),
  dll: join(root, "src-tauri", "resources", "libmpv-2.dll"),
  tools: join(root, "src-tauri", "tools"),
  license: join(root, "LICENSE"),
  notices: join(root, "THIRD_PARTY_NOTICES.md"),
};

for (const [name, path] of Object.entries(sources)) {
  if (!existsSync(path)) {
    console.error(`missing ${name}: ${path}`);
    process.exit(1);
  }
}

rmSync(out, { recursive: true, force: true });
mkdirSync(join(out, "resources"), { recursive: true });
cpSync(sources.exe, join(out, "hydra.exe"));
cpSync(sources.ui, join(out, "ui"), { recursive: true });
cpSync(sources.dll, join(out, "resources", "libmpv-2.dll"));
cpSync(sources.tools, join(out, "tools"), {
  recursive: true,
  filter: (src) => !src.endsWith(".pins.json"),
});
cpSync(sources.license, join(out, "LICENSE.txt"));
cpSync(sources.notices, join(out, "THIRD_PARTY_NOTICES.md"));
console.log(`packaged ${out}`);
