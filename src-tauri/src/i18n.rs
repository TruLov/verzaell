//! App language for text made in Rust: tray menu, notifications, errors shown in the window,
//! speaker labels. Window text lives in `src/lang`, same language codes.
//!
//! One language per process, so a global: errors are built deep in code with no settings at hand.
//! Technical errors (model load, decode) stay English.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    En,
    De,
    Ksh,
    Saar,
}

static LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);

/// `code`: `Settings.ui_language`. Unknown code means English.
pub fn set(code: &str) {
    let lang = match code {
        "de" => Lang::De,
        "ksh" => Lang::Ksh,
        "saar" => Lang::Saar,
        _ => Lang::En,
    };
    LANG.store(lang as u8, Ordering::Relaxed);
}

fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        x if x == Lang::De as u8 => Lang::De,
        x if x == Lang::Ksh as u8 => Lang::Ksh,
        x if x == Lang::Saar as u8 => Lang::Saar,
        _ => Lang::En,
    }
}

fn pick(en: &'static str, de: &'static str, ksh: &'static str, saar: &'static str) -> &'static str {
    match lang() {
        Lang::En => en,
        Lang::De => de,
        Lang::Ksh => ksh,
        Lang::Saar => saar,
    }
}

// --- tray and notifications ---

pub fn open_app() -> &'static str {
    pick(
        "Open Verzäll",
        "Verzäll öffnen",
        "Verzäll opmaache",
        "Verzäll uffmache",
    )
}

pub fn quit_app() -> &'static str {
    pick(
        "Quit Verzäll",
        "Verzäll beenden",
        "Verzäll zomaache",
        "Verzäll zumache",
    )
}

/// `paused`: None when no meeting is recorded.
pub fn meeting_item(paused: Option<bool>) -> &'static str {
    match paused {
        Some(true) => pick(
            "Stop meeting notes (paused)",
            "Meeting-Mitschrift beenden (pausiert)",
            "Träffe-Metschreff ophüre (pauseet)",
            "Mitschreiwe uffhöre (Paus)",
        ),
        Some(false) => pick(
            "Stop meeting notes",
            "Meeting-Mitschrift beenden",
            "Träffe-Metschreff ophüre",
            "Mitschreiwe uffhöre",
        ),
        None => pick(
            "Start meeting notes",
            "Meeting-Mitschrift starten",
            "Träffe-Metschreff aanfange",
            "Mitschreiwe aanfange",
        ),
    }
}

pub fn meeting_detected() -> &'static str {
    pick(
        "Meeting detected",
        "Meeting erkannt",
        "Träffe erkannt",
        "Besprechung erkannt",
    )
}

pub fn meeting_detected_body(app: &str) -> String {
    match lang() {
        Lang::En => format!("{app} is using your microphone. Open Verzäll to take notes."),
        Lang::De => format!("{app} nutzt dein Mikrofon. Öffne Verzäll, um mitzuschreiben."),
        Lang::Ksh => format!("{app} bruch ding Mikrofon. Maach Verzäll op för metzeschrieve."),
        Lang::Saar => format!("{app} brauch dei Mikrofon. Mach Verzäll uff fiers Mitschreiwe."),
    }
}

// --- meetings ---

/// chrono format of the time in a new meeting's title.
pub fn title_stamp() -> &'static str {
    pick(
        "%b %-d, %H:%M",
        "%-d.%-m., %H:%M",
        "%-d.%-m., %H:%M",
        "%-d.%-m., %H:%M",
    )
}

pub fn imported_file() -> &'static str {
    pick(
        "Imported file",
        "Importierte Datei",
        "Importeete Datei",
        "Importierte Datei",
    )
}

pub fn me() -> &'static str {
    pick("Me", "Ich", "Ich", "Isch")
}

pub fn them() -> &'static str {
    pick("Them", "Andere", "Andere", "Annere")
}

/// Label of a voice nobody named yet. `n` counts from 1.
pub fn speaker(n: usize) -> String {
    format!(
        "{} {n}",
        pick("Speaker", "Sprecher", "Sprecher", "Sprecher")
    )
}

/// True for a label Verzäll shows by itself, in any app language. `lower`: lower-cased name.
pub fn is_label(lower: &str) -> bool {
    let numbered = ["speaker ", "sprecher "]
        .iter()
        .filter_map(|prefix| lower.strip_prefix(prefix))
        .any(|n| n.parse::<u32>().is_ok());
    numbered || ["me", "them", "ich", "andere", "isch", "annere"].contains(&lower)
}

