// The license texts of everything compiled into hydra.exe and the page, as
// one text (package.mjs puts it in the release). The crates' own files, plus
// host/licenses/ for what comes without one. The programs in tools/ carry
// theirs along.
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";

const root = join(import.meta.dirname, "..");
const target = "x86_64-pc-windows-msvc";
const cargo = (...args) =>
  execFileSync("cargo", [...args, "--manifest-path", join(root, "host", "Cargo.toml"), "--locked"], {
    encoding: "utf8",
    maxBuffer: 1 << 28,
  });

/** MIT where there's a choice; every file otherwise. */
function crateLicense(dir) {
  const files = readdirSync(dir).filter((f) => /^(licen[sc]e|copying|unlicense|notice)/i.test(f));
  const mit = files.filter((f) => /mit/i.test(f));
  const others = files.filter((f) => /unicode|notice/i.test(f));
  return (mit.length ? [...mit, ...others] : files).map((f) => join(dir, f));
}

export function licenses() {
  const used = new Set(
    cargo("tree", "-e", "normal", "--prefix", "none", "--no-dedupe", "--target", target, "-f", "{p}")
      .split("\n")
      .map((line) => line.trim().split(" ").slice(0, 2).join(" "))
  );
  const { packages } = JSON.parse(cargo("metadata", "--format-version", "1", "--filter-platform", target));
  const texts = new Map(); // text -> what it covers
  const add = (name, file) => {
    const text = readFileSync(file, "utf8").replace(/\r\n/g, "\n").trim();
    texts.set(text, [...(texts.get(text) ?? []), name]);
  };
  for (const { name, version, manifest_path } of packages) {
    if (name === "hydra" || !used.has(`${name} v${version}`)) continue;
    const files = name.startsWith("webview2-com")
      ? [join(root, "host", "licenses", "webview2-com.txt")]
      : crateLicense(dirname(manifest_path));
    if (!files.length) throw new Error(`no license file for ${name} ${version}: add one to host/licenses/`);
    for (const file of files) add(`${name} ${version}`, file);
  }
  add("Rust standard library", join(root, "host", "licenses", "rust-standard-library.txt"));
  add("Microsoft Edge WebView2 loader", join(root, "host", "licenses", "webview2-loader.txt"));
  add("Vue", join(root, "node_modules", "vue", "LICENSE"));

  const line = "=".repeat(78);
  return [...texts].map(([text, names]) => `${line}\n${names.sort().join("\n")}\n${line}\n\n${text}\n`).join("\n\n");
}
