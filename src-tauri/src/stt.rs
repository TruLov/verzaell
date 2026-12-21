//! Speech to text. One engine is kept loaded; switching engines frees the old one, then loads.
//! Engines sit behind `Engine`; `Engines` finds and loads them. Real: catalog models on disk.
//! Tests: a fake (see tests below).

use crate::models::{self, Kind, Models, Speech};
use anyhow::{anyhow, Context, Result};
use parking_lot::Mutex;
use std::path::Path;
use transcribe_rs::onnx::parakeet::ParakeetModel;
use transcribe_rs::onnx::Quantization;
use transcribe_rs::whisper_cpp::{WhisperEngine, WhisperInferenceParams};
use transcribe_rs::{SpeechModel, TranscribeOptions};

/// A loaded speech model. `samples`: 16 kHz mono. `language`: None = detect.
/// `hint`: vocabulary bias; engines that cannot use it ignore it.
pub trait Engine: Send {
    fn transcribe(
        &mut self,
        samples: &[f32],
        language: Option<&str>,
        hint: Option<&str>,
    ) -> Result<String>;
}

/// Where engines come from.
pub trait Engines: Send + Sync {
    /// Speech engine `id` exists on this platform and is downloaded.
    fn installed(&self, id: &str) -> bool;
    /// Only called for installed ids.
    fn load(&self, id: &str) -> Result<Box<dyn Engine>>;
}

pub struct Stt {
    engines: Box<dyn Engines>,
    loaded: Mutex<Option<(String, Box<dyn Engine>)>>,
}

impl Stt {
    pub fn new(engines: impl Engines + 'static) -> Self {
        Self {
            engines: Box::new(engines),
            loaded: Mutex::new(None),
        }
    }

    /// Ok when `engine` can run. Err: the user-facing "download it first" message.
    pub fn ready(&self, engine: &str) -> Result<()> {
        if self.engines.installed(engine) {
            Ok(())
        } else {
            Err(anyhow!(crate::i18n::engine_missing(engine)))
        }
    }

    /// Loads `engine` now, so the next `transcribe` measures recognition alone.
    pub fn warm(&self, engine: &str) -> Result<()> {
        self.ensure(&mut self.loaded.lock(), engine)
    }

    /// `samples`: 16 kHz mono. `language`: "auto" or ISO code. Text trimmed; empty: no speech.
    pub fn transcribe(
        &self,
        engine: &str,
        samples: &[f32],
        language: &str,
        hint: Option<&str>,
    ) -> Result<String> {
        let mut loaded = self.loaded.lock();
        self.ensure(&mut loaded, engine)?;
        let language = (language != "auto").then_some(language);
        let (_, model) = loaded.as_mut().expect("ensured");
        Ok(model
            .transcribe(samples, language, hint)?
            .trim()
            .to_string())
    }

    fn ensure(&self, loaded: &mut Option<(String, Box<dyn Engine>)>, engine: &str) -> Result<()> {
        if loaded.as_ref().map(|(id, _)| id.as_str()) != Some(engine) {
            self.ready(engine)?;
            *loaded = None; // free the old model before loading the next
            *loaded = Some((engine.to_string(), self.engines.load(engine)?));
        }
        Ok(())
    }
}

/// Real engines: speech entries of the catalog, loaded from the models dir.
impl Engines for Models {
    fn installed(&self, id: &str) -> bool {
        models::spec(id).is_some_and(|m| matches!(m.kind, Kind::Speech(_)))
            && Models::installed(self, id)
    }

    fn load(&self, id: &str) -> Result<Box<dyn Engine>> {
        let spec = models::spec(id).ok_or_else(|| anyhow!("unknown engine {id}"))?;
        let Kind::Speech(runtime) = spec.kind else {
            return Err(anyhow!("{id} is not a speech engine"));
        };
        let path = self.path(spec.path);
        load(runtime, &path).with_context(|| format!("loading {}", spec.name))
    }
}

