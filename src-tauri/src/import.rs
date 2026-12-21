//! Transcribe an existing audio or video file: decode it, resample to 16 kHz mono and feed the
//! meeting recognizer. The result is an ordinary meeting.

use crate::audio::SAMPLE_RATE;
use crate::{i18n, meeting, AppState};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use std::f64::consts::PI;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;
use symphonia::core::codecs::audio::AudioDecoder;
use symphonia::core::errors::Error as MediaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::FormatReader;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// `meetings.app` of an imported file.
pub const APP: &str = "File";

/// Offered by the file picker. Dropped files are probed by content, whatever their name.
const EXTENSIONS: &[&str] = &[
    "wav", "mp3", "m4a", "aac", "flac", "ogg", "oga", "aiff", "aif", "caf", "mp4", "m4v", "mov",
    "mkv", "mka", "webm",
];

/// Chunks the recognizer may have waiting before decoding pauses. Above 1 so the recognizer is
/// never idle (live snapshots only go to an idle recognizer and would be wasted work here);
/// small so memory stays flat however long the file is.
const MAX_QUEUED: usize = 2;

/// The one running import.
pub struct Job {
    id: String,
    cancel: AtomicBool,
    percent: AtomicU8,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    meeting_id: String,
    /// Share of the file that has been decoded and handed to the recognizer.
    percent: u8,
}

pub fn status(state: &AppState) -> Option<Status> {
    state.import.lock().as_ref().map(|job| Status {
        meeting_id: job.id.clone(),
        percent: job.percent.load(Ordering::Relaxed),
    })
}

/// Creates the meeting and transcribes `path` in the background. Returns the meeting id.
pub fn start(app: &AppHandle, path: &Path) -> Result<String> {
    let state = app.state::<AppState>();
    let mut slot = state.import.lock();
    if slot.is_some() {
        bail!(i18n::import_busy());
    }
    let engine = state.settings.read().stt_engine.clone();
    state.stt.ready(&engine)?;
    // Opened before the row exists: a file Verzäll cannot read leaves nothing behind.
    let decoder = Decoder::open(path)?;
    let id = uuid::Uuid::new_v4().to_string();
    let title = match path.file_stem() {
        Some(stem) => stem.to_string_lossy().into_owned(),
        None => i18n::imported_file().into(),
    };
    state.db.with(|c| {
        c.execute(
            "INSERT INTO meetings (id, title, app, started_at, status) VALUES (?1, ?2, ?3, ?4, 'processing')",
            rusqlite::params![id, title, APP, chrono::Utc::now().timestamp_millis()],
        )
    })?;
    let job = Arc::new(Job {
        id: id.clone(),
        cancel: AtomicBool::new(false),
        percent: AtomicU8::new(0),
    });
    *slot = Some(job.clone());
    drop(slot);
    {
        let app = app.clone();
        std::thread::spawn(move || run(&app, &job, decoder));
    }
    let _ = app.emit("meetings-changed", ());
    let _ = app.emit("import-progress", ());
    let _ = app.emit("import-started", &id);
    Ok(id)
}

fn run(app: &AppHandle, job: &Job, mut decoder: Decoder) {
    let state = app.state::<AppState>();
    let cancelled = || job.cancel.load(Ordering::Relaxed);
    let (mut segmenter, queued, worker) = meeting::feed(app, &job.id, "them");
    let mut fed = 0usize;
    'decode: while let Some(samples) = decoder.next() {
        segmenter.push(samples);
        fed += samples.len();
        let percent = decoder.percent();
        if job.percent.swap(percent, Ordering::Relaxed) != percent {
            let _ = app.emit("import-progress", ());
        }
        // The recognizer is the slow side: decode only as fast as it drains.
        while queued.load(Ordering::Relaxed) >= MAX_QUEUED {
            if cancelled() || worker.is_finished() {
                break 'decode;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if cancelled() {
            break;
        }
    }
    drop(segmenter); // flushes the last utterance and closes the chunk channel
    if cancelled() {
        // The worker is left to drain alone: its inserts fail on the deleted meeting.
        return;
    }
    let _ = worker.join();
    {
        // `cancel` sets its flag under this lock, so from here on the row is ours to finish.
        let mut slot = state.import.lock();
        if cancelled() {
            return;
        }
        *slot = None;
    }
    let _ = state.db.with(|c| {
        c.execute(
            "UPDATE meetings SET ended_at = started_at + ?2 WHERE id = ?1",
            rusqlite::params![job.id, (fed * 1000 / SAMPLE_RATE) as i64],
        )
    });
    let _ = app.emit("import-progress", ());
    meeting::finish(app, &job.id);
}

