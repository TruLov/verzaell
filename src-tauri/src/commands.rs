//! Everything the UI can call.

use crate::models::ModelStatus;
use crate::settings::Settings;
use crate::transcript::{self, Dictionary};
use crate::{audio, dictation, i18n, meeting, platform, rewrite, AppState};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State};

type Res<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// --- settings ---

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> Settings {
    state.settings.read().clone()
}

#[tauri::command]
pub fn set_settings(app: AppHandle, state: State<AppState>, settings: Settings) -> Res<()> {
    settings.save(&state.db).map_err(err)?;
    state
        .machine
        .lock()
        .set_chords(settings.hotkey.clone(), settings.polish_hotkey.clone());
    {
        use tauri_plugin_autostart::ManagerExt;
        let autostart = app.autolaunch();
        let _ = if settings.launch_at_login {
            autostart.enable()
        } else {
            autostart.disable()
        };
    }
    crate::i18n::set(&settings.ui_language);
    let engine_changed = state.settings.read().stt_engine != settings.stt_engine;
    *state.settings.write() = settings.clone();
    if engine_changed {
        crate::warm_speech(&app);
    }
    crate::refresh_tray(&app);
    dictation::purge_audio(&state);
    // The overlay window follows the colour scheme.
    let _ = tauri::Emitter::emit(&app, "settings-changed", settings);
    Ok(())
}

#[tauri::command]
pub fn list_mics() -> Vec<String> {
    audio::input_devices()
}

#[tauri::command]
pub fn accessibility_granted(prompt: bool) -> bool {
    platform::accessibility_granted(prompt)
}

// --- history ---

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    id: String,
    ts: i64,
    raw_text: String,
    text: String,
    app: String,
    duration_ms: i64,
    num_words: i64,
    style_id: String,
    engine: String,
    /// The recording is still kept, so the Bench can replay it.
    has_audio: bool,
}

#[tauri::command]
pub fn history_list(
    state: State<AppState>,
    query: String,
    limit: i64,
    offset: i64,
) -> Res<Vec<HistoryItem>> {
    let like = format!("%{}%", query.replace('%', "\\%").replace('_', "\\_"));
    state
        .db
        .with(|c| {
            c.prepare(
                "SELECT id, ts, raw_text, text, app, duration_ms, num_words, style_id, engine FROM history
                 WHERE text LIKE ?1 ESCAPE '\\' OR raw_text LIKE ?1 ESCAPE '\\' OR app LIKE ?1 ESCAPE '\\'
                 ORDER BY ts DESC LIMIT ?2 OFFSET ?3",
            )?
            .query_map(params![like, limit, offset], |r| {
                Ok(HistoryItem {
                    id: r.get(0)?,
                    ts: r.get(1)?,
                    raw_text: r.get(2)?,
                    text: r.get(3)?,
                    app: r.get(4)?,
                    duration_ms: r.get(5)?,
                    num_words: r.get(6)?,
                    style_id: r.get(7)?,
                    engine: r.get(8)?,
                    has_audio: false,
                })
            })?
            .collect::<rusqlite::Result<Vec<HistoryItem>>>()
        })
        .map(|mut items| {
            for item in &mut items {
                item.has_audio = audio_path(&state, &item.id).is_file();
            }
            items
        })
        .map_err(err)
}

fn audio_path(state: &AppState, history_id: &str) -> std::path::PathBuf {
    state.audio_dir.join(format!("{history_id}.wav"))
}

#[tauri::command]
pub fn history_delete(state: State<AppState>, id: String) -> Res<()> {
    let _ = std::fs::remove_file(audio_path(&state, &id));
    state
        .db
        .with(|c| c.execute("DELETE FROM history WHERE id = ?1", [id]))
        .map(drop)
        .map_err(err)
}

#[tauri::command]
pub fn history_clear(state: State<AppState>) -> Res<()> {
    let _ = std::fs::remove_dir_all(&state.audio_dir);
    state
        .db
        .with(|c| c.execute("DELETE FROM history", []))
        .map(drop)
        .map_err(err)
}