fn load(runtime: Speech, path: &Path) -> Result<Box<dyn Engine>> {
    Ok(match runtime {
        Speech::Parakeet => Box::new(Parakeet(
            ParakeetModel::load(path, &Quantization::Int8).map_err(|e| anyhow!("{e}"))?,
        )),
        #[cfg(target_os = "macos")]
        Speech::ParakeetCoreMl => Box::new(crate::stt_coreml::Parakeet::load(path)?),
        Speech::Whisper => Box::new(Whisper(
            WhisperEngine::load(path).map_err(|e| anyhow!("{e}"))?,
        )),
    })
}

struct Parakeet(ParakeetModel);

impl Engine for Parakeet {
    /// No vocabulary bias in Parakeet: `hint` is ignored.
    fn transcribe(
        &mut self,
        samples: &[f32],
        language: Option<&str>,
        _: Option<&str>,
    ) -> Result<String> {
        let options = TranscribeOptions {
            language: language.map(str::to_string),
            ..Default::default()
        };
        let result = self
            .0
            .transcribe(samples, &options)
            .map_err(|e| anyhow!("transcription failed: {e}"))?;
        Ok(result.text)
    }
}

/// Detects the language itself and has no vocabulary bias: both arguments are ignored.
#[cfg(target_os = "macos")]
impl Engine for crate::stt_coreml::Parakeet {
    fn transcribe(&mut self, samples: &[f32], _: Option<&str>, _: Option<&str>) -> Result<String> {
        crate::stt_coreml::Parakeet::transcribe(self, samples)
    }
}

struct Whisper(WhisperEngine);

impl Engine for Whisper {
    fn transcribe(
        &mut self,
        samples: &[f32],
        language: Option<&str>,
        hint: Option<&str>,
    ) -> Result<String> {
        let params = WhisperInferenceParams {
            language: language.map(str::to_string),
            initial_prompt: hint.map(str::to_string),
            ..Default::default()
        };
        let result = self
            .0
            .transcribe_with(samples, &params)
            .map_err(|e| anyhow!("transcription failed: {e}"))?;
        Ok(result.text)
    }
}

#[cfg(test)]
pub mod fake {
    //! Engines without models: each "hears" its id, the language and the hint.
    use super::{Engine, Engines};
    use anyhow::Result;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[derive(Default, Clone)]
    pub struct Fake {
        pub installed: Vec<&'static str>,
        /// Loads so far, to see switching and reuse.
        pub loads: Arc<AtomicUsize>,
    }

    struct Heard(String);

    impl Engine for Heard {
        fn transcribe(
            &mut self,
            samples: &[f32],
            language: Option<&str>,
            hint: Option<&str>,
        ) -> Result<String> {
            Ok(format!(
                " {} {} samples lang={} hint={} ",
                self.0,
                samples.len(),
                language.unwrap_or("auto"),
                hint.unwrap_or("-")
            ))
        }
    }

    impl Engines for Fake {
        fn installed(&self, id: &str) -> bool {
            self.installed.contains(&id)
        }
        fn load(&self, id: &str) -> Result<Box<dyn Engine>> {
            self.loads.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(Heard(id.to_string())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::Stt;
    use std::sync::atomic::Ordering;

    fn stt() -> (Stt, Fake) {
        let fake = Fake {
            installed: vec!["a", "b"],
            ..Default::default()
        };
        (Stt::new(fake.clone()), fake)
    }

    #[test]
    fn keeps_one_engine_and_reloads_on_switch() {
        let (stt, fake) = stt();
        stt.warm("a").unwrap();
        stt.transcribe("a", &[0.0; 3], "auto", None).unwrap();
        assert_eq!(fake.loads.load(Ordering::Relaxed), 1);
        assert_eq!(
            stt.transcribe("b", &[0.0; 3], "de", Some("x")).unwrap(),
            "b 3 samples lang=de hint=x"
        );
        assert_eq!(fake.loads.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn missing_engine_is_the_user_message_and_keeps_the_loaded_one() {
        let (stt, fake) = stt();
        stt.warm("a").unwrap();
        let err = stt.transcribe("c", &[], "auto", None).unwrap_err();
        assert_eq!(err.to_string(), crate::i18n::engine_missing("c"));
        assert!(stt.ready("c").is_err() && stt.ready("a").is_ok());
        stt.transcribe("a", &[], "auto", None).unwrap();
        assert_eq!(fake.loads.load(Ordering::Relaxed), 1);
    }
}
