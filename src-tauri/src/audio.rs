//! Mic and system-audio capture, delivered as 16 kHz mono f32.

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::mpsc;
use std::thread::JoinHandle;

pub const SAMPLE_RATE: usize = 16_000;

pub enum Source {
    /// Named input device, or the system default.
    Mic(Option<String>),
    /// Whatever the default output device is playing (loopback).
    System,
}

/// Running capture. Dropping it stops the stream and drops the sink.
pub struct Capture {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Capture {
    pub fn start(source: Source, sink: impl FnMut(&[f32]) + Send + 'static) -> Result<Self> {
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
        // cpal streams are not Send on every platform, so the stream lives and dies on this thread.
        let thread = std::thread::spawn(move || match build(source, sink) {
            Ok(stream) => {
                let _ = ready_tx.send(Ok(()));
                let _ = stop_rx.recv();
                drop(stream);
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e));
            }
        });
        ready_rx
            .recv()
            .map_err(|_| anyhow!("audio thread died"))??;
        Ok(Self {
            stop: Some(stop_tx),
            thread: Some(thread),
        })
    }
}

pub fn input_devices() -> Vec<String> {
    let Ok(devices) = cpal::default_host().input_devices() else {
        return vec![];
    };
    devices
        .filter_map(|d| d.description().ok().map(|d| d.name().to_string()))
        .collect()
}

fn build(source: Source, sink: impl FnMut(&[f32]) + Send + 'static) -> Result<cpal::Stream> {
    let host = cpal::default_host();
    let (device, config) = match source {
        Source::Mic(name) => {
            let named = name.and_then(|n| {
                host.input_devices()
                    .ok()?
                    .find(|d| d.description().map(|x| x.name() == n).unwrap_or(false))
            });
            let device = named
                .or_else(|| host.default_input_device())
                .ok_or_else(|| anyhow!("no microphone found"))?;
            let config = device.default_input_config()?;
            (device, config)
        }
        Source::System => {
            let device = host
                .default_output_device()
                .ok_or_else(|| anyhow!("no output device found"))?;
            let config = device.default_output_config()?;
            (device, config)
        }
    };
    let channels = config.channels() as usize;
    let down = Downsampler::new(config.sample_rate() as f64 / SAMPLE_RATE as f64);
    let stream = match config.sample_format() {
        SampleFormat::F32 => stream::<f32>(&device, config.into(), channels, down, sink),
        SampleFormat::I16 => stream::<i16>(&device, config.into(), channels, down, sink),
        SampleFormat::I32 => stream::<i32>(&device, config.into(), channels, down, sink),
        SampleFormat::U16 => stream::<u16>(&device, config.into(), channels, down, sink),
        other => Err(anyhow!("unsupported sample format {other}")),
    }?;
    stream.play()?;
    Ok(stream)
}

fn stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    mut down: Downsampler,
    mut sink: impl FnMut(&[f32]) + Send + 'static,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut out = Vec::<f32>::new();
    let stream = device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            out.clear();
            for frame in data.chunks_exact(channels) {
                let sum: f32 = frame
                    .iter()
                    .map(|s| <f32 as FromSample<T>>::from_sample_(*s))
                    .sum();
                down.push(sum / channels as f32, &mut out);
            }
            if !out.is_empty() {
                sink(&out);
            }
        },
        |e| log::warn!("audio stream: {e}"),
        None,
    )?;
    Ok(stream)
}

/// Streaming box-filter resampler. Each output sample is the mean of the input span it covers,
/// which is enough anti-aliasing for speech models.
struct Downsampler {
    step: f64,
    filled: f64,
    acc: f64,
}

impl Downsampler {
    fn new(step: f64) -> Self {
        Self {
            step,
            filled: 0.0,
            acc: 0.0,
        }
    }

    fn push(&mut self, x: f32, out: &mut Vec<f32>) {
        let mut remaining = 1.0;
        while self.filled + remaining >= self.step {
            let take = self.step - self.filled;
            self.acc += x as f64 * take;
            out.push((self.acc / self.step) as f32);
            self.acc = 0.0;
            self.filled = 0.0;
            remaining -= take;
        }
        self.acc += x as f64 * remaining;
        self.filled += remaining;
    }
}

pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsample_3_to_1_averages() {
        let mut d = Downsampler::new(3.0);
        let mut out = vec![];
        for x in [3.0, 3.0, 3.0, 0.0, 3.0, 6.0] {
            d.push(x, &mut out);
        }
        assert_eq!(out, vec![3.0, 3.0]);
    }

    #[test]
    fn fractional_ratio_keeps_rate() {
        let mut d = Downsampler::new(44_100.0 / 16_000.0);
        let mut out = vec![];
        for _ in 0..44_100 {
            d.push(1.0, &mut out);
        }
        assert!((out.len() as i64 - 16_000).abs() <= 1);
        assert!(out.iter().all(|s| (s - 1.0).abs() < 1e-4));
    }
}

/// 16 kHz mono 16-bit WAV, the only layout `read_wav` understands.
pub fn write_wav(path: &std::path::Path, samples: &[f32]) -> std::io::Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&(SAMPLE_RATE as u32).to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE as u32 * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    std::fs::write(path, out)
}

/// Reads a file written by `write_wav`.
pub fn read_wav(path: &std::path::Path) -> std::io::Result<Vec<f32>> {
    let bytes = std::fs::read(path)?;
    let data = bytes.get(44..).unwrap_or_default();
    Ok(data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b) as f32 / i16::MAX as f32)
        .collect())
}

#[cfg(test)]
mod wav_tests {
    #[test]
    fn wav_round_trips() {
        let path = std::env::temp_dir().join(format!("verzaell-{}.wav", std::process::id()));
        let samples = vec![0.0, 0.5, -0.5, 1.0, -1.0];
        super::write_wav(&path, &samples).unwrap();
        let back = super::read_wav(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(back.len(), samples.len());
        assert!(samples.iter().zip(&back).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}