/// Stops the running import and deletes its meeting: half a file's transcript is of no use.
pub fn cancel(app: &AppHandle) {
    let state = app.state::<AppState>();
    let job = {
        let mut slot = state.import.lock();
        let Some(job) = slot.take() else {
            return;
        };
        job.cancel.store(true, Ordering::Relaxed);
        job
    };
    let _ = state
        .db
        .with(|c| c.execute("DELETE FROM meetings WHERE id = ?1", [&job.id]));
    let _ = app.emit("import-progress", ());
    let _ = app.emit("meetings-changed", ());
}

/// File picker, then `start`. Blocks until the picker closes, so not for the main thread.
pub fn pick(app: &AppHandle) -> Result<()> {
    let mut dialog = app
        .dialog()
        .file()
        .add_filter("Audio and video", EXTENSIONS);
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    if let Some(file) = dialog.blocking_pick_file() {
        start(app, &file.into_path()?)?;
    }
    Ok(())
}

/// Files dropped on the main window. Any page may be showing, so a failure gets its own dialog.
pub fn dropped(app: &AppHandle, paths: Vec<PathBuf>) {
    let app = app.clone();
    // Off the event loop: `start` reads the beginning of the file.
    std::thread::spawn(move || {
        let result = match paths.as_slice() {
            [] => return,
            [path] => start(&app, path),
            _ => Err(anyhow!(i18n::drop_one())),
        };
        if let Err(e) = result {
            app.dialog()
                .message(e.to_string())
                .title("Verzäll could not import the file")
                .kind(MessageDialogKind::Error)
                .show(|_| {});
        }
    });
}

/// File that reports its read position: progress for containers that state no duration.
struct Counted {
    file: File,
    pos: Arc<AtomicU64>,
}

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        self.pos.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = self.file.seek(to)?;
        self.pos.store(pos, Ordering::Relaxed);
        Ok(pos)
    }
}

impl MediaSource for Counted {
    fn is_seekable(&self) -> bool {
        self.file.is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        self.file.byte_len()
    }
}

/// Streams the first decodable audio track of a file as 16 kHz mono, one packet at a time.
struct Decoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    start_ts: i64,
    /// Track length and position reached, in the track's time base.
    duration: Option<u64>,
    ts: u64,
    pos: Arc<AtomicU64>,
    len: u64,
    interleaved: Vec<f32>,
    mono: Vec<f32>,
    resampler: Option<Resampler>,
    out: Vec<f32>,
    /// `out` holds a block that `next` has not handed out yet.
    primed: bool,
    ended: bool,
}

