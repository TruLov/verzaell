//! Real-model checks. Need downloaded models, so they are ignored by default:
//!   say -o /tmp/verzaell.wav --data-format=LEI16@16000 "some sentence"
//!   VERZAELL_MODELS=<models dir> VERZAELL_WAV=/tmp/verzaell.wav cargo test --release -- --ignored --nocapture

use crate::models::{Models, LLM_FILE};
use crate::{llm, stt};

fn models() -> Models {
    Models::new(
        std::env::var("VERZAELL_MODELS")
            .expect("VERZAELL_MODELS")
            .into(),
    )
}

/// 16 bit mono 16 kHz WAV -> samples.
fn wav() -> Vec<f32> {
    let bytes = std::fs::read(std::env::var("VERZAELL_WAV").expect("VERZAELL_WAV")).unwrap();
    let data = bytes
        .windows(4)
        .position(|w| w == b"data")
        .expect("data chunk")
        + 8;
    bytes[data..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b) as f32 / 32768.0)
        .collect()
}

fn assert_heard(text: &str) {
    println!("heard: {text}");
    let lower = text.to_lowercase();
    assert!(
        lower.contains("release") && lower.contains("thursday"),
        "{text}"
    );
}

#[test]
#[ignore]
fn parakeet_transcribes() {
    let stt = stt::Stt::new(models());
    let started = std::time::Instant::now();
    assert_heard(&stt.transcribe("parakeet", &wav(), "auto", None).unwrap());
    let again = std::time::Instant::now();
    stt.transcribe("parakeet", &wav(), "en", None).unwrap();
    println!("cold {:?}, warm {:?}", again - started, again.elapsed());
}

#[test]
#[ignore]
fn whisper_transcribes() {
    let stt = stt::Stt::new(models());
    let started = std::time::Instant::now();
    assert_heard(
        &stt.transcribe("whisper", &wav(), "auto", Some("Verzäll"))
            .unwrap(),
    );
    println!("cold {:?}", started.elapsed());
}

#[test]
#[ignore]
fn engines_switch_and_llm_rewrites() {
    let (models, stt) = (models(), stt::Stt::new(models()));
    stt.transcribe("whisper", &wav(), "en", None).unwrap();
    assert_heard(&stt.transcribe("parakeet", &wav(), "en", None).unwrap());

    let llm = llm::Llm::default();
    let prompt = llm::rewrite_prompt(
        "Rewrite in a formal tone.",
        "hey so um lets meet thursday to go over the release plan ok",
    );
    let started = std::time::Instant::now();
    let out = llm
        .generate(&llm::Source::plain(models.path(LLM_FILE)), &prompt, 200)
        .unwrap();
    println!("rewrite ({:?}): {out}", started.elapsed());
    assert!(out.to_lowercase().contains("thursday"), "{out}");
    assert!(!out.to_lowercase().contains(" um "), "{out}");
}

#[test]
#[ignore]
fn rewrite_streams_growing_text() {
    let prompt = llm::rewrite_prompt(
        "Rewrite in a formal tone.",
        "hey so um lets meet thursday to go over the release plan ok",
    );
    let mut seen: Vec<String> = Vec::new();
    let out = llm::Llm::default()
        .generate_streaming(
            &llm::Source::plain(models().path(LLM_FILE)),
            &prompt,
            200,
            &mut |text| seen.push(text.to_string()),
        )
        .unwrap();
    assert!(seen.len() > 5, "{} updates", seen.len());
    assert!(seen.windows(2).all(|w| w[1].starts_with(&w[0])));
    assert_eq!(seen.last().unwrap().trim(), out);
}

/// VERZAELL_TEXTS: file with one dictation per line, to check real cases. Else built-in ones.
#[test]
#[ignore]
fn rewrites_keep_the_language() {
    let builtin = "Okay, was meinst du, wie lange braucht der noch, bis das fertig ist? Ich hab nämlich noch ein paar andere Sachen, die mir wichtig sind, vor allem bei den Auswertungen.\nAlso es gibt da keine eigene Möglichkeit, sich die Stunden auszahlen zu lassen.\nAlso das ist wie geplant gelaufen, bis auf einen Kratzer am Rahmen, den hat der Monteur aber aufgeschrieben.\nBonjour, je voudrais savoir si vous avez encore une chambre pour le week-end prochain, euh, pour deux personnes.";
    let texts = std::env::var("VERZAELL_TEXTS")
        .map(|path| std::fs::read_to_string(path).unwrap())
        .unwrap_or_else(|_| builtin.into());
    let (models, llm) = (models(), llm::Llm::default());
    let mut wrong = 0;
    for instruction in [
        "Rewrite in a professional, formal tone suitable for business communication. Use complete sentences and correct grammar. Remove filler words.",
        "Rewrite as a short list of bullet points, one idea per line, each line starting with \"- \".",
    ] {
        for text in texts.lines().filter(|l| !l.trim().is_empty()) {
            let prompt = llm::rewrite_prompt(instruction, text);
            let out = llm.generate(&llm::Source::plain(models.path(LLM_FILE)), &prompt, 600).unwrap();
            let (from, to) = (llm::language(text), llm::language(&out));
            println!("{from:?} -> {to:?}: {}", out.chars().take(90).collect::<String>());
            wrong += usize::from(from.is_some() && to.is_some() && from != to);
        }
    }
    assert_eq!(wrong, 0, "rewrites changed the language");
}

