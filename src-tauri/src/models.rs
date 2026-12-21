//! Model catalog and downloader. Files land in `<app data>/models`.

use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;

/// One downloadable model. Everything that differs per model lives here: adding an entry is all a
/// new speech engine or rewrite model needs, plus a `Speech` variant and adapter for a new runtime.
pub struct ModelSpec {
    pub id: &'static str,
    pub name: &'static str,
    /// English. The UI shows its own translation when it has one.
    pub purpose: &'static str,
    pub kind: Kind,
    /// What the runtime opens, relative to the models dir: a file or a directory of `files`.
    pub path: &'static str,
    /// (url, path relative to the models dir, size in bytes)
    pub files: &'static [(&'static str, &'static str, u64)],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Speech(Speech),
    /// `drafter`: speculative-decoding companion file, relative to the models dir.
    Rewrite {
        drafter: Option<&'static str>,
    },
    Vad,
    Speaker,
}

/// Speech runtime. Each has an adapter in `stt.rs`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Speech {
    Parakeet,
    #[cfg(target_os = "macos")]
    ParakeetCoreMl,
    Whisper,
}

impl Kind {
    /// For the UI: "speech" | "rewrite" | "vad" | "speaker".
    fn name(self) -> &'static str {
        match self {
            Kind::Speech(_) => "speech",
            Kind::Rewrite { .. } => "rewrite",
            Kind::Vad => "vad",
            Kind::Speaker => "speaker",
        }
    }
}

pub const VAD_FILE: &str = "silero_vad_v4.onnx";
pub const LLM_FILE: &str = "gemma-3-4b-it-Q4_K_M.gguf";
const WHISPER_FILE: &str = "ggml-large-v3-turbo-q5_0.bin";
const GEMMA4_FILE: &str = "gemma-4-E2B-it-Q4_0.gguf";
const GEMMA4_DRAFTER: &str = "mtp-gemma-4-E2B-it-Q4_0.gguf";
pub const SPEAKER_FILE: &str = "wespeaker_en_voxceleb_resnet34.onnx";

