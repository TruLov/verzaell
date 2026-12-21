//! Hotkey -> record -> transcribe -> restyle -> paste -> history.

use crate::audio::{self, Capture, Source, SAMPLE_RATE};
use crate::transcript::{self, Dictionary, Transcript};
use crate::{i18n, insert, rewrite, AppState};
use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, Manager};

pub struct Session {
    _capture: Capture,
    samples: Arc<Mutex<Vec<f32>>>,
    app_name: String,
    window_title: String,
    /// Stops the live preview thread.
    done: Arc<AtomicBool>,
}

/// The preview re-reads this much of the end of the recording: the pill only shows the last words.
const PREVIEW_WINDOW: usize = SAMPLE_RATE * 10;
/// New audio needed before the preview runs again.
const PREVIEW_STEP: usize = SAMPLE_RATE * 7 / 10;

fn emit_state(app: &AppHandle, state: &str, message: &str) {
    let _ = app.emit(
        "dictation-state",
        json!({ "state": state, "message": message }),
    );
}

fn fail(app: &AppHandle, error: anyhow::Error) {
    log::error!("{error:#}");
    emit_state(app, "error", &error.to_string());
}

pub fn start(app: &AppHandle) {
    let state = app.state::<AppState>();
    let mut slot = state.dictation.lock();
    if slot.is_some() {
        return;
    }
    let (app_name, window_title) = active_win_pos_rs::get_active_window()
        .map(|w| (w.app_name, w.title))
        .unwrap_or_default();
    let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
    let sink_samples = samples.clone();
    let sink_app = app.clone();
    let mut since_level = 0usize;
    let mic = state.settings.read().mic_device.clone();
    let capture = Capture::start(Source::Mic(mic), move |chunk| {
        sink_samples.lock().extend_from_slice(chunk);
        since_level += chunk.len();
        if since_level >= SAMPLE_RATE / 20 {
            since_level = 0;
            let _ = sink_app.emit_to("overlay", "mic-level", audio::rms(chunk));
        }
    });
    match capture {
        Ok(capture) => {
            let done = Arc::new(AtomicBool::new(false));
            if state.settings.read().live_preview {
                let (app, samples, done) = (app.clone(), samples.clone(), done.clone());
                std::thread::spawn(move || preview_loop(&app, &samples, &done));
            }
            warm_llm(app, &app_name);
            *slot = Some(Session {
                _capture: capture,
                samples,
                app_name,
                window_title,
                done,
            });
            emit_state(app, "recording", "");
        }
        Err(e) => fail(app, anyhow!(i18n::microphone(e))),
    }
}

/// Words so far, for the pill. Runs until `done`.
fn preview_loop(app: &AppHandle, samples: &Mutex<Vec<f32>>, done: &AtomicBool) {
    let state = app.state::<AppState>();
    let dictionary = Dictionary::load(&state.db).unwrap_or_else(|e| {
        log::warn!("live preview dictionary: {e:#}");
        Dictionary::default()
    });
    let mut seen = 0;
    while !done.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(150));
        let window = {
            let all = samples.lock();
            if all.len() < seen + PREVIEW_STEP {
                continue;
            }
            seen = all.len();
            all[all.len().saturating_sub(PREVIEW_WINDOW)..].to_vec()
        };
        let settings = state.settings.read().clone();
        let text = transcript::transcribe(
            &state.stt,
            &settings.stt_engine,
            &settings.language,
            &window,
            &dictionary,
        )
        .map(|t| t.text);
        // A pass that finishes after the key came up must not repaint the pill.
        if done.load(Ordering::Relaxed) {
            break;
        }
        match text {
            Ok(text) => {
                let _ = app.emit_to("overlay", "dictation-preview", text);
            }
            Err(e) => {
                log::warn!("live preview: {e:#}");
                break;
            }
        }
    }
}

/// Cancels the recording, or the transcription and rewrite of the one just finished.
pub fn cancel(app: &AppHandle) {
    let state = app.state::<AppState>();
    match state.dictation.lock().take() {
        Some(session) => session.done.store(true, Ordering::Relaxed),
        None => {
            state.job.fetch_add(1, Ordering::Relaxed);
            state.machine.lock().set_processing(false);
        }
    }
    emit_state(app, "idle", "");
}

/// Claims the processing slot. The returned id goes to `current` and `finish`.
fn begin(state: &AppState) -> u64 {
    state.machine.lock().set_processing(true);
    state.job.fetch_add(1, Ordering::Relaxed) + 1
}

/// False once the user cancelled `job`.
fn current(state: &AppState, job: u64) -> bool {
    state.job.load(Ordering::Relaxed) == job
}

fn finish(app: &AppHandle, job: u64, result: Result<()>) {
    let state = app.state::<AppState>();
    if !current(&state, job) {
        return; // cancelled: the pill is already gone
    }
    state.machine.lock().set_processing(false);
    match result {
        Ok(()) => emit_state(app, "idle", ""),
        Err(e) => fail(app, e),
    }
}

