//! Parakeet TDT through CoreML. Encoder runs on the Neural Engine: ~10x the ONNX engine in `stt.rs`.
//!
//! Model: four compiled CoreML parts, fixed 15 s input. Longer audio: overlapping windows,
//! encoder frames joined at the quietest spot of each overlap, one decode over all frames.
//! Trade-off against ONNX: the encoder never sees more than 15 s of context.

use crate::audio::SAMPLE_RATE;
use anyhow::{anyhow, bail, Context, Result};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::AnyThread;
use objc2_core_ml::{
    MLComputeUnits, MLDictionaryFeatureProvider, MLFeatureProvider, MLFeatureValue, MLModel,
    MLModelConfiguration, MLMultiArray, MLMultiArrayDataType,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL};
use std::path::Path;

/// Model input: 15 s.
const WINDOW: usize = SAMPLE_RATE * 15;
/// Audio per encoder frame: 80 ms.
const FRAME: usize = SAMPLE_RATE * 8 / 100;
/// Distance between window starts. Whole frames, so all windows share one frame grid.
/// Leaves neighbours ~4 s of shared audio.
const STEP: usize = SAMPLE_RATE * 11 / FRAME * FRAME;
/// Windows are joined at least this far from a window edge: frames there lack context.
const EDGE: usize = SAMPLE_RATE;
/// Encoder output size per frame.
const ENCODER_DIM: usize = 1024;
/// Tokens one frame may emit before decoding moves on.
const MAX_TOKENS_PER_FRAME: usize = 10;

struct Model(Retained<MLModel>);

// SAFETY: MLModel predictions are thread-safe (Apple docs). All use sits behind the `Stt` mutex anyway.
unsafe impl Send for Model {}

type Features = Retained<ProtocolObject<dyn MLFeatureProvider>>;

fn ns_error(what: &str, error: Retained<NSError>) -> anyhow::Error {
    anyhow!("{what}: {}", error.localizedDescription())
}

impl Model {
    fn load(dir: &Path, name: &str, units: MLComputeUnits) -> Result<Self> {
        let path = dir.join(name);
        let path = path.to_str().context("model path is not UTF-8")?;
        // SAFETY: plain CoreML calls on valid objects.
        unsafe {
            let config = MLModelConfiguration::new();
            config.setComputeUnits(units);
            let url = NSURL::fileURLWithPath(&NSString::from_str(path));
            MLModel::modelWithContentsOfURL_configuration_error(&url, &config)
                .map(Model)
                .map_err(|e| ns_error(&format!("loading {name}"), e))
        }
    }

    fn run(&self, inputs: &[(&str, &MLMultiArray)]) -> Result<Features> {
        let keys: Vec<_> = inputs.iter().map(|(k, _)| NSString::from_str(k)).collect();
        // SAFETY: values are MLFeatureValue, what the provider expects.
        unsafe {
            let values: Vec<Retained<AnyObject>> = inputs
                .iter()
                .map(|(_, v)| {
                    Retained::into_super(Retained::into_super(
                        MLFeatureValue::featureValueWithMultiArray(v),
                    ))
                })
                .collect();
            let keys: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
            let values: Vec<&AnyObject> = values.iter().map(|v| &**v).collect();
            let dictionary = NSDictionary::from_slices(&keys, &values);
            let provider = MLDictionaryFeatureProvider::initWithDictionary_error(
                MLDictionaryFeatureProvider::alloc(),
                &dictionary,
            )
            .map_err(|e| ns_error("model input", e))?;
            self.0
                .predictionFromFeatures_error(ProtocolObject::from_ref(&*provider))
                .map_err(|e| ns_error("prediction", e))
        }
    }
}

fn output(features: &Features, name: &str) -> Result<Retained<MLMultiArray>> {
    // SAFETY: plain getters.
    unsafe {
        features
            .featureValueForName(&NSString::from_str(name))
            .and_then(|v| v.multiArrayValue())
            .with_context(|| format!("model output {name} missing"))
    }
}