/// Applies a style to arbitrary text (History "restyle"). Runs the LLM, so it is async.
#[tauri::command]
pub async fn restyle(app: AppHandle, text: String, style_id: String) -> Res<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let out = rewrite::restyle(&app.state::<AppState>(), &style_id, &text, || {
            let _ = tauri::Emitter::emit(
                &app,
                "dictation-state",
                json!({ "state": "polishing", "message": "" }),
            );
        });
        let _ = tauri::Emitter::emit(
            &app,
            "dictation-state",
            json!({ "state": "idle", "message": "" }),
        );
        out
    })
    .await
    .map_err(err)?
    .map_err(err)
}

// --- bench ---

/// Replays a kept recording through one speech engine. `ms` excludes loading the model.
#[tauri::command]
pub async fn bench_transcribe(app: AppHandle, id: String, engine: String) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Value> {
        let state = app.state::<AppState>();
        let samples = audio::read_wav(&audio_path(&state, &id))
            .map_err(|_| anyhow::anyhow!(i18n::recording_gone()))?;
        let started = std::time::Instant::now();
        state.stt.warm(&engine)?;
        let load_ms = started.elapsed().as_millis() as u64;
        let dictionary = Dictionary::load(&state.db)?;
        let started = std::time::Instant::now();
        let language = state.settings.read().language.clone();
        let heard = transcript::transcribe(&state.stt, &engine, &language, &samples, &dictionary)?;
        Ok(json!({
            "ms": started.elapsed().as_millis() as u64,
            "loadMs": load_ms,
            "raw": heard.raw,
            "text": heard.text,
        }))
    })
    .await
    .map_err(err)?
    .map_err(err)
}

/// Loads what a lane needs (a rewrite model or a speech engine), so loading is a phase of its own on the
/// Bench and the run after it is timed alone.
#[tauri::command]
pub async fn bench_load(app: AppHandle, model: String) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<()> {
        let state = app.state::<AppState>();
        match crate::models::spec(&model).map(|m| m.kind) {
            Some(crate::models::Kind::Rewrite { .. }) => {
                let source = rewrite::source(&state, &model)
                    .ok_or_else(|| anyhow::anyhow!(i18n::llm_missing()))?;
                state.llm.warm(&source)
            }
            _ => state.stt.warm(&model),
        }
    })
    .await
    .map_err(err)?
    .map_err(err)
}

/// Rewrites `text` with rewrite model `model` and a prompt that need not be saved as a style, so
/// one can be tuned on the Bench. The growing result goes out as `bench-stream` events tagged with `run`.
#[tauri::command]
pub async fn bench_rewrite(
    app: AppHandle,
    run: String,
    model: String,
    text: String,
    prompt: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Value> {
        let state = app.state::<AppState>();
        let started = std::time::Instant::now();
        let mut first_ms = None;
        let mut sent = started;
        let out = rewrite::rewrite(&state, &model, &prompt, &text, &mut |so_far| {
            first_ms.get_or_insert(started.elapsed().as_millis() as u64);
            // The webview repaints per event: more than ~20 a second only costs time.
            if sent.elapsed().as_millis() >= 50 {
                sent = std::time::Instant::now();
                let _ = tauri::Emitter::emit(
                    &app,
                    "bench-stream",
                    json!({ "run": run, "text": so_far }),
                );
            }
        })?;
        Ok(json!({
            "ms": started.elapsed().as_millis() as u64,
            "firstMs": first_ms.unwrap_or(0),
            "text": out,
        }))
    })
    .await
    .map_err(err)?
    .map_err(err)
}

// --- redo ---

/// What a redo writes back. Id, time, app, duration and recording stay as they are.
struct Redone<'a> {
    raw_text: &'a str,
    text: &'a str,
    engine: &'a str,
    language: &'a str,
    style_id: &'a str,
    stt_ms: i64,
    llm_ms: i64,
}