/// Order is display order: speech engines fastest first.
pub const CATALOG: &[ModelSpec] = &[
    // Pinned revision: the repo also holds other variants and gets reorganised.
    // Encoder_v2 is the int8 export, stored under the name the engine loads.
    #[cfg(target_os = "macos")]
    ModelSpec {
        id: "parakeet-coreml",
        name: "Parakeet TDT 0.6B v3 CoreML",
        purpose: "Speech to text. Fastest on a Mac, 25 European languages.",
        kind: Kind::Speech(Speech::ParakeetCoreMl),
        path: "parakeet-tdt-0.6b-v3-coreml",
        files: &[
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Encoder_v2.mlmodelc/analytics/coremldata.bin", "parakeet-tdt-0.6b-v3-coreml/Encoder.mlmodelc/analytics/coremldata.bin", 243),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Encoder_v2.mlmodelc/coremldata.bin", "parakeet-tdt-0.6b-v3-coreml/Encoder.mlmodelc/coremldata.bin", 478),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Encoder_v2.mlmodelc/model.mil", "parakeet-tdt-0.6b-v3-coreml/Encoder.mlmodelc/model.mil", 1_002_653),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Encoder_v2.mlmodelc/weights/weight.bin", "parakeet-tdt-0.6b-v3-coreml/Encoder.mlmodelc/weights/weight.bin", 594_211_328),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Preprocessor.mlmodelc/analytics/coremldata.bin", "parakeet-tdt-0.6b-v3-coreml/Preprocessor.mlmodelc/analytics/coremldata.bin", 243),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Preprocessor.mlmodelc/coremldata.bin", "parakeet-tdt-0.6b-v3-coreml/Preprocessor.mlmodelc/coremldata.bin", 486),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Preprocessor.mlmodelc/metadata.json", "parakeet-tdt-0.6b-v3-coreml/Preprocessor.mlmodelc/metadata.json", 2_841),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Preprocessor.mlmodelc/model.mil", "parakeet-tdt-0.6b-v3-coreml/Preprocessor.mlmodelc/model.mil", 28_181),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Preprocessor.mlmodelc/weights/weight.bin", "parakeet-tdt-0.6b-v3-coreml/Preprocessor.mlmodelc/weights/weight.bin", 491_072),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Decoder.mlmodelc/analytics/coremldata.bin", "parakeet-tdt-0.6b-v3-coreml/Decoder.mlmodelc/analytics/coremldata.bin", 243),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Decoder.mlmodelc/coremldata.bin", "parakeet-tdt-0.6b-v3-coreml/Decoder.mlmodelc/coremldata.bin", 554),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Decoder.mlmodelc/metadata.json", "parakeet-tdt-0.6b-v3-coreml/Decoder.mlmodelc/metadata.json", 3_427),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Decoder.mlmodelc/model.mil", "parakeet-tdt-0.6b-v3-coreml/Decoder.mlmodelc/model.mil", 13_110),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/Decoder.mlmodelc/weights/weight.bin", "parakeet-tdt-0.6b-v3-coreml/Decoder.mlmodelc/weights/weight.bin", 23_604_992),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/JointDecision.mlmodelc/analytics/coremldata.bin", "parakeet-tdt-0.6b-v3-coreml/JointDecision.mlmodelc/analytics/coremldata.bin", 243),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/JointDecision.mlmodelc/coremldata.bin", "parakeet-tdt-0.6b-v3-coreml/JointDecision.mlmodelc/coremldata.bin", 534),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/JointDecision.mlmodelc/metadata.json", "parakeet-tdt-0.6b-v3-coreml/JointDecision.mlmodelc/metadata.json", 2_936),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/JointDecision.mlmodelc/model.mil", "parakeet-tdt-0.6b-v3-coreml/JointDecision.mlmodelc/model.mil", 9_723),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/JointDecision.mlmodelc/weights/weight.bin", "parakeet-tdt-0.6b-v3-coreml/JointDecision.mlmodelc/weights/weight.bin", 12_642_764),
            ("https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/7dd20fe6b1797d35f5e3307e8b1732d9a178edfe/parakeet_v3_vocab.json", "parakeet-tdt-0.6b-v3-coreml/parakeet_v3_vocab.json", 151_122),
        ],
    },
    ModelSpec {
        id: "parakeet",
        name: "Parakeet TDT 0.6B v3",
        purpose: "Speech to text. Fast, 25 European languages.",
        kind: Kind::Speech(Speech::Parakeet),
        path: "parakeet-tdt-0.6b-v3-int8",
        files: &[
            ("https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/encoder-model.int8.onnx", "parakeet-tdt-0.6b-v3-int8/encoder-model.int8.onnx", 636_386_400),
            ("https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/decoder_joint-model.int8.onnx", "parakeet-tdt-0.6b-v3-int8/decoder_joint-model.int8.onnx", 30_045_854),
            ("https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/nemo128.onnx", "parakeet-tdt-0.6b-v3-int8/nemo128.onnx", 138_778),
            ("https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/vocab.txt", "parakeet-tdt-0.6b-v3-int8/vocab.txt", 93_939),
        ],
    },
    ModelSpec {
        id: "whisper",
        name: "Whisper large-v3-turbo",
        purpose: "Speech to text. Slower, 99 languages.",
        kind: Kind::Speech(Speech::Whisper),
        path: WHISPER_FILE,
        files: &[("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin", WHISPER_FILE, 574_041_195)],
    },
    ModelSpec {
        id: "vad",
        name: "Silero VAD",
        purpose: "Splits meeting audio into utterances.",
        kind: Kind::Vad,
        path: VAD_FILE,
        files: &[("https://github.com/snakers4/silero-vad/raw/v4.0/files/silero_vad.onnx", VAD_FILE, 1_807_522)],
    },
    ModelSpec {
        id: "speaker",
        name: "WeSpeaker ResNet34",
        purpose: "Tells the voices in a meeting apart and recognises the ones you named.",
        kind: Kind::Speaker,
        path: SPEAKER_FILE,
        files: &[("https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/wespeaker_en_voxceleb_resnet34.onnx", SPEAKER_FILE, 26_534_404)],
    },
    ModelSpec {
        id: "llm",
        name: "Gemma 3 4B",
        purpose: "Style rewrites and meeting summaries.",
        kind: Kind::Rewrite { drafter: None },
        path: LLM_FILE,
        files: &[("https://huggingface.co/ggml-org/gemma-3-4b-it-GGUF/resolve/main/gemma-3-4b-it-Q4_K_M.gguf", LLM_FILE, 2_489_757_856)],
    },
    ModelSpec {
        id: "llm-gemma4",
        name: "Gemma 4 E2B",
        purpose: "Style rewrites and meeting summaries. About twice as fast.",
        kind: Kind::Rewrite {
            drafter: Some(GEMMA4_DRAFTER),
        },
        path: GEMMA4_FILE,
        files: &[
            ("https://huggingface.co/ggml-org/gemma-4-E2B-it-GGUF/resolve/2a8538c2e2d4687953a86c422c7c623cfd022880/gemma-4-E2B-it-Q4_0.gguf", GEMMA4_FILE, 2_841_481_184),
            ("https://huggingface.co/ggml-org/gemma-4-E2B-it-GGUF/resolve/2a8538c2e2d4687953a86c422c7c623cfd022880/mtp-gemma-4-E2B-it-Q4_0.gguf", GEMMA4_DRAFTER, 59_235_872),
        ],
    },
];

