# Verzäll

Local voice dictation and meeting notes for macOS and Windows. Hold a key, speak, and the text is pasted into whatever app has focus. When a call starts, Verzäll offers to transcribe it and writes a summary afterwards. Speech recognition and rewriting run on your computer; nothing is uploaded.

## Features

- **Dictation into any app.** Hold the hotkey to talk (default: right Option on macOS, right Ctrl on Windows). Tap it twice to keep listening hands-free, press again to finish. Esc cancels a dictation at any point and is not passed on to the app you are in. The pill at the bottom of the screen shows the words while you speak.
- **Two speech engines, switchable.** Parakeet TDT v3 (fast, 25 European languages) and Whisper large-v3-turbo (99 languages).
- **Styles.** A local language model (Gemma 3 4B by default, any GGUF file works) can rewrite what you said: clean, formal, casual, concise, bullets, or your own instructions. Styles can be set per app, applied to selected text with a second hotkey, or applied later from History. A rewrite always stays in the language you spoke.
- **Meeting notes.** Verzäll notices when a call app or browser starts using the microphone and asks whether to take notes (or starts by itself, or stays quiet; your choice). Your microphone is transcribed as "Me" and the system audio as "Them". The transcript is written live while the call runs. A summary with decisions and action items is written when the call ends. Notes can be paused and resumed during a call. Afterwards you can correct a line, and Verzäll offers to remember the correction in the dictionary.
- **Named speakers.** With the speaker model from Models, the other voices in a call are told apart ("Speaker 2", "Speaker 3"). Click a label to give it a name; a named voice is recognised in later meetings. A single line can be moved to another speaker, and remembered voices are listed and forgotten in Settings.
- **Audio and video files.** Import a recording (button on the Meetings page, or drop the file on the window) and get the same transcript, speakers and summary as for a live call. Common formats work (WAV, MP3, M4A/AAC, FLAC, Ogg Vorbis, MP4/MOV with such audio); Opus, AC-3 and surround AAC do not yet.
- **History and insights.** Searchable dictation history, with Redo to run a kept recording again through another speech model or style, words dictated, speaking speed, time saved compared with typing, streaks, words per day and hour, and which apps you dictate into.
- **Start page.** Widgets you can reorder and hide: an activity calendar, achievements, and the money you kept compared with a dictation subscription, with what each month of it would buy.
- **Bench.** Pick a recent dictation, then race the speech models on its recording (speed, and accuracy against the text you really said) or race the styles on its text, which appear word by word. Models that are not downloaded yet can be ticked and are fetched first. A style's instruction can be adjusted, tried and saved from there. The original result always stays on show, with differing words marked. Recordings are kept for 30 days for this (adjustable, 0 turns it off) and never leave the computer.
- **Looks.** Light and dark mode, built-in colour schemes (Ash, Afterlife, Sorbet, Harvest, Tide, Tabac, Gruvbox, Rosé Pine, Tokyo Night, Catppuccin, Nord, Everforest, Dracula, Solarized), an editor to make your own, and a choice between a folding sidebar (Cmd/Ctrl+B) and a dock that stays out of the way.
- **Dictionary.** Names and jargon to recognise, and spoken shortcuts that expand to longer text.

## Build

Requirements: Rust (stable), Node 22, CMake. On Windows also the MSVC build tools.

With Nix, `nix develop` (or direnv with `direnv allow`) provides CMake; Rust, Node and Xcode come from your system.

```
npm install
npm run bundle
```

The app bundle is written to `src-tauri/target/release/bundle`. On first launch open **Models** and download a speech model; the language model is only needed for styles and meeting summaries.

### Signing on macOS

macOS ties the Accessibility grant to the app's signature. An unsigned (ad-hoc) build gets a new identity with every build, so the grant silently stops working and the hotkey goes dead. Sign every local build with the same certificate, self-signed is enough:

```
APPLE_SIGNING_IDENTITY="<your identity>" npm run bundle
```

`npm run bundle` builds the release binary first, then bundles it with the llama.cpp libraries from `target/release` (`src-tauri/bundle.macos.json`, `bundle.windows.json`).

### Tests

```
cd src-tauri
cargo test
```

`src/engine_tests.rs` has tests that run the real models. They are ignored by default; the header of that file shows how to run them.

## Permissions

macOS asks for:

- **Accessibility** - to see the global hotkey and to paste. Without it dictation cannot start.
- **Microphone** - to hear you.
- **System audio recording** - to hear the other side of a call (macOS 14.2 or later).

The name of the app you dictate into is recorded in History; window titles are not available on macOS without the Screen Recording permission, which Verzäll does not request.

Windows needs no special permissions.

## How it works

| Part | Where |
|---|---|
| Hotkey state machine (hold, double tap, cancel) | `src-tauri/src/hotkey.rs` |
| Key listener, paste, microphone-in-use lookup per OS | `src-tauri/src/platform/` |
| Capture and resampling to 16 kHz | `src-tauri/src/audio.rs` |
| Dictation pipeline | `src-tauri/src/dictation.rs` |
| Meeting detector, recorder, summary | `src-tauri/src/meeting.rs` |
| File import (decode, resample) | `src-tauri/src/import.rs` |
| Speaker separation and voice prints | `src-tauri/src/speakers.rs` |
| Speech engines / language model | `src-tauri/src/stt.rs`, `src-tauri/src/llm.rs` |
| Storage (SQLite) | `src-tauri/src/db.rs` |
| UI (React) | `src/` |

Text is inserted by putting it on the clipboard, sending Cmd/Ctrl+V, and restoring the previous clipboard shortly after.

Data lives in `~/Library/Application Support/dev.verzaell.app` on macOS and `%APPDATA%\dev.verzaell.app` on Windows.

## Status and limits

- macOS: builds and starts; speech recognition with both engines, the rewrite model and the model downloader are covered by tests against the real models.
- Windows: the code is written but has not been compiled or run yet. The GitHub Actions workflow in `.github/workflows/build.yml` builds and tests it on a Windows runner; expect to fix things after its first run.
- Windows runs all models on the CPU. macOS uses Metal for Whisper and the language model.
- Speaker separation was tuned on clean English read speech. On real call audio expect a voice to be split in two now and then (merge by giving both the same name). Two people talking in one breath get one label. Voice prints are biometric data; they stay in the local database until you press Forget.
- The speaker model is WeSpeaker ResNet34 trained on VoxCeleb (CC BY 4.0).
- Recording a call may require the consent of everyone on it. That is your responsibility.

## License

MIT, see `LICENSE`. Models are downloaded on first use and keep their own licenses.