fn replace_history(db: &crate::db::Db, id: &str, redone: &Redone) -> anyhow::Result<()> {
    let updated = db.with(|c| {
        c.execute(
            "UPDATE history SET raw_text = ?2, text = ?3, engine = ?4, language = ?5, style_id = ?6,
                 num_words = ?7, stt_ms = ?8, llm_ms = ?9 WHERE id = ?1",
            params![
                id,
                redone.raw_text,
                redone.text,
                redone.engine,
                redone.language,
                redone.style_id,
                redone.text.split_whitespace().count() as i64,
                redone.stt_ms,
                redone.llm_ms,
            ],
        )
    })?;
    if updated == 0 {
        anyhow::bail!(i18n::dictation_gone());
    }
    Ok(())
}

fn redo(app: &AppHandle, id: &str, engine: Option<&str>, style_id: &str) -> anyhow::Result<()> {
    let state = app.state::<AppState>();
    let stored: Option<(String, String, String, i64)> = state.db.with(|c| {
        use rusqlite::OptionalExtension;
        c.query_row(
            "SELECT raw_text, engine, language, stt_ms FROM history WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
    })?;
    let Some((mut raw, mut used_engine, mut language, mut stt_ms)) = stored else {
        anyhow::bail!(i18n::dictation_gone());
    };
    let dictionary = Dictionary::load(&state.db)?;
    if let Some(engine) = engine {
        let samples = audio::read_wav(&audio_path(&state, id))
            .map_err(|_| anyhow::anyhow!(i18n::recording_gone()))?;
        // Loading the model is not recognition time, same as in the Bench.
        state.stt.warm(engine)?;
        language = state.settings.read().language.clone();
        let started = std::time::Instant::now();
        raw = transcript::transcribe(&state.stt, engine, &language, &samples, &dictionary)?.raw;
        stt_ms = started.elapsed().as_millis() as i64;
        if raw.is_empty() {
            anyhow::bail!(i18n::no_speech());
        }
        used_engine = engine.to_string();
    }
    let replaced = dictionary.apply(&raw);
    let started = std::time::Instant::now();
    let text = rewrite::restyle(&state, style_id, &replaced, || {
        let _ = tauri::Emitter::emit(
            app,
            "dictation-state",
            json!({ "state": "polishing", "message": "" }),
        );
    })?;
    let llm_ms = if text == replaced {
        0
    } else {
        started.elapsed().as_millis() as i64
    };
    replace_history(
        &state.db,
        id,
        &Redone {
            raw_text: &raw,
            text: &text,
            engine: &used_engine,
            language: &language,
            style_id,
            stt_ms,
            llm_ms,
        },
    )
}

/// Redoes a past dictation and replaces its History row. `engine`: replay the kept recording
/// through it. None: keep the transcript, apply only dictionary and style again.
#[tauri::command]
pub async fn history_redo(
    app: AppHandle,
    id: String,
    engine: Option<String>,
    style_id: String,
) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let result = redo(&app, &id, engine.as_deref(), &style_id);
        // restyle shows the pill.
        let _ = tauri::Emitter::emit(
            &app,
            "dictation-state",
            json!({ "state": "idle", "message": "" }),
        );
        if result.is_ok() {
            let _ = tauri::Emitter::emit(&app, "history-changed", ());
        }
        // Next dictation must not wait for a model load: put the usual engine back.
        let usual = app.state::<AppState>().settings.read().stt_engine.clone();
        if engine.is_some_and(|e| e != usual) {
            std::thread::spawn(move || {
                let state = app.state::<AppState>();
                let _ = state.stt.warm(&usual);
            });
        }
        result
    })
    .await
    .map_err(err)?
    .map_err(err)
}

// --- dictionary ---

#[derive(Serialize, Deserialize)]
pub struct DictionaryEntry {
    id: Option<i64>,
    phrase: String,
    replacement: Option<String>,
}

#[tauri::command]
pub fn dictionary_list(state: State<AppState>) -> Res<Vec<DictionaryEntry>> {
    state
        .db
        .with(|c| {
            c.prepare(
                "SELECT id, phrase, replacement FROM dictionary ORDER BY phrase COLLATE NOCASE",
            )?
            .query_map([], |r| {
                Ok(DictionaryEntry {
                    id: r.get(0)?,
                    phrase: r.get(1)?,
                    replacement: r.get(2)?,
                })
            })?
            .collect()
        })
        .map_err(err)
}

