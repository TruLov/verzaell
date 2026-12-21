// Release bundle. The llama.cpp libraries come from target/release, and tauri-build refuses
// bundle files that do not exist yet: build the binary first, then bundle with them.
import { execSync } from "node:child_process";
import { copyLlamaDlls } from "./llama-dlls.mjs";

const os = { darwin: "macos", win32: "windows" }[process.platform];
if (!os) throw new Error(`no bundle config for ${process.platform}`);
const run = (cmd, cwd) => execSync(cmd, { stdio: "inherit", cwd });
run("cargo build --release", "src-tauri");
copyLlamaDlls("release");
run(`npx tauri build --config src-tauri/bundle.${os}.json`);