fn tensor(shape: &[usize], data_type: MLMultiArrayDataType) -> Result<Retained<MLMultiArray>> {
    let shape: Vec<_> = shape.iter().map(|n| NSNumber::new_usize(*n)).collect();
    let shape = NSArray::from_retained_slice(&shape);
    // SAFETY: shape and type are valid.
    unsafe {
        MLMultiArray::initWithShape_dataType_error(MLMultiArray::alloc(), &shape, data_type)
            .map_err(|e| ns_error("allocating tensor", e))
    }
}

/// Elements of a tensor made by `tensor`: contiguous.
///
/// SAFETY: caller names the element type the tensor was made with and holds no other view.
#[allow(deprecated)] // dataPointer: the handler API needs blocks, for nothing gained here
#[allow(clippy::mut_from_ref)] // the memory belongs to the ObjC object, not to the Rust reference
unsafe fn elements<T>(array: &MLMultiArray) -> &mut [T] {
    std::slice::from_raw_parts_mut(array.dataPointer().as_ptr().cast(), array.count() as usize)
}

fn zeros(shape: &[usize]) -> Result<Retained<MLMultiArray>> {
    let array = tensor(shape, MLMultiArrayDataType::Float32)?;
    // SAFETY: Float32 tensor, just made.
    unsafe { elements::<f32>(&array) }.fill(0.0);
    Ok(array)
}

fn int(value: i32) -> Result<Retained<MLMultiArray>> {
    let array = tensor(&[1], MLMultiArrayDataType::Int32)?;
    // SAFETY: Int32 tensor, just made.
    let slots = unsafe { elements::<i32>(&array) };
    slots[0] = value;
    Ok(array)
}

/// First element of an Int32 output.
fn first_int(array: &MLMultiArray) -> Result<i32> {
    // SAFETY: type checked; a first element exists and sits at the data pointer whatever the strides.
    unsafe {
        if array.dataType() != MLMultiArrayDataType::Int32 || array.count() < 1 {
            bail!("model output is not Int32");
        }
        Ok(elements::<i32>(array)[0])
    }
}

pub struct Parakeet {
    preprocessor: Model,
    encoder: Model,
    decoder: Model,
    joint: Model,
    /// Token id -> piece. The id after the last one is "blank".
    vocab: Vec<String>,
}

impl Parakeet {
    /// `dir`: holds the four `.mlmodelc` folders and the vocabulary. First load on a machine
    /// takes ~15 s (CoreML compiles for the Neural Engine and caches that), later ones well under 1 s.
    pub fn load(dir: &Path) -> Result<Self> {
        let pieces: std::collections::HashMap<String, String> =
            serde_json::from_slice(&std::fs::read(dir.join("parakeet_v3_vocab.json"))?)
                .context("vocabulary")?;
        let vocab = (0..pieces.len())
            .map(|id| pieces.get(&id.to_string()).cloned())
            .collect::<Option<Vec<_>>>()
            .context("vocabulary has gaps")?;
        // Small models: CPU beats the round trip to the Neural Engine.
        let cpu = MLComputeUnits::CPUOnly;
        Ok(Self {
            preprocessor: Model::load(dir, "Preprocessor.mlmodelc", cpu)?,
            encoder: Model::load(dir, "Encoder.mlmodelc", MLComputeUnits::CPUAndNeuralEngine)?,
            decoder: Model::load(dir, "Decoder.mlmodelc", cpu)?,
            joint: Model::load(dir, "JointDecision.mlmodelc", cpu)?,
            vocab,
        })
    }

    /// `samples`: 16 kHz mono.
    pub fn transcribe(&self, samples: &[f32]) -> Result<String> {
        // Predictions hand out autoreleased objects, and this thread has no pool of its own.
        autoreleasepool(|_| {
            let mut frames = Vec::new();
            for part in windows(samples) {
                let encoded = self.encode(&samples[part.start..part.end])?;
                let from = part.first_frame.min(encoded.len());
                let to = part.last_frame.min(encoded.len());
                frames.extend_from_slice(&encoded[from..to]);
            }
            let tokens = self.decode(&frames)?;
            Ok(text(&tokens, &self.vocab))
        })
    }