// --- errors shown to the user ---

pub fn microphone(error: impl std::fmt::Display) -> String {
    format!(
        "{}: {error}",
        pick("Microphone", "Mikrofon", "Mikrofon", "Mikrofon")
    )
}

pub fn select_text() -> &'static str {
    pick(
        "Select some text first.",
        "Markiere zuerst Text.",
        "Markeer zoeets Tex.",
        "Markier zuerscht Text.",
    )
}

pub fn llm_missing() -> &'static str {
    pick(
        "The language model is not downloaded yet. Open Models.",
        "Das Sprachmodell für Text ist noch nicht geladen. Öffne Modelle.",
        "Et Sprochmodell för Tex es noch nit gelade. Maach Modelle op.",
        "Es Sprochmodell fier Text is noch nit gelad. Mach Modelle uff.",
    )
}

pub fn llm_empty() -> &'static str {
    pick(
        "The language model returned nothing.",
        "Das Sprachmodell hat nichts zurückgegeben.",
        "Et Sprochmodell hät nix zoröckgegovve.",
        "Es Sprochmodell hat nix zurickgebb.",
    )
}

/// `to`, `from`: language codes.
pub fn rewrite_translated(to: &str, from: &str) -> String {
    match lang() {
        Lang::En => format!("The rewrite came back in {to} instead of {from}."),
        Lang::De => format!("Der umgeschriebene Text kam in {to} statt in {from} zurück."),
        Lang::Ksh => format!("Dä ömgeschrevve Tex kom en {to} statt en {from} zoröck."),
        Lang::Saar => format!("De umgeschriebene Text is in {to} statt in {from} zurickkomm."),
    }
}

/// `engine`: speech model id.
pub fn engine_missing(engine: &str) -> String {
    match lang() {
        Lang::En => format!("The {engine} model is not downloaded yet. Open Models."),
        Lang::De => format!("Das Modell {engine} ist noch nicht geladen. Öffne Modelle."),
        Lang::Ksh => format!("Et Modell {engine} es noch nit gelade. Maach Modelle op."),
        Lang::Saar => format!("Es Modell {engine} is noch nit gelad. Mach Modelle uff."),
    }
}

pub fn import_busy() -> &'static str {
    pick(
        "Another file is still being transcribed. Wait for it to finish or cancel it.",
        "Eine andere Datei wird noch transkribiert. Warte, bis sie fertig ist, oder brich sie ab.",
        "En ander Datei weed noch opgeschrevve. Waad, bes se fäädig es, ov brech se av.",
        "E anner Datei werd noch uffgeschrieb. Waart, bis se ferdisch is, oder brech se ab.",
    )
}

pub fn drop_one() -> &'static str {
    pick(
        "Drop one file at a time.",
        "Zieh immer nur eine Datei herein.",
        "Treck immer nor ein Datei eren.",
        "Zieh immer nur ään Datei rin.",
    )
}

pub fn open_failed(error: impl std::fmt::Display) -> String {
    let text = pick(
        "Could not open the file",
        "Die Datei ließ sich nicht öffnen",
        "De Datei leet sich nit opmaache",
        "Die Datei geht nit uff",
    );
    format!("{text}: {error}")
}

pub fn unreadable_kind() -> &'static str {
    pick(
        "Verzäll cannot read this kind of file. It reads WAV, MP3, M4A, AAC, FLAC and OGG audio, and the sound of MP4, MOV, MKV and WebM videos.",
        "Verzäll kann diese Art Datei nicht lesen. Es liest Audio in WAV, MP3, M4A, AAC, FLAC und OGG und den Ton von Videos in MP4, MOV, MKV und WebM.",
        "Verzäll kann su en Datei nit lese. Et liss Audio en WAV, MP3, M4A, AAC, FLAC un OGG un der Ton vun Videos en MP4, MOV, MKV un WebM.",
        "Verzäll kann so e Datei nit lese. Es lest Audio in WAV, MP3, M4A, AAC, FLAC unn OGG unn de Ton vun Videos in MP4, MOV, MKV unn WebM.",
    )
}

pub fn no_audio_track() -> &'static str {
    pick(
        "This file has no audio track.",
        "Diese Datei hat keine Tonspur.",
        "Die Datei hät kein Tonspur.",
        "Die Datei hat kee Tonspur.",
    )
}

