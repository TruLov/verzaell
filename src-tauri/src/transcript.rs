//! Speech -> words. Recognition gets dictionary phrases as vocabulary hint, then dictionary
//! replacements apply. Dictation, live preview, meetings, import, redo and Bench all go through here.

use crate::db::Db;
use crate::stt::Stt;
use anyhow::Result;
use regex::RegexBuilder;

/// Phrases longest first, so "new york city" replaces before "new york".
/// Phrase without replacement: only biases recognition.
#[derive(Default)]
pub struct Dictionary(Vec<(String, Option<String>)>);

impl Dictionary {
    pub fn load(db: &Db) -> Result<Self> {
        db.with(|c| {
            c.prepare("SELECT phrase, replacement FROM dictionary ORDER BY length(phrase) DESC")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
        .map(Self)
    }

    /// Vocabulary bias for the engine, as a sentence in `language`: "A, B and C.". Whisper treats the
    /// hint as preceding speech and copies its punctuation, so a bare comma list turns the transcript
    /// into one too. None when the dictionary is empty.
    fn hint(&self, language: &str) -> Option<String> {
        let phrases: Vec<&str> = self.0.iter().map(|(p, _)| p.as_str()).collect();
        let (last, rest) = phrases.split_last()?;
        if rest.is_empty() {
            return Some(format!("{last}."));
        }
        let and = conjunction(language);
        let sep = if and.is_empty() {
            ", ".to_string()
        } else {
            format!(" {and} ")
        };
        Some(format!("{}{sep}{last}.", rest.join(", ")))
    }

    /// Whole-word, case-insensitive, replacement literal.
    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (phrase, replacement) in &self.0 {
            let Some(replacement) = replacement else {
                continue;
            };
            let pattern = format!(r"\b{}\b", regex::escape(phrase));
            if let Ok(re) = RegexBuilder::new(&pattern).case_insensitive(true).build() {
                out = re
                    .replace_all(&out, regex::NoExpand(replacement))
                    .into_owned();
            }
        }
        out
    }
}

/// "and" in `language` (ISO code, or "auto": English). Empty: no space-separated word, keep commas.
fn conjunction(language: &str) -> &'static str {
    match language {
        "de" => "und",
        "fr" => "et",
        "es" => "y",
        "it" | "pt" => "e",
        "nl" => "en",
        "pl" => "i",
        "sv" => "och",
        "da" => "og",
        "fi" => "ja",
        "cs" => "a",
        "uk" => "і",
        "ru" => "и",
        "tr" => "ve",
        "hi" => "और",
        "ja" | "zh" | "ko" | "ar" => "",
        _ => "and",
    }
}

pub struct Transcript {
    /// What the engine heard.
    pub raw: String,
    /// `raw` after dictionary replacements.
    pub text: String,
}

/// `samples`: 16 kHz mono. `language`: "auto" or ISO code. Empty `raw`: no speech.
pub fn transcribe(
    stt: &Stt,
    engine: &str,
    language: &str,
    samples: &[f32],
    dictionary: &Dictionary,
) -> Result<Transcript> {
    let hint = dictionary.hint(language);
    let raw = stt.transcribe(engine, samples, language, hint.as_deref())?;
    let text = dictionary.apply(&raw);
    Ok(Transcript { raw, text })
}

#[cfg(test)]
mod tests {
    use super::{transcribe, Dictionary};
    use crate::stt::{fake::Fake, Stt};

    fn dict(entries: &[(&str, Option<&str>)]) -> Dictionary {
        Dictionary(
            entries
                .iter()
                .map(|(p, r)| (p.to_string(), r.map(str::to_string)))
                .collect(),
        )
    }

    #[test]
    fn replaces_whole_words_ignoring_case() {
        let dict = dict(&[
            ("my email", Some("me@example.com")),
            ("btp", Some("BTP")),
            ("Kubernetes", None),
        ]);
        assert_eq!(
            dict.apply("Send it to My Email, the btp one, not subtp."),
            "Send it to me@example.com, the BTP one, not subtp."
        );
    }

    #[test]
    fn replacement_is_literal() {
        assert_eq!(dict(&[("price", Some("$1"))]).apply("the price"), "the $1");
    }

    #[test]
    fn hint_is_a_sentence_in_the_language() {
        let words = dict(&[
            ("Kubernetes", None),
            ("btp", Some("BTP")),
            ("Truvalo", None),
        ]);
        assert_eq!(
            words.hint("auto").as_deref(),
            Some("Kubernetes, btp and Truvalo.")
        );
        assert_eq!(
            words.hint("de").as_deref(),
            Some("Kubernetes, btp und Truvalo.")
        );
        assert_eq!(
            words.hint("ja").as_deref(),
            Some("Kubernetes, btp, Truvalo.")
        );
        assert_eq!(dict(&[("btp", None)]).hint("en").as_deref(), Some("btp."));
        assert_eq!(Dictionary::default().hint("en"), None);
    }

    #[test]
    fn transcribe_hints_then_replaces() {
        let stt = Stt::new(Fake {
            installed: vec!["e"],
            ..Default::default()
        });
        let words = dict(&[("samples", Some("Samples")), ("Truvalo", None)]);
        let heard = transcribe(&stt, "e", "de", &[0.0; 2], &words).unwrap();
        assert_eq!(heard.raw, "e 2 samples lang=de hint=samples und Truvalo.");
        assert_eq!(heard.text, "e 2 Samples lang=de hint=Samples und Truvalo.");
    }
}