pub fn stop(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(session) = state.dictation.lock().take() else {
        return;
    };
    let Session {
        _capture,
        samples,
        app_name,
        window_title,
        done,
    } = session;
    done.store(true, Ordering::Relaxed);
    drop(_capture); // joins the audio thread: no more samples after this
    let samples = std::mem::take(&mut *samples.lock());
    if samples.len() < SAMPLE_RATE * 3 / 10 {
        emit_state(app, "idle", "");
        return;
    }
    let job = begin(&state);
    let app = app.clone();
    std::thread::spawn(move || {
        let result = process(&app, &samples, &app_name, &window_title, job);
        finish(&app, job, result);
    });
}

fn process(
    app: &AppHandle,
    samples: &[f32],
    app_name: &str,
    window_title: &str,
    job: u64,
) -> Result<()> {
    let state = app.state::<AppState>();
    let settings = state.settings.read().clone();
    emit_state(app, "transcribing", "");

    let dictionary = Dictionary::load(&state.db)?;
    let started = Instant::now();
    let Transcript {
        raw,
        text: replaced,
    } = transcript::transcribe(
        &state.stt,
        &settings.stt_engine,
        &settings.language,
        samples,
        &dictionary,
    )?;
    let stt_ms = started.elapsed().as_millis() as i64;
    if raw.is_empty() || !current(&state, job) {
        return Ok(());
    }

    let style_id = settings.style_for(app_name).to_string();
    let started = Instant::now();
    let restyled = rewrite::restyle(&state, &style_id, &replaced, || {
        emit_state(app, "polishing", "")
    });
    let text = match restyled {
        Ok(text) => text,
        Err(e) => {
            // Never lose a dictation because the rewrite failed.
            log::warn!("restyle failed, pasting unstyled text: {e:#}");
            replaced.clone()
        }
    };
    let llm_ms = if text == replaced {
        0
    } else {
        started.elapsed().as_millis() as i64
    };

    if !current(&state, job) {
        return Ok(());
    }
    insert::paste(&format!("{text} "), insert::clipboard_text())?;

    let num_words = text.split_whitespace().count() as i64;
    let duration_ms = (samples.len() * 1000 / SAMPLE_RATE) as i64;
    let id = uuid::Uuid::new_v4().to_string();
    state.db.with(|c| {
        c.execute(
            "INSERT INTO history (id, ts, raw_text, text, app, window_title, duration_ms, num_words, style_id, engine, language, stt_ms, llm_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            rusqlite::params![
                id,
                chrono::Utc::now().timestamp_millis(),
                raw,
                text,
                app_name,
                window_title,
                duration_ms,
                num_words,
                style_id,
                settings.stt_engine,
                settings.language,
                stt_ms,
                llm_ms,
            ],
        )
    })?;
    if settings.keep_audio_days > 0 {
        let saved = std::fs::create_dir_all(&state.audio_dir)
            .and_then(|()| audio::write_wav(&state.audio_dir.join(format!("{id}.wav")), samples));
        if let Err(e) = saved {
            log::warn!("keeping the recording: {e}");
        }
    }
    purge_audio(&state);
    let _ = app.emit("history-changed", ());
    Ok(())
}

/// Deletes recordings older than the retention setting.
pub fn purge_audio(state: &AppState) {
    let days = state.settings.read().keep_audio_days as u64;
    let Ok(files) = std::fs::read_dir(&state.audio_dir) else {
        return;
    };
    let max_age = Duration::from_secs(days * 86_400);
    for file in files.flatten() {
        let age = file
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok());
        if age.is_some_and(|age| age >= max_age) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Rewrites the current selection in place with the default style ("Clean" when that is Raw).
pub fn polish(app: &AppHandle) {
    let job = begin(&app.state::<AppState>());
    let app = app.clone();
    std::thread::spawn(move || {
        let run = || -> Result<()> {
            let previous = insert::clipboard_text();
            let selection = insert::copy_selection()?;
            if selection.trim().is_empty() {
                bail!(i18n::select_text());
            }
            emit_state(&app, "polishing", "");
            let default = app
                .state::<AppState>()
                .settings
                .read()
                .default_style
                .clone();
            let style = if default == "raw" {
                "clean".to_string()
            } else {
                default
            };
            let text = rewrite::restyle(&app.state::<AppState>(), &style, &selection, || {})?;
            if !current(&app.state::<AppState>(), job) {
                return Ok(());
            }
            insert::paste(&text, previous)
        };
        finish(&app, job, run());
    });
}

/// Loads the LLM while the user still speaks, when the style for `app_name` will need it.
/// First load after app start takes seconds.
fn warm_llm(app: &AppHandle, app_name: &str) {
    let (app, app_name) = (app.clone(), app_name.to_string());
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let style_id = state.settings.read().style_for(&app_name).to_string();
        if rewrite::style_prompt(&state, &style_id).is_empty() {
            return;
        }
        if let Some(source) = rewrite::selected(&state) {
            if let Err(e) = state.llm.warm(&source) {
                log::warn!("loading LLM: {e:#}");
            }
        }
    });
}
