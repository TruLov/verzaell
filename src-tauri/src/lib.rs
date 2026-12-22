mod audio;
mod commands;
mod db;
mod dictation;
mod hotkey;
mod i18n;
mod import;
mod insert;
mod llm;
mod meeting;
mod models;
mod platform;
mod rewrite;
mod settings;
mod speakers;
mod stt;
#[cfg(target_os = "macos")]
mod stt_coreml;
mod transcript;

#[cfg(test)]
mod engine_tests;

use parking_lot::{Mutex, RwLock};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, WindowEvent};

pub struct AppState {
    pub db: db::Db,
    pub settings: RwLock<settings::Settings>,
    pub models: models::Models,
    pub stt: stt::Stt,
    pub llm: llm::Llm,
    pub dictation: Mutex<Option<dictation::Session>>,
    pub meeting: Mutex<Option<meeting::Active>>,
    /// The file being transcribed. One at a time.
    pub import: Mutex<Option<Arc<import::Job>>>,
    pub machine: Arc<Mutex<hotkey::Machine>>,
    /// Bumped to abandon the dictation that is being transcribed or rewritten.
    pub job: std::sync::atomic::AtomicU64,
    /// Kept dictation recordings, `<history id>.wav`.
    pub audio_dir: std::path::PathBuf,
    tray_items: Mutex<TrayItems>,
}

struct TrayItems {
    open: MenuItem<tauri::Wry>,
    meeting: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Loads the chosen speech engine in the background, so the first dictation does not wait for it.
/// CoreML needs ~15 s for its first load on a machine.
pub fn warm_speech(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let engine = state.settings.read().stt_engine.clone();
        if state.stt.ready(&engine).is_ok() {
            if let Err(e) = state.stt.warm(&engine) {
                log::warn!("loading {engine}: {e:#}");
            }
        }
    });
}

/// Keeps the tray menu in sync with the recorder and the app language.
pub fn refresh_tray(app: &AppHandle) {
    let state = app.state::<AppState>();
    let paused = state.meeting.lock().as_ref().map(|m| m.paused());
    let items = state.tray_items.lock();
    let _ = items.open.set_text(i18n::open_app());
    let _ = items.meeting.set_text(i18n::meeting_item(paused));
    let _ = items.quit.set_text(i18n::quit_app());
}

fn run_command(app: &AppHandle, cmd: hotkey::Cmd) {
    match cmd {
        hotkey::Cmd::Start => dictation::start(app),
        hotkey::Cmd::Stop => dictation::stop(app),
        hotkey::Cmd::Cancel => dictation::cancel(app),
        hotkey::Cmd::Polish => dictation::polish(app),
    }
}

