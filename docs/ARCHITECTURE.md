# Architecture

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

## Inserting text

Text is put on the clipboard, Cmd/Ctrl+V is sent, and the previous clipboard is restored shortly after.

## Data

`~/Library/Application Support/dev.verzaell.app` on macOS, `%APPDATA%\dev.verzaell.app` on Windows. The name of the app you dictate into is stored in History.

## Models

Downloaded on first use from the **Models** page. macOS runs Whisper and the language model on Metal; Windows runs everything on the CPU. The speaker model is WeSpeaker ResNet34 trained on VoxCeleb (CC BY 4.0).
