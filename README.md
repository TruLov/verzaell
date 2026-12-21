<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="96" alt="Verzäll icon">

# Verzäll

**Hättste nit jedaach: Schwaade es flöcker wie Tippe.**<br>
<sub><i>Who knew: talking beats typing.</i> (Kölsch, the dialect of Cologne)</sub>

Local dictation and meeting notes for macOS and Windows.<br>
Hold a key, speak, the text lands in whatever app you are in.

![macOS](https://img.shields.io/badge/macOS-ready-success) ![Windows](https://img.shields.io/badge/Windows-untested-orange) ![Offline](https://img.shields.io/badge/runs-100%25%20offline-blue) ![License](https://img.shields.io/badge/license-MIT-lightgrey)

<img src="docs/hero.gif" width="640" alt="Holding the hotkey, speaking, and the sentence appears in TextEdit">

🎙️ **Dictate into any app** · 📝 **Meeting notes by themselves** · 🔒 **Nothing leaves your computer**

</div>

## Features

**Core**
- **Dictation everywhere.** Hold right Option (macOS) or right Ctrl (Windows), talk, release.
- **Meeting notes.** Notices when a call starts, transcribes "Me" and "Them" live, writes a summary with action items.
- **Audio and video files.** Drop a recording on the window, get transcript, speakers and summary.

**Smart**
- **Two speech engines.** Parakeet (fast, 25 European languages) or Whisper (99 languages).
- **Styles.** A local language model rewrites what you said: clean, formal, bullets, or your own instructions.
- **Named speakers.** Tells voices apart and remembers them across meetings.
- **Dictionary.** Names, jargon and spoken shortcuts.

**Extras**
- **History and insights.** Search, redo with another model, words per day, time saved.
- **Bench.** Race the speech models or styles on your own recordings.
- **Looks.** Light and dark, 14 colour schemes, your own theme, sidebar or dock.

<details>
<summary>All the details</summary>

- **Hotkey:** tap twice for hands-free, press again to finish. Esc cancels and is not passed on. The pill at the bottom shows your words live.
- **Styles** can be set per app, applied to selected text with a second hotkey, or applied later from History. A rewrite always stays in the language you spoke. Default model is Gemma 3 4B; any GGUF file works.
- **Meetings:** Verzäll asks, starts by itself, or stays quiet; your choice. Notes can be paused. Fix a line afterwards and Verzäll offers to remember the correction.
- **Speakers:** with the speaker model from Models, other voices become "Speaker 2", "Speaker 3". Click a label to name it. Lines can be moved to another speaker; remembered voices are managed in Settings.
- **File formats:** WAV, MP3, M4A/AAC, FLAC, Ogg Vorbis, MP4/MOV. Not yet: Opus, AC-3, surround AAC.
- **Start page:** reorderable widgets for activity, achievements, and the money you kept compared with a dictation subscription.
- **Bench:** measures speed and accuracy against what you really said, marks differing words, lets you tune and save a style's instruction. Recordings are kept 30 days (adjustable, 0 turns it off).
- **Colour schemes:** Ash, Afterlife, Sorbet, Harvest, Tide, Tabac, Gruvbox, Rosé Pine, Tokyo Night, Catppuccin, Nord, Everforest, Dracula, Solarized. Sidebar folds with Cmd/Ctrl+B.

</details>

## Quick start

Needs Rust (stable), Node 22 and CMake (on Windows also the MSVC build tools, Vulkan SDK and Ninja, see [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)).

```sh
npm install
APPLE_SIGNING_IDENTITY="<your identity>" npm run bundle
```

Open the app from `src-tauri/target/release/bundle`, go to **Models** and download a speech model. The language model is only needed for styles and summaries.

> [!WARNING]
> **Sign every macOS build with the same certificate** (self-signed is fine). macOS ties the Accessibility grant to the signature, so an unsigned build silently loses it and the hotkey goes dead.

## Privacy

Speech recognition, rewriting and summaries all run on your machine. Nothing is uploaded.

| | |
|---|---|
| **Stored** | History, meetings, voice prints, settings (SQLite) |
| **Where** | `~/Library/Application Support/dev.verzaell.app` or `%APPDATA%\dev.verzaell.app` |
| **Uploaded** | Nothing. Models are downloaded once. |

macOS asks for **Accessibility** (hotkey and paste), **Microphone**, and **System audio recording** (the other side of a call, macOS 14.2+). Windows asks for nothing. Window titles are not recorded; that would need Screen Recording, which Verzäll does not request.

> [!NOTE]
> Recording a call may require everyone's consent. That is your responsibility. Voice prints are biometric data; they stay local until you press Forget.

## Status

| | macOS | Windows |
|---|---|---|
| Builds and runs | ✅ | ⚠️ written, not yet run |
| Tested against real models | ✅ | CI only |
| GPU | Metal | CPU only |

<details>
<summary>Known limits</summary>

- Speaker separation was tuned on clean English speech. On real calls a voice is sometimes split in two (give both the same name to merge). Two people talking in one breath get one label.
- The Windows build is compiled and tested by `.github/workflows/build.yml`; expect fixes after its first run.

</details>

## Contributing

How it is built: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Build, sign, test: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## License

MIT, see [LICENSE](LICENSE). Models keep their own licenses; the speaker model is WeSpeaker ResNet34 trained on VoxCeleb (CC BY 4.0).