pub fn undecodable_format() -> &'static str {
    pick(
        "The audio in this file is in a format Verzäll cannot decode, for example Opus, AC-3 or surround sound AAC.",
        "Der Ton dieser Datei hat ein Format, das Verzäll nicht dekodieren kann, zum Beispiel Opus, AC-3 oder AAC in Surround.",
        "Der Ton vun dä Datei hät e Format, dat Verzäll nit dekodeere kann, zom Beispill Opus, AC-3 ov AAC en Surround.",
        "De Ton vun dere Datei hat e Format, das Verzäll nit dekodiere kann, zum Beispiel Opus, AC-3 oder AAC in Surround.",
    )
}

pub fn no_audio() -> &'static str {
    pick(
        "This file has no audio in it.",
        "In dieser Datei ist kein Ton.",
        "En dä Datei es kei Ton.",
        "In dere Datei is kee Ton.",
    )
}

pub fn undecodable(error: impl std::fmt::Display) -> String {
    let text = pick(
        "The audio in this file cannot be decoded",
        "Der Ton dieser Datei lässt sich nicht dekodieren",
        "Der Ton vun dä Datei liet sich nit dekodeere",
        "De Ton vun dere Datei losst sich nit dekodiere",
    );
    format!("{text}: {error}")
}

pub fn recording_gone() -> &'static str {
    pick(
        "The recording of this dictation is no longer kept.",
        "Die Aufnahme dieses Diktats ist nicht mehr gespeichert.",
        "De Opnahm vun däm Diktat es nit mih do.",
        "Die Uffnahm vun dem Diktat is nimmi do.",
    )
}

pub fn dictation_gone() -> &'static str {
    pick(
        "This dictation no longer exists.",
        "Dieses Diktat gibt es nicht mehr.",
        "Dat Diktat gitt et nit mih.",
        "Das Diktat gebbt's nimmi.",
    )
}

pub fn no_speech() -> &'static str {
    pick(
        "No speech was recognized in the recording.",
        "In der Aufnahme wurde keine Sprache erkannt.",
        "En der Opnahm woodt kein Sproch erkannt.",
        "In de Uffnahm is nix Geschwätztes erkannt worr.",
    )
}

pub fn phrase_empty() -> &'static str {
    pick(
        "The phrase is empty.",
        "Das Wort fehlt.",
        "Et Wood fählt.",
        "Es Wort fehlt.",
    )
}

pub fn name_empty() -> &'static str {
    pick(
        "The name is empty.",
        "Der Name fehlt.",
        "Der Name fählt.",
        "De Name fehlt.",
    )
}

pub fn raw_fixed() -> &'static str {
    pick(
        "Raw cannot be edited.",
        "Raw lässt sich nicht ändern.",
        "Raw liet sich nit ändere.",
        "Raw losst sich nit ännere.",
    )
}

pub fn builtin_fixed() -> &'static str {
    pick(
        "Built-in styles cannot be deleted.",
        "Eingebaute Stile lassen sich nicht löschen.",
        "Engebaute Stile looße sich nit lösche.",
        "Ingebaute Stile losse sich nit lösche.",
    )
}

pub fn stop_first() -> &'static str {
    pick(
        "Stop the recording first.",
        "Beende zuerst die Aufnahme.",
        "Hür zoeets met der Opnahm op.",
        "Heer zuerscht mit de Uffnahm uff.",
    )
}

pub fn name_reserved(name: &str) -> String {
    match lang() {
        Lang::En => format!("Verzäll uses \"{name}\" as a label itself. Pick another name."),
        Lang::De => {
            format!("Verzäll nutzt \"{name}\" selbst als Bezeichnung. Nimm einen anderen Namen.")
        }
        Lang::Ksh => format!("Verzäll bruch \"{name}\" selvs als Name. Nemm ene andere."),
        Lang::Saar => format!("Verzäll brauch \"{name}\" selbscht als Name. Nemm e annere."),
    }
}

pub fn voice_taken(name: &str) -> String {
    match lang() {
        Lang::En => format!("There is already a voice named \"{name}\"."),
        Lang::De => format!("Es gibt schon eine Stimme namens \"{name}\"."),
        Lang::Ksh => format!("Et gitt ald en Stemm, die \"{name}\" heiß."),
        Lang::Saar => format!("Es gebbt schun e Stimm, die \"{name}\" heeßt."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_of_every_language_are_reserved() {
        for label in [
            "me",
            "them",
            "ich",
            "andere",
            "isch",
            "annere",
            "speaker 3",
            "sprecher 12",
        ] {
            assert!(is_label(label), "{label}");
        }
        for name in ["anna", "speaker", "sprecher x", "michel"] {
            assert!(!is_label(name), "{name}");
        }
    }
}
