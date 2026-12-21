//! Meeting notes: detect a call by watching who holds the microphone, record mic ("me") and
//! system audio ("them"), transcribe utterance by utterance, summarize at the end.

use crate::audio::{self, Capture, Source, SAMPLE_RATE};
use crate::models::VAD_FILE;
use crate::transcript::{self, Dictionary};
use crate::{i18n, platform, rewrite, speakers, AppState};
use anyhow::Result;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use transcribe_rs::vad::{SileroVad, Vad};

const FRAME: usize = 480; // 30 ms, the Silero v4 frame
const END_SILENCE_FRAMES: usize = 20; // 600 ms
const PREROLL: usize = SAMPLE_RATE * 3 / 10;
const MIN_UTTERANCE: usize = SAMPLE_RATE * 4 / 10;
const MAX_UTTERANCE: usize = SAMPLE_RATE * 28;
/// Frames of ongoing speech between live snapshots (1.5 s).
const PARTIAL_EVERY: usize = 50;

/// Mic must be held this long before we call it a meeting, and released this long before we end it.
const DETECT_AFTER: Duration = Duration::from_secs(6);
const END_AFTER: Duration = Duration::from_secs(12);
const POLL: Duration = Duration::from_secs(2);

/// (fragment of bundle id / exe path, label). Browsers cover Meet and other web calls.
const MEETING_APPS: &[(&str, &str)] = &[
    ("us.zoom", "Zoom"),
    ("zoom.exe", "Zoom"),
    ("teams", "Microsoft Teams"),
    ("webex", "Webex"),
    ("slack", "Slack"),
    ("discord", "Discord"),
    ("facetime", "FaceTime"),
    ("whatsapp", "WhatsApp"),
    ("skype", "Skype"),
    ("gotomeeting", "GoTo Meeting"),
    ("chrome", "Browser call"),
    ("webkit.gpu", "Browser call"),
    ("safari", "Browser call"),
    ("firefox", "Browser call"),
    ("msedge", "Browser call"),
    ("edgemac", "Browser call"),
    ("thebrowser", "Browser call"),
    ("brave", "Browser call"),
    ("opera", "Browser call"),
    ("vivaldi", "Browser call"),
];

struct Chunk {
    speaker: &'static str,
    start_ms: i64,
    end_ms: i64,
    samples: Vec<f32>,
    /// Snapshot of an utterance still being spoken: shown live, never stored.
    partial: bool,
}

pub struct Active {
    pub id: String,
    /// Started by the detector: ends by itself when the call app lets go of the mic.
    auto: bool,
    /// Read by the capture sinks: while set, audio is dropped before the segmenters.
    paused: Arc<AtomicBool>,
    captures: Vec<Capture>,
    worker: JoinHandle<()>,
}

impl Active {
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
}

enum Detector {
    Silero(Box<SileroVad>),
    Energy,
}

impl Detector {
    /// Silero when its model is downloaded, else plain loudness.
    fn load(models: &crate::models::Models) -> Self {
        let path = models.path(VAD_FILE);
        match path.is_file().then(|| SileroVad::new(&path, 0.4)) {
            Some(Ok(vad)) => Detector::Silero(Box::new(vad)),
            _ => Detector::Energy,
        }
    }

    fn is_speech(&mut self, frame: &[f32]) -> bool {
        match self {
            Detector::Silero(vad) => vad.is_speech(frame).unwrap_or(false),
            Detector::Energy => audio::rms(frame) > 0.01,
        }
    }
}

/// Cuts one audio stream into utterances at pauses.
pub(crate) struct Segmenter {
    speaker: &'static str,
    detector: Detector,
    pending: Vec<f32>,
    preroll: VecDeque<f32>,
    speech: Vec<f32>,
    in_speech: bool,
    silence: usize,
    consumed: usize,
    speech_start: usize,
    since_partial: usize,
    /// Chunks sent but not yet transcribed, across both streams.
    queued: Arc<AtomicUsize>,
    tx: mpsc::Sender<Chunk>,
}

impl Segmenter {
    fn new(
        speaker: &'static str,
        detector: Detector,
        queued: Arc<AtomicUsize>,
        tx: mpsc::Sender<Chunk>,
    ) -> Self {
        Self {
            speaker,
            detector,
            pending: Vec::new(),
            preroll: VecDeque::new(),
            speech: Vec::new(),
            in_speech: false,
            silence: 0,
            consumed: 0,
            speech_start: 0,
            since_partial: 0,
            queued,
            tx,
        }
    }