#[tauri::command]
pub fn dictionary_save(state: State<AppState>, entry: DictionaryEntry) -> Res<()> {
    let phrase = entry.phrase.trim().to_string();
    if phrase.is_empty() {
        return Err(i18n::phrase_empty().into());
    }
    let replacement = entry
        .replacement
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty());
    state
        .db
        .with(|c| match entry.id {
            Some(id) => c.execute(
                "UPDATE dictionary SET phrase = ?2, replacement = ?3 WHERE id = ?1",
                params![id, phrase, replacement],
            ),
            None => c.execute(
                "INSERT INTO dictionary (phrase, replacement) VALUES (?1, ?2)
                 ON CONFLICT(phrase) DO UPDATE SET replacement = excluded.replacement",
                params![phrase, replacement],
            ),
        })
        .map(drop)
        .map_err(err)
}

#[tauri::command]
pub fn dictionary_delete(state: State<AppState>, id: i64) -> Res<()> {
    state
        .db
        .with(|c| c.execute("DELETE FROM dictionary WHERE id = ?1", [id]))
        .map(drop)
        .map_err(err)
}

// --- styles ---

#[derive(Serialize, Deserialize)]
pub struct Style {
    id: String,
    name: String,
    prompt: String,
    builtin: bool,
}

#[tauri::command]
pub fn styles_list(state: State<AppState>) -> Res<Vec<Style>> {
    state
        .db
        .with(|c| {
            c.prepare("SELECT id, name, prompt, builtin FROM styles ORDER BY sort, name")?
                .query_map([], |r| {
                    Ok(Style {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        prompt: r.get(2)?,
                        builtin: r.get(3)?,
                    })
                })?
                .collect()
        })
        .map_err(err)
}

/// Creates (empty id) or updates a style. "Raw" stays empty: it means no rewrite.
#[tauri::command]
pub fn style_save(state: State<AppState>, style: Style) -> Res<String> {
    if style.name.trim().is_empty() {
        return Err(i18n::name_empty().into());
    }
    if style.id == "raw" {
        return Err(i18n::raw_fixed().into());
    }
    let id = if style.id.is_empty() {
        uuid::Uuid::new_v4().to_string()
    } else {
        style.id
    };
    state
        .db
        .with(|c| {
            c.execute(
                "INSERT INTO styles (id, name, prompt) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, prompt = excluded.prompt",
                params![id, style.name.trim(), style.prompt.trim()],
            )
        })
        .map_err(err)?;
    Ok(id)
}

#[tauri::command]
pub fn style_delete(state: State<AppState>, id: String) -> Res<()> {
    let deleted = state
        .db
        .with(|c| c.execute("DELETE FROM styles WHERE id = ?1 AND builtin = 0", [&id]))
        .map_err(err)?;
    if deleted == 0 {
        return Err(i18n::builtin_fixed().into());
    }
    let mut settings = state.settings.read().clone();
    if settings.default_style == id {
        settings.default_style = "raw".into();
    }
    settings.app_styles.retain(|_, style| *style != id);
    settings.save(&state.db).map_err(err)?;
    *state.settings.write() = settings;
    Ok(())
}

// --- models ---

#[tauri::command]
pub fn models_list(state: State<AppState>) -> Vec<ModelStatus> {
    state.models.list()
}

#[tauri::command]
pub async fn model_download(app: AppHandle, id: String) -> Res<()> {
    let state = app.state::<AppState>();
    state.models.download(app.clone(), &id).await.map_err(err)
}

// --- meetings ---

