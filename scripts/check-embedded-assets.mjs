// Release guard: every front-end file Tauri embeds must decompress.
// A build killed by a crash or reboot can leave zero-filled files in Tauri's cache, which cargo
// reuses; the exe then starts with "asset not found: index.html". Fix: cargo clean --release.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { brotliDecompressSync } from "node:zlib";

const build = join(import.meta.dirname, "..", "src-tauri", "target", "release", "build");
let checked = 0;
const bad = [];
for (const name of existsSync(build) ? readdirSync(build) : []) {
  const dir = join(build, name, "out", "tauri-codegen-assets");
  if (!name.startsWith("paperlike-app-") || !existsSync(dir)) continue;
  for (const file of readdirSync(dir)) {
    checked++;
    try {
      brotliDecompressSync(readFileSync(join(dir, file)));
    } catch {
      bad.push(join(dir, file));
    }
  }
}
if (!checked || bad.length) {
  console.error(
    checked
      ? `${bad.length} of ${checked} embedded files are corrupt, e.g. ${bad[0]}\nRun: cd src-tauri && cargo clean --release`
      : "No embedded files found to check. Build the release first.",
  );
  process.exit(1);
}
console.log(`embedded assets ok (${checked} files)`);

// The bundled command line tool must be the console program. Its build output and the window's
// differ only by case, so one can overwrite the other.
const cli = join(import.meta.dirname, "..", "src-tauri", "resources", "paperlike.exe");
const pe = existsSync(cli) ? readFileSync(cli) : Buffer.alloc(0);
// The subsystem field of the PE header: 3 is console, 2 is windowed.
const subsystem = pe.length > 0x40 ? pe.readUInt16LE(pe.readUInt32LE(0x3c) + 0x5c) : 0;
if (subsystem !== 3) {
  console.error(`${cli} is not the command line program (PE subsystem ${subsystem}).`);
  process.exit(1);
}
console.log("command line tool ok");
