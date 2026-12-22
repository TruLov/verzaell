# Development

## Requirements

Rust (stable), Node 22, CMake. On Windows also the MSVC build tools, the Vulkan SDK and Ninja: build from a Developer PowerShell with `CMAKE_GENERATOR=Ninja` set, because the Visual Studio generator breaks llama.cpp's Vulkan shader build. Also set a short `CARGO_TARGET_DIR` such as `C:\t`: under `src-tauri\target` that build exceeds the 260-character path limit of the MSVC linker.

With Nix, `nix develop` (or direnv with `direnv allow`) provides CMake; Rust, Node and Xcode come from your system.

## Build

```sh
npm install
npm run bundle
```

The bundle is written to `src-tauri/target/release/bundle`. `npm run bundle` builds the release binary first, then bundles it with the llama.cpp libraries from `target/release` (`src-tauri/bundle.macos.json`, `bundle.windows.json`).

## Signing on macOS

macOS ties the Accessibility grant to the app's signature. An ad-hoc build gets a new identity every time, so the grant silently stops working and the hotkey goes dead. Sign every local build with the same certificate; self-signed is enough:

```sh
APPLE_SIGNING_IDENTITY="<your identity>" npm run bundle
```

## Tests

```sh
cd src-tauri
cargo test
```

On Windows, run `node scripts/llama-dlls.mjs debug` from the repo root after the first build: llama-cpp-sys leaves its DLLs in its build folder, and the tests cannot start without them next to the binary (`npm run bundle` does the same for release).

`src/engine_tests.rs` runs the real models. Those tests are ignored by default; the header of that file shows how to run them.

## CI

`.github/workflows/build.yml` builds and tests on macOS and a Windows runner.