impl Decoder {
    /// Fails with a message for the user when the file holds no audio Verzäll can decode.
    fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| anyhow!(i18n::open_failed(e)))?;
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let pos = Arc::new(AtomicU64::new(0));
        let source = Counted {
            file,
            pos: pos.clone(),
        };
        let stream = MediaSourceStream::new(Box::new(source), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }
        let format = symphonia::default::get_probe()
            .probe(&hint, stream, Default::default(), Default::default())
            .map_err(|_| anyhow!(i18n::unreadable_kind()))?;
        let mut audio_tracks = 0;
        let found = format.tracks().iter().find_map(|track| {
            let params = track.codec_params.as_ref()?.audio()?;
            audio_tracks += 1;
            let decoder = symphonia::default::get_codecs()
                .make_audio_decoder(params, &Default::default())
                .ok()?;
            Some((track, decoder))
        });
        let Some((track, decoder)) = found else {
            if audio_tracks == 0 {
                bail!(i18n::no_audio_track());
            }
            bail!(i18n::undecodable_format());
        };
        let mut this = Self {
            track_id: track.id,
            start_ts: track.start_ts.get(),
            duration: track.duration.map(|d| d.get()).filter(|d| *d > 0),
            format,
            decoder,
            ts: 0,
            pos,
            len,
            interleaved: Vec::new(),
            mono: Vec::new(),
            resampler: None,
            out: Vec::new(),
            primed: true,
            ended: false,
        };
        // Some files only show at the first packet that they cannot be decoded.
        match this.fill() {
            Ok(true) => Ok(this),
            Ok(false) => bail!(i18n::no_audio()),
            Err(e) => bail!(i18n::undecodable(e)),
        }
    }

    /// Next block of 16 kHz mono samples, `None` at the end. A file that breaks off or turns
    /// undecodable midway ends there: what was read before is kept.
    fn next(&mut self) -> Option<&[f32]> {
        if !std::mem::take(&mut self.primed) {
            match self.fill() {
                Ok(true) => {}
                Ok(false) => return None,
                Err(e) => {
                    log::warn!("import stopped early: {e:#}");
                    self.ended = true;
                    return None;
                }
            }
        }
        Some(&self.out)
    }

    /// 0 to 99: the last percent belongs to the recognizer, which is still busy when decoding ends.
    fn percent(&self) -> u8 {
        let done = match self.duration {
            Some(total) => self.ts as f64 / total as f64,
            None => self.pos.load(Ordering::Relaxed) as f64 / self.len.max(1) as f64,
        };
        (done * 100.0).clamp(0.0, 99.0) as u8
    }

    /// Decodes packets into `out` until it holds samples. `false` at the end of the file.
    fn fill(&mut self) -> Result<bool> {
        self.out.clear();
        while !self.ended && self.out.is_empty() {
            let Some(packet) = self.format.next_packet()? else {
                self.ended = true;
                if let Some(mut resampler) = self.resampler.take() {
                    resampler.finish(&mut self.out);
                }
                break;
            };
            if packet.track_id != self.track_id {
                continue;
            }
            self.ts = (packet.pts.get() - self.start_ts).max(0) as u64 + packet.dur.get();
            let (rate, channels) = match self.decoder.decode(&packet) {
                Ok(audio) => {
                    audio.copy_to_vec_interleaved(&mut self.interleaved);
                    (audio.spec().rate(), audio.spec().channels().count())
                }
                // One damaged packet: skip it, as players do.
                Err(MediaError::DecodeError(_) | MediaError::IoError(_)) => continue,
                Err(e) => return Err(e.into()),
            };
            if channels == 0 {
                continue;
            }
            mix_mono(&self.interleaved, channels, &mut self.mono);
            if rate as usize == SAMPLE_RATE {
                self.out.extend_from_slice(&self.mono);
                continue;
            }
            if self.resampler.as_ref().is_none_or(|r| r.rate != rate) {
                self.resampler = Some(Resampler::new(rate)?);
            }
            if let Some(resampler) = &mut self.resampler {
                resampler.push(&self.mono, &mut self.out);
            }
        }
        Ok(!self.out.is_empty())
    }
}

fn mix_mono(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    out.clear();
    out.extend(
        interleaved
            .chunks_exact(channels)
            .map(|frame| frame.iter().sum::<f32>() / channels as f32),
    );
}

/// Sinc zero crossings on each side of the filter centre.
const ZEROS: f64 = 24.0;
/// Kaiser window shape: about 70 dB of stopband.
const BETA: f64 = 6.76;
/// Filter cutoff as a share of the lower Nyquist frequency. With `ZEROS` and `BETA` the
/// transition band is 18 % wide, so it ends right at Nyquist and nothing aliases.
const CUTOFF: f64 = 0.91;

/// Streaming windowed-sinc resampler to 16 kHz. The ratio is an exact fraction, so one filter
/// per output phase is precomputed and the output never drifts against the input.
struct Resampler {
    rate: u32,
    /// 16000 / rate, reduced.
    up: usize,
    down: usize,
    /// Taps per phase.
    width: usize,
    /// `up` phases of `width` taps.
    taps: Vec<f32>,
    /// Input not fully used yet. Starts `width / 2 - 1` samples before the next output instant.
    buf: Vec<f32>,
    phase: usize,
}

impl Resampler {
    fn new(rate: u32) -> Result<Self> {
        // Also bounds the filter table, which grows with the rate.
        if !(1_000..=384_000).contains(&rate) {
            bail!("a sample rate of {rate} Hz is not supported");
        }
        let divisor = gcd(rate as usize, SAMPLE_RATE);
        let (up, down) = (SAMPLE_RATE / divisor, rate as usize / divisor);
        let cutoff = CUTOFF * (up as f64 / down as f64).min(1.0);
        let reach = ZEROS / cutoff;
        let half = reach.ceil() as usize;
        let width = 2 * half;
        let mut taps = Vec::with_capacity(up * width);
        for phase in 0..up {
            let fraction = phase as f64 / up as f64;
            let row: Vec<f64> = (0..width)
                .map(|k| {
                    // Input sample k of the window, relative to the output instant.
                    let d = k as f64 - (half as f64 - 1.0) - fraction;
                    sinc(cutoff * d) * kaiser(d / reach)
                })
                .collect();
            // Unity gain at DC for every phase.
            let sum: f64 = row.iter().sum();
            taps.extend(row.iter().map(|tap| (tap / sum) as f32));
        }
        Ok(Self {
            rate,
            up,
            down,
            width,
            taps,
            buf: vec![0.0; half - 1],
            phase: 0,
        })
    }

    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.buf.extend_from_slice(input);
        let mut start = 0;
        while start + self.width <= self.buf.len() {
            let taps = &self.taps[self.phase * self.width..][..self.width];
            let window = &self.buf[start..start + self.width];
            out.push(window.iter().zip(taps).map(|(x, tap)| x * tap).sum());
            self.phase += self.down;
            start += self.phase / self.up;
            self.phase %= self.up;
        }
        self.buf.drain(..start);
    }

    /// Emits the outputs whose filter still reaches past the end of the input.
    fn finish(&mut self, out: &mut Vec<f32>) {
        self.push(&vec![0.0; self.width / 2], out);
    }
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