    pub(crate) fn push(&mut self, samples: &[f32]) {
        self.pending.extend_from_slice(samples);
        let mut offset = 0;
        while self.pending.len() - offset >= FRAME {
            let frame: [f32; FRAME] = self.pending[offset..offset + FRAME].try_into().unwrap();
            offset += FRAME;
            self.frame(&frame);
        }
        self.pending.drain(..offset);
    }

    fn frame(&mut self, frame: &[f32]) {
        let speech = self.detector.is_speech(frame);
        if self.in_speech {
            self.speech.extend_from_slice(frame);
            self.silence = if speech { 0 } else { self.silence + 1 };
            if self.silence >= END_SILENCE_FRAMES {
                self.in_speech = false;
                self.flush();
            } else if self.speech.len() + FRAME > MAX_UTTERANCE {
                self.flush();
                self.speech_start = self.consumed + FRAME;
            } else {
                self.since_partial += 1;
                // Only when the recognizer is idle: live text must never delay real segments.
                if self.since_partial >= PARTIAL_EVERY && self.queued.load(Ordering::Relaxed) == 0 {
                    self.since_partial = 0;
                    self.send(self.speech.clone(), true);
                }
            }
        } else if speech {
            self.in_speech = true;
            self.silence = 0;
            self.speech_start = self.consumed - self.preroll.len();
            self.speech.extend(self.preroll.drain(..));
            self.speech.extend_from_slice(frame);
        } else {
            self.preroll.extend(frame);
            let extra = self.preroll.len().saturating_sub(PREROLL);
            self.preroll.drain(..extra);
        }
        self.consumed += FRAME;
    }

    /// Paused span of `samples` samples: ends the open utterance and drops buffered audio.
    /// Only the clock keeps running, so later timestamps stay wall clock.
    fn skip(&mut self, samples: usize) {
        self.in_speech = false;
        self.flush();
        self.consumed += self.pending.len() + samples;
        self.pending.clear();
        self.preroll.clear();
    }

    fn flush(&mut self) {
        self.since_partial = 0;
        let samples = std::mem::take(&mut self.speech);
        if samples.len() >= MIN_UTTERANCE {
            self.send(samples, false);
        }
    }

    fn send(&self, samples: Vec<f32>, partial: bool) {
        let ms = |n: usize| (n * 1000 / SAMPLE_RATE) as i64;
        self.queued.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(Chunk {
            speaker: self.speaker,
            start_ms: ms(self.speech_start),
            end_ms: ms(self.speech_start + samples.len()),
            samples,
            partial,
        });
    }
}

impl Drop for Segmenter {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Capture sink for one stream. Paused audio never reaches the segmenter.
fn sink(mut segmenter: Segmenter, paused: Arc<AtomicBool>) -> impl FnMut(&[f32]) + Send + 'static {
    move |samples| {
        if paused.load(Ordering::Relaxed) {
            segmenter.skip(samples.len());
        } else {
            segmenter.push(samples);
        }
    }
}

fn emit_state(app: &AppHandle) {
    let state = app.state::<AppState>();
    let active = state
        .meeting
        .lock()
        .as_ref()
        .map(|m| (m.id.clone(), m.paused()));
    let (id, paused) = active.unzip();
    let _ = app.emit(
        "meeting-state",
        json!({ "activeId": id, "paused": paused.unwrap_or(false) }),
    );
    let _ = app.emit("meetings-changed", ());
    crate::refresh_tray(app);
}

pub fn start(app: &AppHandle, label: &str, auto: bool) -> Result<String> {
    let state = app.state::<AppState>();
    let mut slot = state.meeting.lock();
    if let Some(active) = slot.as_ref() {
        return Ok(active.id.clone());
    }
    let settings = state.settings.read().clone();
    state.stt.ready(&settings.stt_engine)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Local::now();
    let title = format!("{label} {}", now.format(i18n::title_stamp()));
    state.db.with(|c| {
        c.execute(
            "INSERT INTO meetings (id, title, app, started_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![id, title, label, now.timestamp_millis()],
        )
    })?;

    let (tx, rx) = mpsc::channel::<Chunk>();
    let detector = || Detector::load(&state.models);
    let mut captures = Vec::new();
    let queued = Arc::new(AtomicUsize::new(0));
    let paused = Arc::new(AtomicBool::new(false));
    let mic = Segmenter::new("me", detector(), queued.clone(), tx.clone());
    captures.push(Capture::start(
        Source::Mic(settings.mic_device.clone()),
        sink(mic, paused.clone()),
    )?);
    let system = Segmenter::new("them", detector(), queued.clone(), tx);
    match Capture::start(Source::System, sink(system, paused.clone())) {
        Ok(capture) => captures.push(capture),
        // Notes still work from the mic alone, e.g. when system audio capture is not permitted.
        Err(e) => log::warn!("system audio capture unavailable: {e:#}"),
    }

    let worker = {
        let app = app.clone();
        let id = id.clone();
        std::thread::spawn(move || transcribe_loop(&app, &id, &queued, rx))
    };
    *slot = Some(Active {
        id: id.clone(),
        auto,
        paused,
        captures,
        worker,
    });
    drop(slot);
    emit_state(app);
    Ok(id)
}