/// Catalog entry `id`, when this platform has it.
pub fn spec(id: &str) -> Option<&'static ModelSpec> {
    CATALOG.iter().find(|m| m.id == id)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    pub id: &'static str,
    pub name: &'static str,
    /// See `Kind::name`.
    pub kind: &'static str,
    pub purpose: &'static str,
    pub size: u64,
    pub installed: bool,
    pub downloading: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Progress {
    id: &'static str,
    downloaded: u64,
    total: u64,
    error: Option<String>,
    done: bool,
}

pub struct Models {
    pub dir: PathBuf,
    active: Mutex<HashSet<&'static str>>,
}

impl Models {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            active: Mutex::new(HashSet::new()),
        }
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    /// The rewrite model `id` with its drafter, once downloaded.
    pub fn llm(&self, id: &str) -> Option<crate::llm::Source> {
        let spec = spec(id)?;
        let Kind::Rewrite { drafter } = spec.kind else {
            return None;
        };
        self.installed(id).then(|| crate::llm::Source {
            model: self.path(spec.path),
            drafter: drafter.map(|file| self.path(file)),
        })
    }

    pub fn installed(&self, id: &str) -> bool {
        spec(id).is_some_and(|m| m.files.iter().all(|(_, rel, _)| self.path(rel).is_file()))
    }

    pub fn list(&self) -> Vec<ModelStatus> {
        let active = self.active.lock();
        CATALOG
            .iter()
            .map(|m| ModelStatus {
                id: m.id,
                name: m.name,
                kind: m.kind.name(),
                purpose: m.purpose,
                size: m.files.iter().map(|f| f.2).sum(),
                installed: self.installed(m.id),
                downloading: active.contains(m.id),
            })
            .collect()
    }

    /// Downloads every missing file of a model. Progress goes out as `model-progress` events.
    pub async fn download(&self, app: AppHandle, id: &str) -> Result<()> {
        let spec = spec(id).ok_or_else(|| anyhow!("unknown model {id}"))?;
        if !self.active.lock().insert(spec.id) {
            return Ok(());
        }
        let result = self.download_files(&app, spec).await;
        self.active.lock().remove(spec.id);
        let _ = app.emit(
            "model-progress",
            Progress {
                id: spec.id,
                downloaded: 0,
                total: 0,
                error: result.as_ref().err().map(|e| e.to_string()),
                done: true,
            },
        );
        result
    }

    async fn download_files(&self, app: &AppHandle, spec: &'static ModelSpec) -> Result<()> {
        let total: u64 = spec.files.iter().map(|f| f.2).sum();
        let mut done: u64 = 0;
        let client = reqwest::Client::new();
        for (url, rel, size) in spec.files {
            let dest = self.path(rel);
            if dest.is_file() {
                done += size;
                continue;
            }
            let base = done;
            done += fetch(&client, url, &dest, move |n| {
                let _ = app.emit(
                    "model-progress",
                    Progress {
                        id: spec.id,
                        downloaded: base + n,
                        total,
                        error: None,
                        done: false,
                    },
                );
            })
            .await?;
        }
        Ok(())
    }
}

/// Streams `url` into `dest` through a `.part` file so a broken download never looks installed.
async fn fetch(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    progress: impl Fn(u64),
) -> Result<u64> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part = dest.with_extension("part");
    let resp = client.get(url).send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(&part).await?;
    let mut stream = resp.bytes_stream();
    let mut written: u64 = 0;
    let mut last_report: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk).await?;
        written += chunk.len() as u64;
        if written - last_report > 2_000_000 {
            last_report = written;
            progress(written);
        }
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&part, dest).await?;
    progress(written);
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Network: downloads the 2 MB VAD model with the real downloader.
    #[tokio::test]
    #[ignore]
    async fn fetch_downloads_through_part_file() {
        let dir = std::env::temp_dir().join(format!("verzaell-fetch-{}", std::process::id()));
        let spec = spec("vad").unwrap();
        let (url, rel, size) = spec.files[0];
        let dest = dir.join(rel);
        let written = fetch(&reqwest::Client::new(), url, &dest, |_| {})
            .await
            .unwrap();
        assert_eq!(written, size);
        assert_eq!(std::fs::metadata(&dest).unwrap().len(), size);
        assert!(!dest.with_extension("part").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn catalog_paths_belong_to_their_files() {
        for m in CATALOG {
            let covered = |p: &str| {
                m.files
                    .iter()
                    .any(|(_, rel, _)| *rel == p || rel.starts_with(&format!("{p}/")))
            };
            assert!(
                covered(m.path),
                "{}: path {} not among its files",
                m.id,
                m.path
            );
            if let Kind::Rewrite { drafter: Some(d) } = m.kind {
                assert!(covered(d), "{}: drafter {d} not among its files", m.id);
            }
        }
        let mut ids: Vec<_> = CATALOG.iter().map(|m| m.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), CATALOG.len(), "duplicate catalog id");
    }
}