#[test]
#[ignore]
fn lists_microphone_holders() {
    println!("{:?}", crate::platform::mic_holders());
    println!("{:?}", crate::audio::input_devices());
}

/// German in, German out: speech engines on auto, then every built-in style.
#[test]
#[ignore]
fn german_stays_german() {
    let (models, stt) = (models(), stt::Stt::new(models()));
    let samples = {
        std::env::set_var(
            "VERZAELL_WAV",
            std::env::var("VERZAELL_WAV_DE").expect("VERZAELL_WAV_DE"),
        );
        wav()
    };
    for engine in ["parakeet", "whisper"] {
        let text = stt.transcribe(engine, &samples, "auto", None).unwrap();
        println!("{engine}: {text}");
        assert!(text.to_lowercase().contains("donnerstag"), "{text}");
    }
    let llm = llm::Llm::default();
    let said = "also ähm wir treffen uns am Donnerstag um den Releaseplan durchzugehen ich glaube der Windows Build muss noch getestet werden";
    for instruction in [
        "Rewrite in a professional, formal tone suitable for business communication.",
        "Rewrite as briefly as possible while keeping every fact and request.",
        "Rewrite as a short list of bullet points, one idea per line.",
    ] {
        let out = llm
            .generate(
                &llm::Source::plain(models.path(LLM_FILE)),
                &llm::rewrite_prompt(instruction, said),
                200,
            )
            .unwrap();
        println!("-> {out}");
        assert!(
            out.contains("Donnerstag") && !out.to_lowercase().contains("thursday"),
            "{out}"
        );
    }
}

/// Speed and text of one engine on VERZAELL_WAV: load, then three runs.
/// VERZAELL_ENGINE: parakeet (default) | parakeet-coreml | whisper.
#[test]
#[ignore]
fn stt_speed() {
    let engine = std::env::var("VERZAELL_ENGINE").unwrap_or_else(|_| "parakeet".into());
    let (stt, samples) = (stt::Stt::new(models()), wav());
    let audio = samples.len() as f32 / 16000.0;
    let started = std::time::Instant::now();
    stt.warm(&engine).unwrap();
    println!(
        "load {:.2} s, audio {audio:.1} s",
        started.elapsed().as_secs_f32()
    );
    for run in 0..3 {
        let started = std::time::Instant::now();
        let text = stt.transcribe(&engine, &samples, "auto", None).unwrap();
        let took = started.elapsed().as_secs_f32();
        println!("{took:.2} s, {:.0}x real time", audio / took);
        if run == 2 {
            println!("text: {text}");
        }
    }
}

/// Where a rewrite spends its time: load, wait for the first token, writing.
/// VERZAELL_TEXT: file with the dictation. VERZAELL_LLM: model file, else the catalog one.
/// VERZAELL_DRAFTER: its drafter file, if it has one.
#[test]
#[ignore]
fn llm_speed() {
    let text =
        std::fs::read_to_string(std::env::var("VERZAELL_TEXT").expect("VERZAELL_TEXT")).unwrap();
    let path = llm::Source {
        model: std::env::var("VERZAELL_LLM")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| models().path(LLM_FILE)),
        drafter: std::env::var("VERZAELL_DRAFTER").ok().map(Into::into),
    };
    let llm = llm::Llm::default();
    let started = std::time::Instant::now();
    llm.warm(&path).unwrap();
    println!("load {:.2} s", started.elapsed().as_secs_f32());
    // VERZAELL_INSTRUCTION: style prompt, default Formal. "-": the text is the whole prompt.
    let instruction = std::env::var("VERZAELL_INSTRUCTION").unwrap_or_else(|_| {
        "Rewrite in a professional, formal tone suitable for business communication. Use complete sentences and correct grammar. Remove filler words.".into()
    });
    let prompt = if instruction == "-" {
        text.trim().to_string()
    } else {
        llm::rewrite_prompt(&instruction, text.trim())
    };
    let max_tokens = (text.split_whitespace().count() * 3 + 64).min(2048);
    for run in 0..2 {
        let started = std::time::Instant::now();
        let (mut first, mut tokens) = (None, 0);
        let out = llm
            .generate_streaming(&path, &prompt, max_tokens, &mut |_| {
                first.get_or_insert_with(|| started.elapsed().as_secs_f32());
                tokens += 1;
            })
            .unwrap();
        let (total, first) = (started.elapsed().as_secs_f32(), first.unwrap_or_default());
        println!(
            "{total:.2} s: first token after {first:.2} s, then {tokens} tokens at {:.0}/s",
            tokens as f32 / (total - first)
        );
        if run == 1 {
            println!("text: {out}");
        }
    }
}