/// Recognizer for audio that is fed in rather than captured (file import). Push 16 kHz mono into
/// the segmenter, drop it at the end, then join the worker. The counter is the number of chunks
/// not transcribed yet: the feeder's backpressure signal.
pub(crate) fn feed(
    app: &AppHandle,
    meeting_id: &str,
    speaker: &'static str,
) -> (Segmenter, Arc<AtomicUsize>, JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<Chunk>();
    let queued = Arc::new(AtomicUsize::new(0));
    let detector = Detector::load(&app.state::<AppState>().models);
    let segmenter = Segmenter::new(speaker, detector, queued.clone(), tx);
    let worker = {
        let (app, id, queued) = (app.clone(), meeting_id.to_string(), queued.clone());
        std::thread::spawn(move || transcribe_loop(&app, &id, &queued, rx))
    };
    (segmenter, queued, worker)
}

fn transcribe_loop(
    app: &AppHandle,
    meeting_id: &str,
    queued: &AtomicUsize,
    rx: mpsc::Receiver<Chunk>,
) {
    let state = app.state::<AppState>();
    let mut diarizer = speakers::Diarizer::new(&state.models, meeting_id);
    let live = |speaker: &str, speaker_id: Option<i64>, start_ms: i64, text: &str| {
        let _ = app.emit(
            "meeting-partial",
            json!({ "meetingId": meeting_id, "speaker": speaker, "speakerId": speaker_id, "startMs": start_ms, "text": text }),
        );
    };
    for chunk in rx {
        // Reloaded per chunk: words added to the Dictionary mid-meeting count from the next utterance.
        let dictionary = Dictionary::load(&state.db).unwrap_or_else(|e| {
            log::warn!("meeting dictionary: {e:#}");
            Dictionary::default()
        });
        let settings = state.settings.read().clone();
        let result = transcript::transcribe(
            &state.stt,
            &settings.stt_engine,
            &settings.language,
            &chunk.samples,
            &dictionary,
        );
        queued.fetch_sub(1, Ordering::Relaxed);
        let text = match result {
            Ok(transcript) => transcript.text,
            Err(e) => {
                log::error!("meeting transcription: {e:#}");
                continue;
            }
        };
        // Everything that is not the microphone can hold several voices.
        let voices = diarizer.as_mut().filter(|_| chunk.speaker != "me");
        if chunk.partial {
            let speaker_id = voices.and_then(|d| d.guess(&state.db, &chunk.samples));
            live(chunk.speaker, speaker_id, chunk.start_ms, &text);
            continue;
        }
        if text.chars().filter(|c| c.is_alphanumeric()).count() >= 2 {
            let inserted = state.db.with(|c| {
                c.execute(
                    "INSERT INTO meeting_segments (meeting_id, start_ms, end_ms, speaker, text) VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![meeting_id, chunk.start_ms, chunk.end_ms, chunk.speaker, text],
                )?;
                Ok(c.last_insert_rowid())
            });
            if let Ok(segment_id) = inserted {
                if let Some(diarizer) = voices {
                    diarizer.label(&state.db, segment_id, &chunk.samples);
                }
                let _ = app.emit("meeting-segment", meeting_id);
            }
        }
        live(chunk.speaker, None, chunk.start_ms, ""); // the utterance is a stored segment now
    }
}

/// Pauses or resumes the running meeting. The streams stay open, so the call app still sees the
/// mic in use and the detector treats a paused meeting like a running one.
pub fn set_paused(app: &AppHandle, paused: bool) {
    let state = app.state::<AppState>();
    let changed = state
        .meeting
        .lock()
        .as_ref()
        .is_some_and(|m| m.paused.swap(paused, Ordering::Relaxed) != paused);
    if changed {
        emit_state(app);
    }
}

