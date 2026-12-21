use crate::db::Db;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Key codes (W3C `KeyboardEvent.code` names, plus "Fn") held together to dictate.
    pub hotkey: Vec<String>,
    /// Chord that rewrites the current selection with the default style. Empty = off.
    pub polish_hotkey: Vec<String>,
    /// Id of a `Kind::Speech` catalog entry, see `models.rs`.
    pub stt_engine: String,
    /// "auto" or an ISO 639-1 code.
    pub language: String,
    pub mic_device: Option<String>,
    pub default_style: String,
    /// App name -> style id.
    pub app_styles: BTreeMap<String, String>,
    /// Id of a `Kind::Rewrite` catalog entry, see `models.rs`.
    pub llm_model: String,
    /// Absolute path of a GGUF file to use instead of the built-in LLM.
    pub llm_model_path: Option<String>,
    /// "ask" | "auto" | "off"
    pub meeting_mode: String,
    pub meeting_summary: bool,
    /// Baseline used for the "time saved" insight.
    pub typing_wpm: u32,
    pub launch_at_login: bool,
    /// Show the words in the pill while recording. Costs a little latency at the end.
    pub live_preview: bool,
    /// Dictation recordings are kept this long for the Bench. 0 keeps none.
    pub keep_audio_days: u32,
    /// App language: "en" | "de" | "ksh" | "saar". See `i18n.rs` and `src/lang`.
    pub ui_language: String,
    /// First-run walkthrough finished or skipped.
    pub setup_done: bool,
    /// Look and layout preferences. Owned by the UI (see src/themes.ts), opaque here.
    pub ui: serde_json::Value,
}

impl Default for Settings {
    fn default() -> Self {
        let hotkey = if cfg!(target_os = "macos") {
            "AltRight"
        } else {
            "ControlRight"
        };
        Self {
            hotkey: vec![hotkey.into()],
            polish_hotkey: vec![],
            stt_engine: "parakeet".into(),
            language: "auto".into(),
            mic_device: None,
            default_style: "raw".into(),
            app_styles: BTreeMap::new(),
            llm_model: "llm".into(),
            llm_model_path: None,
            meeting_mode: "ask".into(),
            meeting_summary: true,
            typing_wpm: 40,
            launch_at_login: false,
            live_preview: true,
            keep_audio_days: 30,
            ui_language: "en".into(),
            setup_done: false,
            ui: serde_json::Value::Null,
        }
    }
}

impl Settings {
    pub fn load(db: &Db) -> Self {
        db.with(|c| {
            c.query_row(
                "SELECT value FROM settings WHERE key = 'settings'",
                [],
                |r| r.get::<_, String>(0),
            )
        })
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|mut v| {
            // Saved before the walkthrough existed: this install is set up already.
            if let Some(map) = v.as_object_mut() {
                map.entry("setupDone").or_insert(true.into());
            }
            serde_json::from_value(v).ok()
        })
        .unwrap_or_default()
    }

    pub fn save(&self, db: &Db) -> Result<()> {
        let json = serde_json::to_string(self)?;
        db.with(|c| {
            c.execute(
                "INSERT INTO settings (key, value) VALUES ('settings', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [json],
            )
        })?;
        Ok(())
    }

    pub fn style_for(&self, app: &str) -> &str {
        self.app_styles.get(app).unwrap_or(&self.default_style)
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;
    use crate::db::Db;
    use std::path::Path;

    fn store(db: &Db, json: &str) {
        db.with(|c| {
            c.execute(
                "INSERT INTO settings (key, value) VALUES ('settings', ?1)",
                [json],
            )
        })
        .unwrap();
    }

    #[test]
    fn walkthrough_shows_on_a_fresh_install_only() {
        let fresh = Db::open(Path::new(":memory:")).unwrap();
        assert!(!Settings::load(&fresh).setup_done);

        let older = Db::open(Path::new(":memory:")).unwrap();
        store(&older, r#"{"sttEngine":"whisper"}"#);
        let loaded = Settings::load(&older);
        assert!(loaded.setup_done && loaded.stt_engine == "whisper");

        let midway = Db::open(Path::new(":memory:")).unwrap();
        store(&midway, r#"{"setupDone":false}"#);
        assert!(!Settings::load(&midway).setup_done);
    }
}