/// Kaiser window on [-1, 1], not normalized.
fn kaiser(x: f64) -> f64 {
    if x.abs() >= 1.0 {
        return 0.0;
    }
    // Modified Bessel function I0, by its power series.
    let half = BETA * (1.0 - x * x).sqrt() / 2.0;
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (half / k as f64).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: u32, seconds: f64) -> Vec<f32> {
        (0..(rate as f64 * seconds) as usize)
            .map(|i| (2.0 * PI * hz * i as f64 / rate as f64).sin() as f32 * 0.5)
            .collect()
    }

    fn resample(input: &[f32], rate: u32, block: usize) -> Vec<f32> {
        let mut resampler = Resampler::new(rate).unwrap();
        let mut out = Vec::new();
        for part in input.chunks(block) {
            resampler.push(part, &mut out);
        }
        resampler.finish(&mut out);
        out
    }

    /// Pitch of a tone from its upward zero crossings. Only swings past 0.1 count, so the
    /// near-silent padding that lossy encoders add does not.
    fn pitch(samples: &[f32]) -> f64 {
        let mut crossings = Vec::new();
        let mut below = false;
        for (i, s) in samples.iter().enumerate() {
            if *s < -0.1 {
                below = true;
            } else if *s > 0.1 && below {
                below = false;
                crossings.push(i);
            }
        }
        let span = crossings[crossings.len() - 1] - crossings[0];
        (crossings.len() - 1) as f64 * SAMPLE_RATE as f64 / span as f64
    }

    fn rms(samples: &[f32]) -> f32 {
        crate::audio::rms(samples)
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    fn decode(path: &Path) -> Vec<f32> {
        let mut decoder = Decoder::open(path).unwrap();
        let mut all = Vec::new();
        while let Some(samples) = decoder.next() {
            all.extend_from_slice(samples);
        }
        all
    }

    /// 16 bit PCM WAV.
    fn write_wav(path: &Path, rate: u32, channels: u16, frames: &[Vec<f32>]) {
        let data: Vec<u8> = frames
            .iter()
            .flatten()
            .flat_map(|s| ((s * i16::MAX as f32) as i16).to_le_bytes())
            .collect();
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
        out.extend_from_slice(&(channels * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        std::fs::write(path, out).unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("verzaell-import-{}-{name}", std::process::id()))
    }

    #[test]
    fn resampler_keeps_duration_pitch_and_level() {
        for rate in [8_000, 11_025, 22_050, 32_000, 44_100, 48_000, 96_000] {
            let out = resample(&tone(440.0, rate, 2.0), rate, 1024);
            assert_eq!(out.len(), 2 * SAMPLE_RATE, "{rate}");
            assert!((pitch(&out) - 440.0).abs() < 1.0, "{rate}: {}", pitch(&out));
            // A 0.5 amplitude sine has an RMS of 0.3536.
            let level = rms(&out[1000..out.len() - 1000]);
            assert!((level - 0.3536).abs() < 0.002, "{rate}: {level}");
        }
    }

    #[test]
    fn resampler_removes_what_would_alias() {
        // 10 kHz is above the 8 kHz Nyquist of the output and would fold down to 6 kHz.
        let out = resample(&tone(10_000.0, 48_000, 1.0), 48_000, 4096);
        assert!(rms(&out[1000..15_000]) < 0.001, "{}", rms(&out));
        // 6 kHz is in the passband and stays.
        let out = resample(&tone(6_000.0, 48_000, 1.0), 48_000, 4096);
        assert!((rms(&out[1000..15_000]) - 0.3536).abs() < 0.004);
    }

    #[test]
    fn resampler_output_does_not_depend_on_block_size() {
        let input = tone(300.0, 44_100, 0.5);
        assert_eq!(
            resample(&input, 44_100, 7),
            resample(&input, 44_100, input.len())
        );
    }

    #[test]
    fn mixdown_averages_the_channels() {
        let mut out = Vec::new();
        mix_mono(&[1.0, 0.0, 0.5, -0.5, 0.2, 0.4], 2, &mut out);
        assert_eq!(out, vec![0.5, 0.0, 0.3]);
        mix_mono(&[0.3, 0.6, 0.9], 3, &mut out);
        assert!((out[0] - 0.6).abs() < 1e-6 && out.len() == 1);
    }

    #[test]
    fn decodes_stereo_wav() {
        let path = temp("stereo.wav");
        // The right channel is silent, so the mono mix has half the level.
        let frames: Vec<Vec<f32>> = tone(440.0, 44_100, 2.0)
            .iter()
            .map(|s| vec![*s, 0.0])
            .collect();
        write_wav(&path, 44_100, 2, &frames);
        let out = decode(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(out.len(), 2 * SAMPLE_RATE);
        assert!((pitch(&out) - 440.0).abs() < 1.0);
        assert!((rms(&out[1000..31_000]) - 0.1768).abs() < 0.002);
    }

    #[test]
    fn decodes_wav_that_is_already_16k_mono() {
        let path = temp("mono.wav");
        let frames: Vec<Vec<f32>> = tone(440.0, 16_000, 2.0).iter().map(|s| vec![*s]).collect();
        write_wav(&path, 16_000, 1, &frames);
        let out = decode(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(out.len(), 2 * SAMPLE_RATE);
        assert!((pitch(&out) - 440.0).abs() < 1.0);
    }

    /// One second of a 440 Hz tone per format, made with ffmpeg. The video files carry a
    /// picture track next to the sound.
    #[test]
    fn decodes_compressed_formats() {
        for name in [
            "tone.m4a",
            "tone.aac",
            "tone.mp3",
            "tone.ogg",
            "tone.flac",
            "tone.mp4",
            "tone.mov",
            "tone.mkv",
            "tone.webm",
        ] {
            let out = decode(&fixture(name));
            let seconds = out.len() as f64 / SAMPLE_RATE as f64;
            // Lossy encoders pad the ends by a few milliseconds.
            assert!((seconds - 1.0).abs() < 0.1, "{name}: {seconds} s");
            assert!((pitch(&out) - 440.0).abs() < 1.0, "{name}: {}", pitch(&out));
            assert!(rms(&out) > 0.2, "{name}: {}", rms(&out));
        }
    }

    #[test]
    fn progress_follows_the_position_in_the_file() {
        let mut decoder = Decoder::open(&fixture("tone.m4a")).unwrap();
        let mut last = 0;
        while decoder.next().is_some() {
            assert!(decoder.percent() >= last);
            last = decoder.percent();
        }
        assert_eq!(last, 99);
    }

    #[test]
    fn rejects_files_without_decodable_audio() {
        let path = temp("notes.mp3");
        std::fs::write(&path, "Not the samples you are looking for.\n".repeat(200)).unwrap();
        let text = Decoder::open(&path).err();
        std::fs::remove_file(&path).unwrap();
        assert!(text.is_some(), "text passed for audio");
        let opus = Decoder::open(&fixture("tone.opus")).err().unwrap();
        assert!(opus.to_string().contains("Opus"), "{opus}");
        assert!(Decoder::open(Path::new("/nonexistent/file.wav")).is_err());
    }

    /// Real speech through the real model. Ignored: needs the models and a recording, see
    /// `engine_tests.rs`. VERZAELL_MEDIA is any supported file that says "release" and "Thursday".
    #[test]
    #[ignore]
    fn imported_speech_transcribes() {
        let models = crate::models::Models::new(
            std::env::var("VERZAELL_MODELS")
                .expect("VERZAELL_MODELS")
                .into(),
        );
        let samples = decode(Path::new(
            &std::env::var("VERZAELL_MEDIA").expect("VERZAELL_MEDIA"),
        ));
        let text = crate::stt::Stt::new(models)
            .transcribe("parakeet", &samples, "auto", None)
            .unwrap();
        println!("heard: {text}");
        let lower = text.to_lowercase();
        assert!(lower.contains("release") && lower.contains("thursday"));
    }
}