/// Stops recording now. Transcription of queued audio and the summary finish in the background.
pub fn stop(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(active) = state.meeting.lock().take() else {
        return;
    };
    let Active {
        id,
        captures,
        worker,
        ..
    } = active;
    let _ = state.db.with(|c| {
        c.execute(
            "UPDATE meetings SET status = 'processing', ended_at = ?2 WHERE id = ?1",
            rusqlite::params![id, chrono::Utc::now().timestamp_millis()],
        )
    });
    emit_state(app);
    let app = app.clone();
    std::thread::spawn(move || {
        drop(captures); // flushes both segmenters and closes the chunk channel
        let _ = worker.join();
        finish(&app, &id);
    });
}

/// Once every chunk is transcribed: clean up, summarize, mark the meeting done.
pub(crate) fn finish(app: &AppHandle, id: &str) {
    let state = app.state::<AppState>();
    if let Err(e) = remove_echo(&state, id) {
        log::warn!("echo cleanup: {e:#}");
    }
    if state.settings.read().meeting_summary {
        if let Err(e) = summarize(app, id) {
            log::warn!("meeting summary: {e:#}");
        }
    }
    let _ = state
        .db
        .with(|c| c.execute("UPDATE meetings SET status = 'done' WHERE id = ?1", [id]));
    let _ = app.emit("meetings-changed", ());
}

/// Without headphones the mic also hears the other side. Drop "me" segments that repeat an
/// overlapping "them" segment.
fn remove_echo(state: &AppState, meeting_id: &str) -> Result<()> {
    let rows: Vec<(i64, i64, i64, String, String)> = state.db.with(|c| {
        c.prepare("SELECT id, start_ms, end_ms, speaker, text FROM meeting_segments WHERE meeting_id = ?1")?
            .query_map([meeting_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect()
    })?;
    let words = |t: &str| -> std::collections::HashSet<String> {
        t.split_whitespace()
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase()
            })
            .filter(|w| !w.is_empty())
            .collect()
    };
    let them: Vec<_> = rows
        .iter()
        .filter(|r| r.3 == "them")
        .map(|r| (r.1, r.2, words(&r.4)))
        .collect();
    for (id, start, end, speaker, text) in &rows {
        if speaker != "me" {
            continue;
        }
        let mine = words(text);
        let echoed = them.iter().any(|(s, e, theirs)| {
            let overlaps = *start < e + 1500 && *s < end + 1500;
            let shared = mine.intersection(theirs).count();
            overlaps && !mine.is_empty() && shared * 10 >= mine.len() * 6
        });
        if echoed {
            state
                .db
                .with(|c| c.execute("DELETE FROM meeting_segments WHERE id = ?1", [id]))?;
        }
    }
    Ok(())
}

pub fn transcript(state: &AppState, meeting_id: &str) -> Result<String> {
    let lines: Vec<String> = state.db.with(|c| {
        let roster = speakers::roster(c, meeting_id)?;
        c.prepare(
            "SELECT speaker, text, speaker_id FROM meeting_segments WHERE meeting_id = ?1 ORDER BY start_ms",
        )?
        .query_map([meeting_id], |r| {
            let speaker: String = r.get(0)?;
            let text: String = r.get(1)?;
            Ok(format!(
                "{}: {text}",
                speakers::display_name(&roster, &speaker, r.get(2)?)
            ))
        })?
        .collect()
    })?;
    Ok(lines.join("\n"))
}

const SUMMARY_INSTRUCTIONS: &str = "Write meeting notes for the transcript below, in the language of the transcript: a German meeting gets German notes and German section headings. Never translate.\nFirst line: a title of at most 8 words, with no formatting.\nThen a blank line, then markdown with these sections: ## Summary (3 to 6 bullets), ## Decisions, ## Action items (with the owner when stated). Leave out a section that has no content. Use only what the transcript says.";

/// Transcript characters per LLM call: about 4000 tokens, leaving room for instructions and output.
const SUMMARY_WINDOW: usize = 14_000;

