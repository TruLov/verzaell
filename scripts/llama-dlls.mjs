// Windows: llama-cpp-sys builds its DLLs into its OUT_DIR but does not place them next to the
// binaries (STATUS_DLL_NOT_FOUND). Copy the newest build's DLLs to target/<profile> and deps.
// Also to src-tauri/target/<profile>, where bundle.windows.json takes them from, when
// CARGO_TARGET_DIR points elsewhere (short path for the Vulkan build, see docs/DEVELOPMENT.md).
// Usage: node scripts/llama-dlls.mjs <debug|release>
import fs from "node:fs";
import path from "node:path";

export function copyLlamaDlls(profile) {
  if (process.platform !== "win32") return;
  const target = path.join(process.env.CARGO_TARGET_DIR || path.join("src-tauri", "target"), profile);
  const bins = fs
    .readdirSync(path.join(target, "build"))
    .filter((d) => d.startsWith("llama-cpp-sys-2"))
    .map((d) => path.join(target, "build", d, "out", "bin"))
    .filter((d) => fs.existsSync(d))
    .sort((a, b) => fs.statSync(b).mtimeMs - fs.statSync(a).mtimeMs);
  if (!bins.length) throw new Error(`no llama.cpp DLLs under ${target}/build`);
  for (const dll of fs.readdirSync(bins[0]).filter((f) => f.endsWith(".dll")))
    if (/lib(crypto|ssl)-/.test(fs.readFileSync(path.join(bins[0], dll), "latin1")))
      throw new Error(`${dll} needs OpenSSL, see src-tauri/.cargo/config.toml; rebuild llama-cpp-sys-2`);
  const dests = new Set([target, path.join(target, "deps"), path.join("src-tauri", "target", profile)]);
  for (const dest of dests) {
    fs.mkdirSync(dest, { recursive: true });
    for (const dll of fs.readdirSync(bins[0]).filter((f) => f.endsWith(".dll")))
      fs.copyFileSync(path.join(bins[0], dll), path.join(dest, dll));
  }
}

if (import.meta.url === `file://${process.argv[1]}` || process.argv[1]?.endsWith("llama-dlls.mjs"))
  copyLlamaDlls(process.argv[2] ?? "debug");