    /// Encoder frames of one window of at most `WINDOW` samples.
    fn encode(&self, samples: &[f32]) -> Result<Vec<[f32; ENCODER_DIM]>> {
        let audio = zeros(&[1, WINDOW])?;
        // SAFETY: Float32 tensor, just made.
        let slots = unsafe { elements::<f32>(&audio) };
        slots[..samples.len()].copy_from_slice(samples);
        let mel = self.preprocessor.run(&[
            ("audio_signal", &audio),
            ("audio_length", &*int(samples.len() as i32)?),
        ])?;
        let out = self.encoder.run(&[
            ("mel", &*output(&mel, "mel")?),
            ("mel_length", &*output(&mel, "mel_length")?),
        ])?;
        let encoder = output(&out, "encoder")?; // [1, ENCODER_DIM, frames]
        let length = first_int(&*output(&out, "encoder_length")?)?;
        // SAFETY: getters; element type and extent checked before the read.
        unsafe {
            let dims = |list: Retained<NSArray<NSNumber>>| -> Vec<usize> {
                list.iter().map(|n| n.as_usize()).collect()
            };
            let (shape, strides) = (dims(encoder.shape()), dims(encoder.strides()));
            if encoder.dataType() != MLMultiArrayDataType::Float32
                || shape.len() != 3
                || shape[1] != ENCODER_DIM
            {
                bail!("unexpected encoder output {shape:?}");
            }
            let valid = (length.max(0) as usize).min(shape[2]);
            // Strides need not be dense: index through them. Last element read stays inside the array.
            let extent = (ENCODER_DIM - 1) * strides[1] + (shape[2] - 1) * strides[2] + 1;
            #[allow(deprecated)]
            let data: &[f32] =
                std::slice::from_raw_parts(encoder.dataPointer().as_ptr().cast(), extent);
            Ok((0..valid)
                .map(|t| std::array::from_fn(|d| data[d * strides[1] + t * strides[2]]))
                .collect())
        }
    }

    /// Greedy TDT decoding: per step the joint network names a token and how many frames to skip.
    fn decode(&self, frames: &[[f32; ENCODER_DIM]]) -> Result<Vec<usize>> {
        let blank = self.vocab.len() as i32;
        let target = tensor(&[1, 1], MLMultiArrayDataType::Int32)?;
        let one = int(1)?;
        let step = zeros(&[1, ENCODER_DIM, 1])?;
        let (mut h, mut c) = (zeros(&[2, 1, 640])?, zeros(&[2, 1, 640])?);
        // Prediction network after `token`: its output and the new state.
        let predict = |token: i32,
                       h: &mut Retained<MLMultiArray>,
                       c: &mut Retained<MLMultiArray>|
         -> Result<Retained<MLMultiArray>> {
            // SAFETY: Int32 tensor made above.
            let slots = unsafe { elements::<i32>(&target) };
            slots[0] = token;
            let out = self.decoder.run(&[
                ("targets", &target),
                ("target_length", &one),
                ("h_in", h),
                ("c_in", c),
            ])?;
            *h = output(&out, "h_out")?;
            *c = output(&out, "c_out")?;
            output(&out, "decoder")
        };

        // Blank doubles as start-of-sequence.
        let mut predicted = predict(blank, &mut h, &mut c)?;
        let mut tokens = Vec::new();
        let (mut t, mut emitted) = (0, 0);
        while t < frames.len() {
            // SAFETY: Float32 tensor made above.
            unsafe { elements::<f32>(&step) }.copy_from_slice(&frames[t]);
            let out = self
                .joint
                .run(&[("encoder_step", &step), ("decoder_step", &predicted)])?;
            let token = first_int(&*output(&out, "token_id")?)?;
            let mut skip = first_int(&*output(&out, "duration")?)?.max(0) as usize;
            if token != blank {
                tokens.push(token as usize);
                predicted = predict(token, &mut h, &mut c)?;
                emitted += 1;
            }
            // No step in time: allow a few tokens on one frame, then move on.
            if skip == 0 && (token == blank || emitted >= MAX_TOKENS_PER_FRAME) {
                skip = 1;
            }
            if skip > 0 {
                emitted = 0;
            }
            t += skip;
        }
        Ok(tokens)
    }
}