pub fn summarize(app: &AppHandle, meeting_id: &str) -> Result<()> {
    let state = app.state::<AppState>();
    let transcript = transcript(&state, meeting_id)?;
    if transcript.split_whitespace().count() < 30 {
        return Ok(());
    }
    let Some(model) = rewrite::selected(&state) else {
        return Ok(());
    };
    // Long meetings: condense each window first, then write the notes from the condensed parts.
    let mut source = transcript;
    while source.len() > SUMMARY_WINDOW {
        let mut parts = Vec::new();
        for window in split_at_lines(&source, SUMMARY_WINDOW) {
            let prompt = format!("Condense this part of a meeting transcript into detailed bullet points, in the language of the transcript. Never translate. Keep names, numbers, decisions and action items.\n\n{window}");
            parts.push(state.llm.generate(&model, &prompt, 700)?);
        }
        source = parts.join("\n");
    }
    let output = state.llm.generate(
        &model,
        &format!("{SUMMARY_INSTRUCTIONS}\n\nTranscript:\n{source}"),
        900,
    )?;
    let (title, body) = output.split_once('\n').unwrap_or((output.as_str(), ""));
    let title = title
        .trim()
        .trim_matches(|c| c == '#' || c == '*' || c == '"')
        .trim();
    state.db.with(|c| {
        c.execute(
            "UPDATE meetings SET summary = ?2 WHERE id = ?1",
            [meeting_id, body.trim()],
        )?;
        if !title.is_empty() && title.len() < 120 {
            // An imported file keeps its file name.
            c.execute(
                "UPDATE meetings SET title = ?2 WHERE id = ?1 AND app != ?3",
                [meeting_id, title, crate::import::APP],
            )?;
        }
        Ok(())
    })?;
    let _ = app.emit("meetings-changed", ());
    Ok(())
}

fn split_at_lines(text: &str, max: usize) -> Vec<String> {
    let mut parts = vec![String::new()];
    for line in text.lines() {
        if parts.last().unwrap().len() + line.len() > max && !parts.last().unwrap().is_empty() {
            parts.push(String::new());
        }
        let last = parts.last_mut().unwrap();
        last.push_str(line);
        last.push('\n');
    }
    parts
}

fn meeting_app(holders: &[platform::MicHolder]) -> Option<&'static str> {
    let me = std::process::id();
    holders
        .iter()
        .filter(|h| h.pid != me && !h.ident.contains("verzaell"))
        .find_map(|h| {
            MEETING_APPS
                .iter()
                .find(|(frag, _)| h.ident.contains(frag))
                .map(|(_, label)| *label)
        })
}