#[tauri::command]
pub fn meetings_list(state: State<AppState>) -> Res<Value> {
    let active = state
        .meeting
        .lock()
        .as_ref()
        .map(|m| (m.id.clone(), m.paused()));
    let (active, paused) = active.unzip();
    let meetings: Vec<Value> = state
        .db
        .with(|c| {
            c.prepare(
                "SELECT m.id, m.title, m.app, m.started_at, m.ended_at, m.status,
                        (SELECT COUNT(*) FROM meeting_segments s WHERE s.meeting_id = m.id)
                 FROM meetings m ORDER BY m.started_at DESC",
            )?
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "app": r.get::<_, String>(2)?,
                    "startedAt": r.get::<_, i64>(3)?,
                    "endedAt": r.get::<_, Option<i64>>(4)?,
                    "status": r.get::<_, String>(5)?,
                    "segments": r.get::<_, i64>(6)?,
                }))
            })?
            .collect()
        })
        .map_err(err)?;
    Ok(json!({
        "activeId": active,
        "paused": paused.unwrap_or(false),
        "meetings": meetings,
    }))
}

#[tauri::command]
pub fn meeting_get(state: State<AppState>, id: String) -> Res<Value> {
    state
        .db
        .with(|c| {
            let mut meeting = c.query_row(
                "SELECT id, title, app, started_at, ended_at, status, summary FROM meetings WHERE id = ?1",
                [&id],
                |r| {
                    Ok(json!({
                        "id": r.get::<_, String>(0)?,
                        "title": r.get::<_, String>(1)?,
                        "app": r.get::<_, String>(2)?,
                        "startedAt": r.get::<_, i64>(3)?,
                        "endedAt": r.get::<_, Option<i64>>(4)?,
                        "status": r.get::<_, String>(5)?,
                        "summary": r.get::<_, String>(6)?,
                    }))
                },
            )?;
            let segments: Vec<Value> = c
                .prepare("SELECT id, start_ms, speaker, text FROM meeting_segments WHERE meeting_id = ?1 ORDER BY start_ms")?
                .query_map([&id], |r| {
                    Ok(json!({
                        "id": r.get::<_, i64>(0)?,
                        "startMs": r.get::<_, i64>(1)?,
                        "speaker": r.get::<_, String>(2)?,
                        "text": r.get::<_, String>(3)?,
                    }))
                })?
                .collect::<rusqlite::Result<_>>()?;
            meeting["segments"] = json!(segments);
            crate::speakers::annotate(c, &id, &mut meeting, state.models.installed("speaker"))?;
            Ok(meeting)
        })
        .map_err(err)
}

#[tauri::command]
pub fn meeting_start(app: AppHandle, label: Option<String>) -> Res<String> {
    // A call the user accepted from the prompt ends by itself, like an auto-started one.
    let detected = label.is_some();
    meeting::start(&app, label.as_deref().unwrap_or("Meeting"), detected).map_err(err)
}

#[tauri::command]
pub fn meeting_stop(app: AppHandle) {
    meeting::stop(&app);
}

#[tauri::command]
pub fn meeting_pause(app: AppHandle, paused: bool) {
    meeting::set_paused(&app, paused);
}

#[tauri::command]
pub fn meeting_rename(state: State<AppState>, id: String, title: String) -> Res<()> {
    state
        .db
        .with(|c| c.execute("UPDATE meetings SET title = ?2 WHERE id = ?1", [id, title]))
        .map(drop)
        .map_err(err)
}

/// Corrects the text of one transcript segment.
#[tauri::command]
pub fn segment_update(app: AppHandle, state: State<AppState>, id: i64, text: String) -> Res<()> {
    state
        .db
        .with(|c| {
            c.execute(
                "UPDATE meeting_segments SET text = ?2 WHERE id = ?1",
                params![id, text],
            )
        })
        .map_err(err)?;
    let _ = tauri::Emitter::emit(&app, "meetings-changed", ());
    Ok(())
}

#[tauri::command]
pub fn meeting_delete(state: State<AppState>, id: String) -> Res<()> {
    if state.meeting.lock().as_ref().is_some_and(|m| m.id == id) {
        return Err(i18n::stop_first().into());
    }
    state
        .db
        .with(|c| c.execute("DELETE FROM meetings WHERE id = ?1", [id]))
        .map(drop)
        .map_err(err)
}