fn start_hotkeys(app: &AppHandle, machine: Arc<Mutex<hotkey::Machine>>) {
    // Commands leave the OS input thread at once: starting audio there would stall typing.
    let (tx, rx) = std::sync::mpsc::channel::<hotkey::Cmd>();
    {
        let app = app.clone();
        std::thread::spawn(move || {
            for cmd in rx {
                run_command(&app, cmd);
            }
        });
    }
    {
        let (machine, tx) = (machine.clone(), tx.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(50));
            if let Some(cmd) = machine.lock().tick(Instant::now()) {
                let _ = tx.send(cmd);
            }
        });
    }
    platform::start_key_listener(Arc::new(move |code, down| {
        let (cmd, swallow) = machine.lock().on_key(code, down, Instant::now());
        if let Some(cmd) = cmd {
            let _ = tx.send(cmd);
        }
        swallow
    }));
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&data_dir)?;
    let db = db::Db::open(&data_dir.join("verzaell.db"))?;
    let settings = settings::Settings::load(&db);
    i18n::set(&settings.ui_language);
    let machine = Arc::new(Mutex::new(hotkey::Machine::new(
        settings.hotkey.clone(),
        settings.polish_hotkey.clone(),
    )));

    let item = |id, text| MenuItem::with_id(app, id, text, true, None::<&str>);
    let tray_items = TrayItems {
        open: item("open", i18n::open_app())?,
        meeting: item("meeting", i18n::meeting_item(None))?,
        quit: item("quit", i18n::quit_app())?,
    };
    let menu = Menu::with_items(
        app,
        &[&tray_items.open, &tray_items.meeting, &tray_items.quit],
    )?;
    // macOS: template image, menu bar tints it like every other item. Source: icons/tray.svg.
    #[cfg(target_os = "macos")]
    let tray = TrayIconBuilder::new().icon_templated(tauri::image::Image::from_bytes(
        include_bytes!("../icons/tray.png"),
    )?);
    #[cfg(not(target_os = "macos"))]
    let tray =
        TrayIconBuilder::new().icon(app.default_window_icon().cloned().expect("bundle icon"));
    tray.tooltip("Verzäll")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "meeting" => {
                if app.state::<AppState>().meeting.lock().is_some() {
                    meeting::stop(app);
                } else if let Err(e) = meeting::start(app, "Meeting", false) {
                    log::error!("{e:#}");
                    show_main(app);
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    app.manage(AppState {
        db,
        settings: RwLock::new(settings),
        models: models::Models::new(data_dir.join("models")),
        stt: stt::Stt::new(models::Models::new(data_dir.join("models"))),
        llm: Default::default(),
        dictation: Mutex::new(None),
        meeting: Mutex::new(None),
        import: Mutex::new(None),
        machine: machine.clone(),
        job: Default::default(),
        audio_dir: data_dir.join("audio"),
        tray_items: Mutex::new(tray_items),
    });

    // Windows open only now: on Windows the page calls commands while setup is still building the
    // tray, before AppState is managed, and React never renders.
    for config in &app.config().app.windows {
        open_window(app.handle(), config, true)?;
    }

    dictation::purge_audio(&app.state::<AppState>());
    start_hotkeys(app.handle(), machine);
    meeting::run_detector(app.handle().clone());
    warm_speech(app.handle());
    Ok(())
}

fn open_window(
    app: &AppHandle,
    config: &tauri::utils::config::WindowConfig,
    visible: bool,
) -> tauri::Result<()> {
    let window = tauri::WebviewWindowBuilder::from_config(app, config)?
        .visible(visible)
        .build()?;
    if config.label == "overlay" {
        position_overlay(&window);
        let _ = window.set_ignore_cursor_events(true);
    }
    #[cfg(target_os = "windows")]
    reopen_on_webview_exit(&window, config.clone())?;
    Ok(())
}

/// Windows ends WebView2 under a running app, e.g. to update it. The window then stays blank for
/// good, and Tauri does not report it: replace the window.
#[cfg(target_os = "windows")]
fn reopen_on_webview_exit(
    window: &tauri::WebviewWindow,
    config: tauri::utils::config::WindowConfig,
) -> tauri::Result<()> {
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, ProcessFailedEventHandler};

    let app = window.app_handle().clone();
    let mut reopening = false;
    window.with_webview(move |webview| {
        let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            if let Some(args) = args {
                // SAFETY: `kind` outlives the call.
                unsafe { args.ProcessFailedKind(&mut kind)? };
            }
            // WebView2 restarts its other processes by itself.
            let fatal = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED;
            if fatal && !reopening {
                reopening = true;
                log::warn!("WebView2 of {} ended ({}), reopening", config.label, kind.0);
                let (app, config) = (app.clone(), config.clone());
                std::thread::spawn(move || reopen_window(&app, &config));
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: called on the webview's thread with valid COM objects.
        let added = unsafe {
            webview
                .controller()
                .CoreWebView2()
                .and_then(|core| core.add_ProcessFailed(&handler, &mut token))
        };
        if let Err(e) = added {
            log::error!("watching WebView2: {e}");
        }
    })
}

#[cfg(target_os = "windows")]
fn reopen_window(app: &AppHandle, config: &tauri::utils::config::WindowConfig) {
    let mut visible = true;
    if let Some(window) = app.get_webview_window(&config.label) {
        visible = window.is_visible().unwrap_or(true);
        let _ = window.destroy();
    }
    // The pause lets an update finish and keeps a page that always crashes from spinning.
    for _ in 0..10 {
        std::thread::sleep(Duration::from_secs(2));
        // The label is free once the old window is gone.
        if app.get_webview_window(&config.label).is_some() {
            continue;
        }
        match open_window(app, config, visible) {
            Ok(()) => return,
            Err(e) => log::error!("reopening {}: {e}", config.label),
        }
    }
}

/// Bottom center of the primary monitor, above the Dock / taskbar.
fn position_overlay(overlay: &tauri::WebviewWindow) {
    let Ok(Some(monitor)) = overlay.primary_monitor() else {
        return;
    };
    let Ok(size) = overlay.outer_size() else {
        return;
    };
    let area = monitor.work_area();
    let x = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
    let y = area.position.y + area.size.height as i32
        - size.height as i32
        - (12.0 * monitor.scale_factor()) as i32;
    let _ = overlay.set_position(tauri::PhysicalPosition::new(x, y));
}

/// The overlay is click-through except while it shows the meeting prompt.
#[tauri::command]
fn overlay_interactive(app: AppHandle, interactive: bool) {
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.set_ignore_cursor_events(!interactive);
    }
}

pub fn run() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_main(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(setup)
        .on_window_event(|window, event| {
            // Verzäll lives in the tray: closing the main window only hides it.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            if let WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                if window.label() == "main" {
                    import::dropped(window.app_handle(), paths.clone());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            overlay_interactive,
            commands::get_settings,
            commands::set_settings,
            commands::list_mics,
            commands::accessibility_granted,
            commands::history_list,
            commands::history_delete,
            commands::history_clear,
            commands::restyle,
            commands::dictionary_list,
            commands::dictionary_save,
            commands::dictionary_delete,
            commands::styles_list,
            commands::style_save,
            commands::style_delete,
            commands::models_list,
            commands::model_download,
            commands::meetings_list,
            commands::meeting_get,
            commands::meeting_start,
            commands::meeting_stop,
            commands::meeting_rename,
            commands::meeting_delete,
            commands::meeting_summarize,
            commands::insights,
            commands::segment_update,
            speakers::speaker_rename,
            speakers::segment_reassign,
            speakers::voices_list,
            speakers::voice_rename,
            speakers::voice_delete,
            commands::bench_transcribe,
            commands::bench_rewrite,
            commands::bench_load,
            commands::import_pick,
            commands::import_cancel,
            commands::import_status,
            commands::history_redo,
            commands::meeting_pause,
        ])
        .build(tauri::generate_context!())
        .expect("error while running Verzäll")
        .run(|_app, _event| {
            // No code: the last window closed. Happens while both windows are being replaced.
            #[cfg(target_os = "windows")]
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = _event
            {
                api.prevent_exit();
            }
        });
}