/// Background loop: offers or starts notes when a call app takes the mic, ends them when it lets go.
pub fn run_detector(app: AppHandle) {
    std::thread::spawn(move || {
        let mut held_since: Option<Instant> = None;
        let mut free_since: Option<Instant> = None;
        // One prompt per call: reset when the mic is released.
        let mut handled = false;
        loop {
            std::thread::sleep(POLL);
            let state = app.state::<AppState>();
            let mode = state.settings.read().meeting_mode.clone();
            if mode == "off" {
                held_since = None;
                handled = false;
                continue;
            }
            let label = meeting_app(&platform::mic_holders());
            let auto_active = state.meeting.lock().as_ref().map(|m| m.auto);
            match label {
                Some(label) => {
                    free_since = None;
                    let since = *held_since.get_or_insert_with(Instant::now);
                    if handled || auto_active.is_some() || since.elapsed() < DETECT_AFTER {
                        continue;
                    }
                    handled = true;
                    if mode == "auto" {
                        if let Err(e) = start(&app, label, true) {
                            log::error!("auto-start meeting notes: {e:#}");
                        }
                    } else {
                        let _ = app.emit("meeting-detected", label);
                        let _ = app
                            .notification()
                            .builder()
                            .title(i18n::meeting_detected())
                            .body(i18n::meeting_detected_body(label))
                            .show();
                    }
                }
                None => {
                    held_since = None;
                    handled = false;
                    if auto_active == Some(true)
                        && free_since.get_or_insert_with(Instant::now).elapsed() >= END_AFTER
                    {
                        free_since = None;
                        stop(&app);
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize) -> Vec<f32> {
        (0..n).map(|i| (i as f32 * 0.3).sin() * 0.3).collect()
    }

    #[test]
    fn segmenter_cuts_at_pauses() {
        let (tx, rx) = mpsc::channel();
        let mut seg = Segmenter::new("me", Detector::Energy, Default::default(), tx);
        let second = SAMPLE_RATE;
        seg.push(&vec![0.0; second]);
        seg.push(&tone(second));
        seg.push(&vec![0.0; second]);
        seg.push(&tone(second * 2));
        drop(seg); // flushes the utterance still open
        let chunks: Vec<Chunk> = rx.iter().filter(|c| !c.partial).collect();
        assert_eq!(chunks.len(), 2);
        assert!(
            (chunks[0].start_ms - 700).abs() <= 60,
            "preroll kept: {}",
            chunks[0].start_ms
        );
        assert!(
            (chunks[0].end_ms - 2600).abs() <= 60,
            "{}",
            chunks[0].end_ms
        );
        assert!((chunks[1].end_ms - chunks[1].start_ms - 2300).abs() <= 60);
    }

    #[test]
    fn pause_ends_the_utterance_and_drops_audio() {
        let (tx, rx) = mpsc::channel();
        let paused = Arc::new(AtomicBool::new(false));
        let seg = Segmenter::new("me", Detector::Energy, Default::default(), tx);
        let mut feed = sink(seg, paused.clone());
        let second = SAMPLE_RATE;
        feed(&tone(second * 2));
        paused.store(true, Ordering::Relaxed);
        // Sink calls arrive in device buffers; 0.9 marks audio from the paused span.
        for _ in 0..20 {
            feed(&vec![0.9; second / 10]);
        }
        // The utterance ended at the pause, without waiting for the resume.
        let before: Vec<Chunk> = rx.try_iter().filter(|c| !c.partial).collect();
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].start_ms, 0);
        assert!(
            (before[0].end_ms - 2000).abs() <= 30,
            "{}",
            before[0].end_ms
        );
        paused.store(false, Ordering::Relaxed);
        feed(&tone(second * 2));
        drop(feed); // flushes the utterance still open
        let after: Vec<Chunk> = rx.iter().collect();
        assert!(after.iter().all(|c| !c.samples.contains(&0.9)));
        let after: Vec<&Chunk> = after.iter().filter(|c| !c.partial).collect();
        assert_eq!(after.len(), 1);
        // Wall clock: the two paused seconds show as a jump.
        assert_eq!(after[0].start_ms, 4000);
        assert!((after[0].end_ms - 6000).abs() <= 30, "{}", after[0].end_ms);
    }

    #[test]
    fn pause_in_silence_sends_nothing() {
        let (tx, rx) = mpsc::channel();
        let paused = Arc::new(AtomicBool::new(true));
        let seg = Segmenter::new("them", Detector::Energy, Default::default(), tx);
        let mut feed = sink(seg, paused);
        feed(&tone(SAMPLE_RATE * 3));
        drop(feed);
        assert_eq!(rx.iter().count(), 0);
    }

    #[test]
    fn live_snapshots_wait_for_an_idle_recognizer() {
        let (tx, rx) = mpsc::channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let mut seg = Segmenter::new("me", Detector::Energy, queued.clone(), tx);
        seg.push(&tone(SAMPLE_RATE * 4));
        // Nobody drains the queue, so only the first snapshot goes out.
        assert_eq!(rx.try_iter().filter(|c| c.partial).count(), 1);
        queued.store(0, Ordering::Relaxed);
        seg.push(&tone(SAMPLE_RATE * 2));
        // The snapshot goes out as soon as the recognizer is free, then waits again.
        let next: Vec<Chunk> = rx.try_iter().collect();
        assert_eq!(next.len(), 1);
        assert!(next[0].partial && next[0].start_ms == 0 && next[0].end_ms > 4000);
    }

    #[test]
    fn long_speech_is_split() {
        let (tx, rx) = mpsc::channel();
        let mut seg = Segmenter::new("them", Detector::Energy, Default::default(), tx);
        seg.push(&tone(SAMPLE_RATE * 60));
        drop(seg);
        let chunks: Vec<Chunk> = rx.iter().filter(|c| !c.partial).collect();
        assert_eq!(chunks.len(), 3);
        assert!(chunks.iter().all(|c| c.samples.len() <= MAX_UTTERANCE));
    }

    #[test]
    fn detects_call_apps_but_not_itself() {
        let holder = |pid, ident: &str| platform::MicHolder {
            pid,
            ident: ident.into(),
        };
        assert_eq!(meeting_app(&[holder(1, "us.zoom.xos")]), Some("Zoom"));
        assert_eq!(
            meeting_app(&[holder(1, "com.google.chrome.helper")]),
            Some("Browser call")
        );
        assert_eq!(meeting_app(&[holder(1, "com.apple.voicememos")]), None);
        assert_eq!(
            meeting_app(&[holder(std::process::id(), "us.zoom.xos")]),
            None
        );
    }
}