#[tauri::command]
pub async fn meeting_summarize(app: AppHandle, id: String) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if rewrite::selected(&state).is_none() {
            anyhow::bail!(i18n::llm_missing());
        }
        meeting::summarize(&app, &id)
    })
    .await
    .map_err(err)?
    .map_err(err)
}

// --- import ---

/// Opens the file picker and starts transcribing the chosen file. The new meeting is announced
/// by the "import-started" event, the same way as for a dropped file.
#[tauri::command]
pub async fn import_pick(app: AppHandle) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || crate::import::pick(&app))
        .await
        .map_err(err)?
        .map_err(err)
}

#[tauri::command]
pub fn import_cancel(app: AppHandle) {
    crate::import::cancel(&app);
}

#[tauri::command]
pub fn import_status(state: State<AppState>) -> Option<crate::import::Status> {
    crate::import::status(&state)
}

// --- insights ---

#[tauri::command]
pub fn insights(state: State<AppState>, days: i64) -> Res<Value> {
    let typing_wpm = state.settings.read().typing_wpm.max(1) as f64;
    // days = 0 means all time.
    let since = if days > 0 {
        chrono::Utc::now().timestamp_millis() - days * 86_400_000
    } else {
        0
    };
    const DAY: &str = "date(ts / 1000, 'unixepoch', 'localtime')";
    state
        .db
        .with(|c| {
            let (count, words, duration_ms, stt_ms): (i64, i64, i64, f64) = c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(num_words), 0), COALESCE(SUM(duration_ms), 0), COALESCE(AVG(stt_ms), 0)
                 FROM history WHERE ts >= ?1",
                [since],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            let words_today: i64 = c.query_row(
                &format!("SELECT COALESCE(SUM(num_words), 0) FROM history WHERE {DAY} = date('now', 'localtime')"),
                [],
                |r| r.get(0),
            )?;
            let rows = |sql: &str, key: &str| -> rusqlite::Result<Vec<Value>> {
                c.prepare(sql)?
                    .query_map([since], |r| {
                        Ok(json!({ key: r.get::<_, String>(0)?, "words": r.get::<_, i64>(1)?, "count": r.get::<_, i64>(2)? }))
                    })?
                    .collect()
            };
            let per_day = rows(
                &format!("SELECT {DAY}, SUM(num_words), COUNT(*) FROM history WHERE ts >= ?1 GROUP BY 1 ORDER BY 1"),
                "day",
            )?;
            let apps = rows(
                "SELECT CASE WHEN app = '' THEN 'Unknown' ELSE app END, SUM(num_words), COUNT(*) FROM history
                 WHERE ts >= ?1 GROUP BY 1 ORDER BY 2 DESC LIMIT 8",
                "app",
            )?;
            let hours = rows(
                "SELECT strftime('%H', ts / 1000, 'unixepoch', 'localtime'), SUM(num_words), COUNT(*) FROM history
                 WHERE ts >= ?1 GROUP BY 1 ORDER BY 1",
                "hour",
            )?;
            let styles = rows(
                "SELECT COALESCE(s.name, h.style_id), SUM(h.num_words), COUNT(*) FROM history h
                 LEFT JOIN styles s ON s.id = h.style_id WHERE h.ts >= ?1 GROUP BY 1 ORDER BY 3 DESC",
                "style",
            )?;
            // Streaks always look at the whole history.
            let days_active: Vec<String> = c
                .prepare(&format!("SELECT DISTINCT {DAY} FROM history ORDER BY 1"))?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let (streak, longest) = streaks(&days_active, chrono::Local::now().date_naive());
            let (meetings, meeting_ms): (i64, i64) = c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(ended_at - started_at), 0) FROM meetings
                 WHERE ended_at IS NOT NULL AND started_at >= ?1",
                [since],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let first_ts: Option<i64> = c.query_row("SELECT MIN(ts) FROM history", [], |r| r.get(0))?;
            let minutes = duration_ms as f64 / 60_000.0;
            Ok(json!({
                "firstTs": first_ts,
                "dictations": count,
                "words": words,
                "wordsToday": words_today,
                "speakingMinutes": minutes,
                "wpm": if minutes > 0.0 { words as f64 / minutes } else { 0.0 },
                "minutesSaved": (words as f64 / typing_wpm - minutes).max(0.0),
                "avgLatencyMs": stt_ms,
                "streak": streak,
                "longestStreak": longest,
                "meetings": meetings,
                "meetingMinutes": meeting_ms as f64 / 60_000.0,
                "perDay": per_day,
                "apps": apps,
                "hours": hours,
                "styles": styles,
            }))
        })
        .map_err(err)
}