/// One encoder pass and the frames of it that are kept.
#[derive(Debug, PartialEq)]
struct Part {
    /// Samples fed to the encoder.
    start: usize,
    end: usize,
    /// Kept frames, counted from `start`.
    first_frame: usize,
    last_frame: usize,
}

/// Cuts `samples` into overlapping windows. Kept frames of neighbours meet at the quietest spot
/// of their overlap, so no word is split between two encoder passes.
fn windows(samples: &[f32]) -> Vec<Part> {
    let mut parts = Vec::new();
    let (mut start, mut from) = (0, 0);
    loop {
        let end = (start + WINDOW).min(samples.len());
        let last = end == samples.len();
        let next = start + STEP;
        let cut = if last {
            end.div_ceil(FRAME) * FRAME
        } else {
            quietest(samples, next + EDGE, end - EDGE)
        };
        parts.push(Part {
            start,
            end,
            first_frame: (from - start) / FRAME,
            last_frame: (cut - start) / FRAME,
        });
        if last {
            return parts;
        }
        (start, from) = (next, cut);
    }
}

/// Frame border in `from..to` with the least sound around it.
fn quietest(samples: &[f32], from: usize, to: usize) -> usize {
    let energy = |border: usize| -> f32 {
        let around = border.saturating_sub(2 * FRAME)..(border + 2 * FRAME).min(samples.len());
        samples[around].iter().map(|s| s * s).sum()
    };
    (from.div_ceil(FRAME)..=to / FRAME)
        .map(|frame| frame * FRAME)
        .min_by(|a, b| energy(*a).total_cmp(&energy(*b)))
        .unwrap_or(from)
}

/// Pieces to text. "▁" starts a word.
fn text(tokens: &[usize], vocab: &[String]) -> String {
    let joined: String = tokens
        .iter()
        .filter_map(|id| vocab.get(*id).map(String::as_str))
        .collect();
    joined.replace('▁', " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_audio_is_one_window() {
        let samples = vec![0.0; SAMPLE_RATE * 3 + 5];
        assert_eq!(
            windows(&samples),
            [Part {
                start: 0,
                end: samples.len(),
                first_frame: 0,
                last_frame: samples.len().div_ceil(FRAME),
            }]
        );
    }

    #[test]
    fn windows_meet_at_the_pause_without_gap_or_repeat() {
        // 40 s of noise with one silent second inside the first overlap.
        let mut samples: Vec<f32> = (0..SAMPLE_RATE * 40)
            .map(|i| if i % 2 == 0 { 0.5 } else { -0.5 })
            .collect();
        let pause = SAMPLE_RATE * 12 + SAMPLE_RATE / 2;
        samples[pause..pause + SAMPLE_RATE].fill(0.0);
        let parts = windows(&samples);
        assert_eq!(parts.len(), 4);
        // Each window takes over at the frame the one before stopped at.
        for pair in parts.windows(2) {
            assert_eq!(
                pair[0].start + pair[0].last_frame * FRAME,
                pair[1].start + pair[1].first_frame * FRAME
            );
        }
        let cut = parts[0].last_frame * FRAME;
        assert!((pause..pause + SAMPLE_RATE).contains(&cut), "{cut}");
        assert!(parts.iter().all(|p| p.end - p.start <= WINDOW));
        assert_eq!(parts.last().unwrap().end, samples.len());
    }

    #[test]
    fn pieces_become_words() {
        let vocab: Vec<String> = ["▁Gr", "üße", "▁aus", "▁Köln", "."]
            .map(String::from)
            .to_vec();
        assert_eq!(text(&[0, 1, 2, 3, 4, 99], &vocab), "Grüße aus Köln.");
    }
}