/// (current, longest) runs of consecutive days. `days` sorted ascending, ISO dates.
/// The current streak survives until a full day is missed.
fn streaks(days: &[String], today: chrono::NaiveDate) -> (i64, i64) {
    let dates: Vec<chrono::NaiveDate> = days.iter().filter_map(|d| d.parse().ok()).collect();
    let (mut longest, mut run) = (0i64, 0i64);
    let mut prev: Option<chrono::NaiveDate> = None;
    for date in &dates {
        run = if prev.and_then(|p| p.succ_opt()) == Some(*date) {
            run + 1
        } else {
            1
        };
        longest = longest.max(run);
        prev = Some(*date);
    }
    let current = match prev {
        Some(last) if (today - last).num_days() <= 1 => run,
        _ => 0,
    };
    (current, longest)
}

#[cfg(test)]
mod tests {
    use super::{replace_history, streaks, Redone};

    #[test]
    fn redo_replaces_result_and_keeps_the_rest() {
        let db = crate::db::Db::open(std::path::Path::new(":memory:")).unwrap();
        db.with(|c| {
            c.execute_batch(
                "INSERT INTO history (id, ts, raw_text, text, app, duration_ms, num_words, style_id, engine, language, stt_ms, llm_ms)
                 VALUES ('a', 42, 'um hello', 'um hello', 'Notes', 1500, 2, 'raw', 'parakeet', 'auto', 80, 0),
                        ('b', 43, 'other', 'other', 'Notes', 900, 1, 'raw', 'parakeet', 'auto', 70, 0);",
            )
        })
        .unwrap();
        let redone = Redone {
            raw_text: "hello there world",
            text: "Hello there, world.",
            engine: "whisper",
            language: "en",
            style_id: "clean",
            stt_ms: 300,
            llm_ms: 900,
        };
        replace_history(&db, "a", &redone).unwrap();
        type Row = (i64, String, String, String, i64, i64, String, String, i64);
        let row = |id: &str| -> Row {
            db.with(|c| {
                c.query_row(
                    "SELECT ts, raw_text, text, app, duration_ms, num_words, style_id, engine, stt_ms + llm_ms
                     FROM history WHERE id = ?1",
                    [id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                            r.get(8)?,
                        ))
                    },
                )
            })
            .unwrap()
        };
        let text = |s: &str| s.to_string();
        assert_eq!(
            row("a"),
            (
                42,
                text("hello there world"),
                text("Hello there, world."),
                text("Notes"),
                1500,
                3,
                text("clean"),
                text("whisper"),
                1200
            )
        );
        assert_eq!(row("b").2, "other"); // other rows untouched
        assert!(replace_history(&db, "gone", &redone).is_err());
    }

    #[test]
    fn streak_counts_consecutive_days() {
        let days: Vec<String> = [
            "2026-12-01",
            "2026-12-02",
            "2026-12-03",
            "2026-12-10",
            "2026-12-17",
            "2026-12-18",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let day = |s: &str| s.parse().unwrap();
        assert_eq!(streaks(&days, day("2026-12-18")), (2, 3));
        assert_eq!(streaks(&days, day("2026-12-19")), (2, 3)); // today not dictated yet
        assert_eq!(streaks(&days, day("2026-12-20")), (0, 3));
        assert_eq!(streaks(&[], day("2026-12-20")), (0, 0));
    }
}
