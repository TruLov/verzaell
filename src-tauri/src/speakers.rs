//! Who is speaking in a meeting: voice embeddings, clustering per meeting, remembered voices.
//!
//! Every finished "them" utterance is turned into an embedding and joins a row of
//! `meeting_speakers` (a cluster of one voice within one meeting). A cluster the user names is
//! linked to a row of `voices`, and later meetings are matched against those.
//!
//! Invariants: a cluster's `embedding` is the sum of the embeddings of its segments and `samples`
//! counts them. A voice's `embedding` is the sum over the clusters `enrolled` in it, which are the
//! ones the user named by hand. Recognised clusters are linked but never enrolled, so a wrong
//! match cannot spoil a voice.
//!
//! Known limit: an utterance that holds two voices gets one label.

use crate::audio::{self, SAMPLE_RATE};
use crate::db::Db;
use crate::models::{Models, SPEAKER_FILE};
use crate::{i18n, AppState};
use anyhow::{anyhow, Result};
use ort::session::Session;
use ort::value::Tensor;
use rusqlite::{params, Connection, OptionalExtension};
use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

const FRAME_LEN: usize = SAMPLE_RATE / 40; // 25 ms
const FRAME_SHIFT: usize = SAMPLE_RATE / 100; // 10 ms
const FFT_LEN: usize = 512;
const MEL_BINS: usize = 80;

// Thresholds on cosine similarity. Measured by `real_voices` (tests below) on 24 speakers of
// LibriSpeech dev-clean-2, silence trimmed:
//   speech   same speaker p5 / p50   other speaker p99 / max   (utterance against utterance)
//   1.0 s        0.21 / 0.44              0.31 / 0.48
//   1.5 s        0.35 / 0.56              0.34 / 0.46
//   3.0 s        0.51 / 0.70              0.37 / 0.48
//   5.0 s        0.53 / 0.75              0.38 / 0.50
// Against a voice built from 6 utterances, 3 s of speech: same p1 0.54, other max 0.51.
/// Less speech than this gives an embedding too noisy to found or move a cluster.
const RELIABLE_SECS: f32 = 1.5;
/// An utterance joins the closest speaker of the meeting at or above this, else it is a new one.
/// Lower merges two people into one speaker, which costs more to repair than a split.
const JOIN: f32 = 0.42;
/// A cluster is given the name of a remembered voice at or above this. Stricter than `JOIN`:
/// a wrong name is worse than "Speaker 2".
const RECOGNISE: f32 = 0.60;

/// Seconds of an unfinished utterance used to guess its speaker.
const GUESS_SECS: usize = 5;

/// Kaldi log mel filterbank with the settings the embedding model was trained on (WeSpeaker):
/// 16-bit sample scale, 25 ms Hamming frames every 10 ms, DC removal, 0.97 pre-emphasis,
/// 80 mel bins from 20 Hz to Nyquist, no dither, mean over time removed.
struct Fbank {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    /// Per mel bin: first FFT bin and the triangle weights from there.
    filters: Vec<(usize, Vec<f32>)>,
}

impl Fbank {
    fn new() -> Self {
        let window = (0..FRAME_LEN)
            .map(|i| {
                let phase = 2.0 * std::f64::consts::PI * i as f64 / (FRAME_LEN - 1) as f64;
                (0.54 - 0.46 * phase.cos()) as f32
            })
            .collect();
        let mel = |hz: f32| 1127.0 * (1.0 + hz / 700.0).ln();
        let (low, high) = (mel(20.0), mel(SAMPLE_RATE as f32 / 2.0));
        let step = (high - low) / (MEL_BINS + 1) as f32;
        let bin_hz = SAMPLE_RATE as f32 / FFT_LEN as f32;
        let filters = (0..MEL_BINS)
            .map(|bin| {
                let left = low + bin as f32 * step;
                let (center, right) = (left + step, left + 2.0 * step);
                let mut first = 0;
                let mut weights = Vec::new();
                for i in 0..FFT_LEN / 2 {
                    let m = mel(bin_hz * i as f32);
                    if m > left && m < right {
                        if weights.is_empty() {
                            first = i;
                        }
                        weights.push(if m <= center {
                            (m - left) / (center - left)
                        } else {
                            (right - m) / (right - center)
                        });
                    }
                }
                (first, weights)
            })
            .collect();
        Self {
            fft: FftPlanner::new().plan_fft_forward(FFT_LEN),
            window,
            filters,
        }
    }

    /// Features as rows of `MEL_BINS`, one row per frame. Empty for less than one frame of audio.
    fn compute(&self, samples: &[f32]) -> Vec<f32> {
        if samples.len() < FRAME_LEN {
            return Vec::new();
        }
        let frames = 1 + (samples.len() - FRAME_LEN) / FRAME_SHIFT;
        let mut out = Vec::with_capacity(frames * MEL_BINS);
        let mut frame = [0f32; FRAME_LEN];
        let mut spectrum = [Complex32::default(); FFT_LEN];
        let mut scratch = vec![Complex32::default(); self.fft.get_inplace_scratch_len()];
        let mut power = [0f32; FFT_LEN / 2];
        for start in (0..frames).map(|f| f * FRAME_SHIFT) {
            for (dst, src) in frame.iter_mut().zip(&samples[start..start + FRAME_LEN]) {
                *dst = src * 32768.0;
            }
            let mean = frame.iter().sum::<f32>() / FRAME_LEN as f32;
            frame.iter_mut().for_each(|s| *s -= mean);
            for i in (1..FRAME_LEN).rev() {
                frame[i] -= 0.97 * frame[i - 1];
            }
            frame[0] -= 0.97 * frame[0];
            spectrum.fill(Complex32::default());
            for ((dst, src), w) in spectrum.iter_mut().zip(&frame).zip(&self.window) {
                dst.re = src * w;
            }
            self.fft.process_with_scratch(&mut spectrum, &mut scratch);
            for (p, c) in power.iter_mut().zip(&spectrum) {
                *p = c.norm_sqr();
            }
            out.extend(self.filters.iter().map(|(first, weights)| {
                let energy: f32 = weights
                    .iter()
                    .zip(&power[*first..])
                    .map(|(w, p)| w * p)
                    .sum();
                energy.max(f32::EPSILON).ln()
            }));
        }
        for bin in 0..MEL_BINS {
            let column = || out.iter().skip(bin).step_by(MEL_BINS);
            let mean = (column().map(|v| *v as f64).sum::<f64>() / frames as f64) as f32;
            out.iter_mut()
                .skip(bin)
                .step_by(MEL_BINS)
                .for_each(|v| *v -= mean);
        }
        out
    }
}

/// The speaker embedding model.
pub struct Embedder {
    session: Session,
    fbank: Fbank,
}

impl Embedder {
    pub fn load(path: &std::path::Path) -> Result<Self> {
        let session = Session::builder()
            .and_then(|mut b| b.commit_from_file(path))
            .map_err(|e| anyhow!("loading the speaker model: {e}"))?;
        Ok(Self {
            session,
            fbank: Fbank::new(),
        })
    }

    /// Unit-length voice embedding of 16 kHz mono audio.
    pub fn embed(&mut self, samples: &[f32]) -> Result<Vec<f32>> {
        let features = self.fbank.compute(samples);
        let frames = features.len() / MEL_BINS;
        // The model pools over time after three stride-2 stages: it needs a few frames to exist.
        if frames < 10 {
            return Err(anyhow!("too little audio for a voice embedding"));
        }
        let input = Tensor::from_array(([1, frames, MEL_BINS], features))
            .map_err(|e| anyhow!("speaker model input: {e}"))?;
        let outputs = self
            .session
            .run(ort::inputs!["feats" => input])
            .map_err(|e| anyhow!("speaker model: {e}"))?;
        let (_, embedding) = outputs["embs"]
            .try_extract_tensor::<f32>()
            .map_err(|e| anyhow!("speaker model output: {e}"))?;
        let norm = embedding.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !norm.is_finite() || norm == 0.0 {
            return Err(anyhow!("speaker model returned no embedding"));
        }
        Ok(embedding.iter().map(|v| v / norm).collect())
    }
}

/// The utterance without the silence around it. The segmenter keeps some on both sides, and the
/// digital silence of system audio is unlike anything the model was trained on.
fn trim_silence(samples: &[f32]) -> &[f32] {
    const BLOCK: usize = SAMPLE_RATE / 50;
    let levels: Vec<f32> = samples.chunks(BLOCK).map(audio::rms).collect();
    let floor = levels.iter().copied().fold(0.0, f32::max) * 0.05;
    let speech = |level: &f32| *level > floor;
    match (
        levels.iter().position(speech),
        levels.iter().rposition(speech),
    ) {
        (Some(first), Some(last)) => {
            &samples[first * BLOCK..((last + 1) * BLOCK).min(samples.len())]
        }
        _ => &[],
    }
}

/// Cosine similarity. 0 for an empty side or for embeddings of different models.
fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norms = a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|x| x * x).sum::<f32>();
    if norms > 0.0 {
        dot / norms.sqrt()
    } else {
        0.0
    }
}

fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn from_blob(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

/// `sum += sign * delta`. An empty or foreign-sized `sum` is replaced.
fn accumulate(sum: &mut Vec<f32>, delta: &[f32], sign: f32) {
    if sum.len() != delta.len() {
        *sum = vec![0.0; delta.len()];
    }
    for (s, d) in sum.iter_mut().zip(delta) {
        *s += sign * d;
    }
}

#[derive(Debug, PartialEq)]
enum Verdict {
    /// Same voice as this cluster: the utterance also sharpens its centroid.
    Join(i64),
    /// A voice not heard in this meeting yet.
    New,
    /// Too short to trust: labelled, but it changes no centroid and founds no speaker.
    Attach(Option<i64>),
}

/// Where an utterance goes. `clusters`: (id, centroid). `last`: speaker of the previous utterance.
fn decide(
    embedding: &[f32],
    speech_secs: f32,
    clusters: &[(i64, Vec<f32>)],
    last: Option<i64>,
) -> Verdict {
    let best = clusters
        .iter()
        .map(|(id, centroid)| (cosine(embedding, centroid), *id))
        .max_by(|a, b| a.0.total_cmp(&b.0));
    if speech_secs >= RELIABLE_SECS {
        match best {
            Some((similarity, id)) if similarity >= JOIN => Verdict::Join(id),
            _ => Verdict::New,
        }
    } else {
        // Picking among the few voices of the meeting works on far less speech than `JOIN` needs.
        Verdict::Attach(best.map(|(_, id)| id).or(last))
    }
}

/// The remembered voice a centroid belongs to, if it is close enough to exactly one.
fn recognise(centroid: &[f32], voices: &[(i64, Vec<f32>)]) -> Option<i64> {
    voices
        .iter()
        .map(|(id, print)| (cosine(centroid, print), *id))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|(similarity, _)| *similarity >= RECOGNISE)
        .map(|(_, id)| id)
}

// --- storage ---

struct Cluster {
    id: i64,
    voice_id: Option<i64>,
    enrolled: bool,
    sum: Vec<f32>,
    samples: i64,
}

fn clusters(c: &Connection, meeting_id: &str) -> rusqlite::Result<Vec<Cluster>> {
    c.prepare(
        "SELECT id, voice_id, enrolled, embedding, samples FROM meeting_speakers WHERE meeting_id = ?1",
    )?
    .query_map([meeting_id], |r| {
        Ok(Cluster {
            id: r.get(0)?,
            voice_id: r.get(1)?,
            enrolled: r.get(2)?,
            sum: from_blob(&r.get::<_, Vec<u8>>(3)?),
            samples: r.get(4)?,
        })
    })?
    .collect()
}

fn cluster(c: &Connection, meeting_id: &str, id: i64) -> rusqlite::Result<Cluster> {
    clusters(c, meeting_id)?
        .into_iter()
        .find(|k| k.id == id)
        .ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn new_cluster(c: &Connection, meeting_id: &str) -> rusqlite::Result<i64> {
    c.execute(
        "INSERT INTO meeting_speakers (meeting_id, embedding) VALUES (?1, x'')",
        [meeting_id],
    )?;
    Ok(c.last_insert_rowid())
}

/// Adds `sign * delta` (worth `count` utterances) to a voice.
fn shift_voice(
    c: &Connection,
    id: i64,
    delta: &[f32],
    count: i64,
    sign: f32,
) -> rusqlite::Result<()> {
    let mut sum = from_blob(&c.query_row(
        "SELECT embedding FROM voices WHERE id = ?1",
        [id],
        |r| r.get::<_, Vec<u8>>(0),
    )?);
    accumulate(&mut sum, delta, sign);
    c.execute(
        "UPDATE voices SET embedding = ?2, samples = samples + ?3 WHERE id = ?1",
        params![id, to_blob(&sum), count * sign as i64],
    )?;
    Ok(())
}

/// Adds `sign * delta` (worth `count` utterances) to a cluster and to the voice it is enrolled in.
fn shift(
    c: &Connection,
    cluster: &Cluster,
    delta: &[f32],
    count: i64,
    sign: f32,
) -> rusqlite::Result<()> {
    let mut sum = cluster.sum.clone();
    accumulate(&mut sum, delta, sign);
    c.execute(
        "UPDATE meeting_speakers SET embedding = ?2, samples = samples + ?3 WHERE id = ?1",
        params![cluster.id, to_blob(&sum), count * sign as i64],
    )?;
    match cluster.voice_id {
        Some(voice) if cluster.enrolled => shift_voice(c, voice, delta, count, sign),
        _ => Ok(()),
    }
}

/// Forgets a voice that nobody vouches for any more: no enrolled cluster and nothing left of
/// clusters from deleted meetings. Clusters that were only recognised as it lose the name.
fn drop_voice_if_empty(c: &Connection, id: i64) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM voices WHERE id = ?1 AND samples <= 0
         AND NOT EXISTS (SELECT 1 FROM meeting_speakers WHERE voice_id = ?1 AND enrolled)",
        [id],
    )?;
    Ok(())
}

/// Takes a cluster out of its voice, giving back what it had enrolled.
fn unlink(c: &Connection, cluster: &Cluster) -> rusqlite::Result<()> {
    let Some(voice) = cluster.voice_id else {
        return Ok(());
    };
    if cluster.enrolled {
        shift_voice(c, voice, &cluster.sum, cluster.samples, -1.0)?;
    }
    c.execute(
        "UPDATE meeting_speakers SET voice_id = NULL, enrolled = 0 WHERE id = ?1",
        [cluster.id],
    )?;
    drop_voice_if_empty(c, voice)
}

/// Moves every line of `from` to `into` and removes `from`. Both belong to `meeting_id`.
fn merge(c: &Connection, meeting_id: &str, from: i64, into: i64) -> rusqlite::Result<()> {
    let source = cluster(c, meeting_id, from)?;
    unlink(c, &source)?;
    shift(
        c,
        &cluster(c, meeting_id, into)?,
        &source.sum,
        source.samples,
        1.0,
    )?;
    c.execute(
        "UPDATE meeting_segments SET speaker_id = ?2 WHERE speaker_id = ?1",
        [from, into],
    )?;
    c.execute("DELETE FROM meeting_speakers WHERE id = ?1", [from])?;
    Ok(())
}

/// Stores the speaker of a "them" segment that was just written. `embedding` is the voice of the
/// utterance, None when there was too little of it. `speech_secs` is how much speech it holds.
fn label(
    c: &Connection,
    meeting_id: &str,
    segment_id: i64,
    embedding: Option<&[f32]>,
    speech_secs: f32,
) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    let known = clusters(&tx, meeting_id)?;
    let last = tx
        .query_row(
            "SELECT speaker_id FROM meeting_segments
             WHERE meeting_id = ?1 AND speaker_id IS NOT NULL AND id != ?2
             ORDER BY start_ms DESC LIMIT 1",
            params![meeting_id, segment_id],
            |r| r.get(0),
        )
        .optional()?;
    let centroids: Vec<(i64, Vec<f32>)> = known
        .iter()
        .filter(|k| k.samples > 0)
        .map(|k| (k.id, k.sum.clone()))
        .collect();
    let verdict = match embedding {
        Some(embedding) => decide(embedding, speech_secs, &centroids, last),
        None => Verdict::Attach(last),
    };
    let joined = match verdict {
        Verdict::Join(id) => id,
        Verdict::New => {
            let id = new_cluster(&tx, meeting_id)?;
            if centroids.is_empty() {
                // Short remarks made before anyone could be told apart: give them to the first voice.
                tx.execute(
                    "UPDATE meeting_segments SET speaker_id = ?2
                     WHERE meeting_id = ?1 AND speaker = 'them' AND speaker_id IS NULL",
                    params![meeting_id, id],
                )?;
            }
            id
        }
        Verdict::Attach(speaker) => {
            tx.execute(
                "UPDATE meeting_segments SET speaker_id = ?2 WHERE id = ?1",
                params![segment_id, speaker],
            )?;
            return tx.commit();
        }
    };
    let embedding = embedding.unwrap_or_default();
    tx.execute(
        "UPDATE meeting_segments SET speaker_id = ?2, embedding = ?3 WHERE id = ?1",
        params![segment_id, joined, to_blob(embedding)],
    )?;
    shift(&tx, &cluster(&tx, meeting_id, joined)?, embedding, 1, 1.0)?;
    name_from_voices(&tx, meeting_id, joined)?;
    tx.commit()
}

/// Links an unnamed cluster to the remembered voice it sounds like. When that voice already has
/// a cluster in this meeting, the two are one person and become one cluster.
fn name_from_voices(c: &Connection, meeting_id: &str, id: i64) -> rusqlite::Result<()> {
    let current = cluster(c, meeting_id, id)?;
    if current.voice_id.is_some() {
        return Ok(());
    }
    let voices: Vec<(i64, Vec<f32>)> = c
        .prepare("SELECT id, embedding FROM voices WHERE samples > 0")?
        .query_map([], |r| Ok((r.get(0)?, from_blob(&r.get::<_, Vec<u8>>(1)?))))?
        .collect::<rusqlite::Result<_>>()?;
    let Some(voice) = recognise(&current.sum, &voices) else {
        return Ok(());
    };
    let twin: Option<i64> = c
        .query_row(
            "SELECT id FROM meeting_speakers WHERE meeting_id = ?1 AND voice_id = ?2",
            params![meeting_id, voice],
            |r| r.get(0),
        )
        .optional()?;
    match twin {
        Some(twin) => merge(c, meeting_id, id, twin),
        None => c
            .execute(
                "UPDATE meeting_speakers SET voice_id = ?2 WHERE id = ?1",
                params![id, voice],
            )
            .map(drop),
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Speaker {
    id: i64,
    name: String,
    /// 1 for the first voice heard in the meeting, 2 for the next. Picks the colour.
    index: usize,
    /// The remembered voice behind the name. None for "Speaker 2".
    voice_id: Option<i64>,
}

/// The speakers of a meeting in order of first appearance.
pub fn roster(c: &Connection, meeting_id: &str) -> rusqlite::Result<Vec<Speaker>> {
    c.prepare(
        "SELECT k.id, v.name, k.voice_id FROM meeting_speakers k
         JOIN meeting_segments s ON s.speaker_id = k.id
         LEFT JOIN voices v ON v.id = k.voice_id
         WHERE k.meeting_id = ?1 GROUP BY k.id ORDER BY MIN(s.start_ms), k.id",
    )?
    .query_map([meeting_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<i64>>(2)?,
        ))
    })?
    .enumerate()
    .map(|(i, row)| {
        let (id, name, voice_id) = row?;
        Ok(Speaker {
            id,
            name: name.unwrap_or_else(|| i18n::speaker(i + 1)),
            index: i + 1,
            voice_id,
        })
    })
    .collect()
}

/// "Me", a speaker's name, or "Them" for lines nobody was told apart on.
pub fn display_name(roster: &[Speaker], speaker: &str, speaker_id: Option<i64>) -> String {
    if speaker == "me" {
        return i18n::me().into();
    }
    roster
        .iter()
        .find(|s| Some(s.id) == speaker_id)
        .map_or_else(|| i18n::them().into(), |s| s.name.clone())
}

/// Adds the speakers to the meeting the UI reads: `speakers`, `speakerModel`, and per segment
/// `speakerId` and `speakerName`.
pub fn annotate(
    c: &Connection,
    meeting_id: &str,
    meeting: &mut Value,
    model_installed: bool,
) -> rusqlite::Result<()> {
    let roster = roster(c, meeting_id)?;
    let ids: HashMap<i64, Option<i64>> = c
        .prepare("SELECT id, speaker_id FROM meeting_segments WHERE meeting_id = ?1")?
        .query_map([meeting_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for segment in meeting["segments"].as_array_mut().into_iter().flatten() {
        let speaker_id = segment["id"]
            .as_i64()
            .and_then(|id| ids.get(&id).copied().flatten());
        let name = display_name(
            &roster,
            segment["speaker"].as_str().unwrap_or(""),
            speaker_id,
        );
        segment["speakerId"] = json!(speaker_id);
        segment["speakerName"] = json!(name);
    }
    meeting["speakers"] = json!(roster);
    meeting["speakerModel"] = json!(model_installed);
    Ok(())
}

/// Collapses whitespace: names are compared and shown in this form.
fn tidy(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Labels Verzäll shows by itself. A voice with such a name could not be told from them.
fn reserved(name: &str) -> bool {
    i18n::is_label(&name.to_lowercase())
}

fn voice_named(c: &Connection, name: &str) -> rusqlite::Result<Option<i64>> {
    c.query_row("SELECT id FROM voices WHERE name = ?1", [name], |r| {
        r.get(0)
    })
    .optional()
}

#[derive(Debug, PartialEq)]
enum Renamed {
    Done,
    /// Nothing changed: the name is empty or one of Verzäll's own labels.
    Refused,
}

/// Names a speaker of a meeting. A name another speaker of the meeting already shows (also
/// "Speaker 2") merges the two. Any other name is a remembered voice, created when new.
fn rename(
    c: &Connection,
    meeting_id: &str,
    speaker_id: i64,
    name: &str,
) -> rusqlite::Result<Renamed> {
    let tx = c.unchecked_transaction()?;
    let name = tidy(name);
    let roster = roster(&tx, meeting_id)?;
    let shown = roster
        .iter()
        .find(|s| s.name.to_lowercase() == name.to_lowercase());
    if let Some(other) = shown {
        if other.id != speaker_id {
            merge(&tx, meeting_id, speaker_id, other.id)?;
            // Calling someone by a name vouches for it: the whole cluster now counts for the voice.
            enroll(&tx, meeting_id, other.id, other.voice_id)?;
        }
        tx.commit()?;
        return Ok(Renamed::Done);
    }
    if name.is_empty() || reserved(&name) {
        return Ok(Renamed::Refused);
    }
    let current = cluster(&tx, meeting_id, speaker_id)?;
    let target = voice_named(&tx, &name)?;
    if let (None, Some(voice), true) = (target, current.voice_id, current.enrolled) {
        // The voice was only ever named here: this corrects its name, everywhere.
        let only_source: bool = tx.query_row(
            "SELECT samples = ?2 AND NOT EXISTS
               (SELECT 1 FROM meeting_speakers WHERE voice_id = ?1 AND enrolled AND id != ?3)
             FROM voices WHERE id = ?1",
            params![voice, current.samples, current.id],
            |r| r.get(0),
        )?;
        if only_source {
            tx.execute(
                "UPDATE voices SET name = ?2 WHERE id = ?1",
                params![voice, name],
            )?;
            tx.commit()?;
            return Ok(Renamed::Done);
        }
    }
    unlink(&tx, &current)?;
    let voice = match target {
        Some(id) => id,
        None => {
            tx.execute(
                "INSERT INTO voices (name, embedding, created_at) VALUES (?1, x'', ?2)",
                params![name, chrono::Utc::now().timestamp_millis()],
            )?;
            tx.last_insert_rowid()
        }
    };
    enroll(&tx, meeting_id, speaker_id, Some(voice))?;
    tx.commit()?;
    Ok(Renamed::Done)
}

/// Links a cluster to `voice` as vouched for by the user, adding its utterances to the voice.
fn enroll(c: &Connection, meeting_id: &str, id: i64, voice: Option<i64>) -> rusqlite::Result<()> {
    let current = cluster(c, meeting_id, id)?;
    let Some(voice) = voice else {
        return Ok(());
    };
    if current.enrolled && current.voice_id == Some(voice) {
        return Ok(());
    }
    c.execute(
        "UPDATE meeting_speakers SET voice_id = ?2, enrolled = 1 WHERE id = ?1",
        params![id, voice],
    )?;
    shift_voice(c, voice, &current.sum, current.samples, 1.0)
}

/// Removes a remembered voice. Its clusters stay, without a name.
fn forget(c: &Connection, voice_id: i64) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute(
        "UPDATE meeting_speakers SET voice_id = NULL, enrolled = 0 WHERE voice_id = ?1",
        [voice_id],
    )?;
    tx.execute("DELETE FROM voices WHERE id = ?1", [voice_id])?;
    tx.commit()
}

/// Where a single line is moved to.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Me,
    /// A voice the clustering missed.
    New,
    #[serde(untagged)]
    Speaker(i64),
}

/// Gives one line to another speaker, taking its voice sample along.
fn reassign(c: &Connection, segment_id: i64, target: Target) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    let (meeting_id, from, embedding): (String, Option<i64>, Option<Vec<u8>>) = tx.query_row(
        "SELECT meeting_id, speaker_id, embedding FROM meeting_segments WHERE id = ?1",
        [segment_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let to = match target {
        Target::Me => None,
        Target::New => Some(new_cluster(&tx, &meeting_id)?),
        // Fails for a speaker of another meeting.
        Target::Speaker(id) => Some(cluster(&tx, &meeting_id, id)?.id),
    };
    let embedding = embedding.map(|bytes| from_blob(&bytes));
    if let (Some(from), Some(e)) = (from, &embedding) {
        shift(&tx, &cluster(&tx, &meeting_id, from)?, e, 1, -1.0)?;
    }
    if let (Some(to), Some(e)) = (to, &embedding) {
        shift(&tx, &cluster(&tx, &meeting_id, to)?, e, 1, 1.0)?;
    }
    tx.execute(
        "UPDATE meeting_segments SET speaker = ?2, speaker_id = ?3 WHERE id = ?1",
        params![segment_id, if to.is_some() { "them" } else { "me" }, to],
    )?;
    if let Some(from) = from.filter(|from| Some(*from) != to) {
        let emptied: bool = tx.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM meeting_segments WHERE speaker_id = ?1)",
            [from],
            |r| r.get(0),
        )?;
        if emptied {
            unlink(&tx, &cluster(&tx, &meeting_id, from)?)?;
            tx.execute("DELETE FROM meeting_speakers WHERE id = ?1", [from])?;
        }
    }
    tx.commit()
}

/// Labels the "them" utterances of one meeting while it is transcribed.
pub struct Diarizer {
    embedder: Embedder,
    meeting_id: String,
}

impl Diarizer {
    /// None when the speaker model is not installed: the meeting then stays "Me" and "Them".
    pub fn new(models: &Models, meeting_id: &str) -> Option<Self> {
        if !models.installed("speaker") {
            return None;
        }
        match Embedder::load(&models.path(SPEAKER_FILE)) {
            Ok(embedder) => Some(Self {
                embedder,
                meeting_id: meeting_id.into(),
            }),
            Err(e) => {
                log::error!("{e:#}");
                None
            }
        }
    }

    /// Finds the speaker of a "them" segment that was just stored.
    pub fn label(&mut self, db: &Db, segment_id: i64, samples: &[f32]) {
        let speech = trim_silence(samples);
        let speech_secs = speech.len() as f32 / SAMPLE_RATE as f32;
        let embedding = self.embedder.embed(speech).ok();
        let result = db.with(|c| {
            label(
                c,
                &self.meeting_id,
                segment_id,
                embedding.as_deref(),
                speech_secs,
            )
        });
        if let Err(e) = result {
            log::warn!("speaker of segment {segment_id}: {e:#}");
        }
    }

    /// The speaker an utterance still being spoken sounds like. Changes nothing.
    pub fn guess(&mut self, db: &Db, samples: &[f32]) -> Option<i64> {
        // The end is enough to tell who is speaking and keeps the cost flat as the utterance grows.
        let speech = trim_silence(samples);
        let recent = &speech[speech.len().saturating_sub(GUESS_SECS * SAMPLE_RATE)..];
        let embedding = self.embedder.embed(recent).ok()?;
        db.with(|c| clusters(c, &self.meeting_id))
            .ok()?
            .iter()
            .filter(|k| k.samples > 0)
            .map(|k| (cosine(&embedding, &k.sum), k.id))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|(similarity, _)| *similarity >= JOIN)
            .map(|(_, id)| id)
    }
}

// --- commands ---

type Res<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn changed(app: &AppHandle) {
    let _ = app.emit("meetings-changed", ());
    let _ = app.emit("voices-changed", ());
}

#[tauri::command]
pub fn speaker_rename(
    app: AppHandle,
    state: State<AppState>,
    meeting_id: String,
    speaker_id: i64,
    name: String,
) -> Res<()> {
    let renamed = state
        .db
        .with(|c| rename(c, &meeting_id, speaker_id, &name))
        .map_err(err)?;
    if renamed == Renamed::Refused {
        return Err(match tidy(&name).as_str() {
            "" => "Name is empty".into(),
            name => format!("Verzäll uses \"{name}\" as a label itself. Pick another name."),
        });
    }
    changed(&app);
    Ok(())
}

#[tauri::command]
pub fn segment_reassign(
    app: AppHandle,
    state: State<AppState>,
    segment_id: i64,
    target: Target,
) -> Res<()> {
    state
        .db
        .with(|c| reassign(c, segment_id, target))
        .map_err(err)?;
    changed(&app);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    id: i64,
    name: String,
    /// Utterances the voice was learned from. 0: named, but too little speech to recognise.
    samples: i64,
    /// Meetings the voice appears in.
    meetings: i64,
}

#[tauri::command]
pub fn voices_list(state: State<AppState>) -> Res<Vec<Voice>> {
    state
        .db
        .with(|c| {
            c.prepare(
                "SELECT v.id, v.name, v.samples,
                        (SELECT COUNT(*) FROM meeting_speakers k WHERE k.voice_id = v.id)
                 FROM voices v ORDER BY v.name",
            )?
            .query_map([], |r| {
                Ok(Voice {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    samples: r.get(2)?,
                    meetings: r.get(3)?,
                })
            })?
            .collect()
        })
        .map_err(err)
}

#[tauri::command]
pub fn voice_rename(app: AppHandle, state: State<AppState>, id: i64, name: String) -> Res<()> {
    let name = tidy(&name);
    if name.is_empty() {
        return Err(i18n::name_empty().into());
    }
    if reserved(&name) {
        return Err(i18n::name_reserved(&name));
    }
    let taken = state
        .db
        .with(|c| {
            if voice_named(c, &name)?.is_some_and(|other| other != id) {
                return Ok(true);
            }
            c.execute(
                "UPDATE voices SET name = ?2 WHERE id = ?1",
                params![id, name],
            )?;
            Ok(false)
        })
        .map_err(err)?;
    if taken {
        return Err(i18n::voice_taken(&name));
    }
    changed(&app);
    Ok(())
}

/// Forgets a voice. Its lines in past meetings go back to "Speaker 1", "Speaker 2".
#[tauri::command]
pub fn voice_delete(app: AppHandle, state: State<AppState>, id: i64) -> Res<()> {
    state.db.with(|c| forget(c, id)).map_err(err)?;
    changed(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn fbank_matches_kaldi() {
        // Reference: kaldi-native-fbank 1.21, Hamming window, dither 0, samples * 32768, 80 bins,
        // mean over time removed. Rows: frame, then bins 0, 1, 10, 40, 79.
        let signal: Vec<f32> = (0..2 * SAMPLE_RATE)
            .map(|i| {
                let tone = (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 16000.0).sin();
                let noise = ((i * 7919) % 2003) as f64 / 2003.0 - 0.5;
                (0.3 * tone + 0.2 * noise) as f32
            })
            .collect();
        let features = Fbank::new().compute(&signal);
        assert_eq!(features.len(), 198 * MEL_BINS);
        let reference = [
            (0, [-0.5377, -0.1554, -1.6739, 0.2677, 0.0269]),
            (100, [-1.0709, -0.3799, 0.003, 0.3508, 0.0377]),
            (197, [0.6846, 0.3009, 1.3271, -0.3141, -0.0324]),
        ];
        for (frame, expected) in reference {
            for (bin, want) in [0, 1, 10, 40, 79].into_iter().zip(expected) {
                let got = features[frame * MEL_BINS + bin];
                assert!(
                    (got - want).abs() < 2e-3,
                    "frame {frame} bin {bin}: {got} != {want}"
                );
            }
        }
        assert!(Fbank::new().compute(&signal[..FRAME_LEN - 1]).is_empty());
    }

    #[test]
    fn silence_around_speech_is_trimmed() {
        let mut samples = vec![0.0; 4800];
        samples.extend((0..16000).map(|i| (i as f32 * 0.3).sin() * 0.3));
        samples.extend((0..9600).map(|i| (i as f32 * 0.3).sin() * 0.001));
        assert_eq!(trim_silence(&samples).len(), 16000);
        assert!(trim_silence(&[0.0; 4000]).is_empty());
    }

    fn unit(v: [f32; 4]) -> Vec<f32> {
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / norm).collect()
    }

    // Three voices. `anna_again` is Anna on another day: cosine 0.8 to `anna`.
    fn anna() -> Vec<f32> {
        unit([1.0, 0.0, 0.0, 0.0])
    }
    fn anna_again() -> Vec<f32> {
        unit([0.8, 0.0, 0.0, 0.6])
    }
    fn ben() -> Vec<f32> {
        unit([0.0, 1.0, 0.0, 0.0])
    }
    fn cleo() -> Vec<f32> {
        unit([0.0, 0.0, 1.0, 0.0])
    }

    #[test]
    fn same_voice_joins_and_new_voice_splits() {
        let clusters = vec![(1, anna()), (2, ben())];
        assert_eq!(
            decide(&anna_again(), 5.0, &clusters, Some(2)),
            Verdict::Join(1)
        );
        assert_eq!(decide(&cleo(), 5.0, &clusters, Some(2)), Verdict::New);
        assert_eq!(decide(&anna(), 5.0, &[], None), Verdict::New);
        // A centroid is a sum: its length must not matter.
        let long = vec![(1, anna().iter().map(|x| x * 40.0).collect()), (2, ben())];
        assert_eq!(decide(&anna_again(), 5.0, &long, None), Verdict::Join(1));
    }

    #[test]
    fn short_utterance_attaches_and_never_founds_a_speaker() {
        let clusters = vec![(1, anna()), (2, ben())];
        let short = RELIABLE_SECS - 0.1;
        assert_eq!(
            decide(&anna_again(), short, &clusters, Some(2)),
            Verdict::Attach(Some(1))
        );
        // Far from everyone still goes to the closest, not to whoever spoke last.
        let nearly_ben = unit([0.0, 0.3, 1.0, 0.0]);
        assert_eq!(
            decide(&nearly_ben, short, &clusters, Some(1)),
            Verdict::Attach(Some(2))
        );
        assert_eq!(
            decide(&cleo(), short, &[], Some(2)),
            Verdict::Attach(Some(2))
        );
        assert_eq!(decide(&cleo(), short, &[], None), Verdict::Attach(None));
    }

    #[test]
    fn remembered_voice_needs_a_closer_match_than_a_cluster() {
        let voices = vec![(7, anna()), (8, ben())];
        assert_eq!(recognise(&anna_again(), &voices), Some(7));
        let between = unit([1.0, 0.0, 1.7, 0.0]);
        let similarity = cosine(&between, &anna());
        assert!((JOIN..RECOGNISE).contains(&similarity), "{similarity}");
        assert_eq!(recognise(&between, &voices), None);
        assert_eq!(recognise(&cleo(), &voices), None);
        assert_eq!(recognise(&anna(), &[]), None);
        // An embedding of another model matches nothing.
        assert_eq!(recognise(&anna(), &[(7, vec![1.0, 0.0])]), None);
    }

    fn db() -> Db {
        Db::open(Path::new(":memory:")).unwrap()
    }

    fn meeting(db: &Db, id: &str) {
        db.with(|c| {
            c.execute(
                "INSERT INTO meetings (id, title, started_at, status) VALUES (?1, ?1, 0, 'done')",
                [id],
            )
        })
        .unwrap();
    }

    /// Stores a line and labels it the way the transcription loop does. Returns the segment id.
    fn say(db: &Db, meeting_id: &str, start_ms: i64, voice: &[f32], secs: f32) -> i64 {
        hear(db, meeting_id, start_ms, Some(voice), secs)
    }

    fn hear(db: &Db, meeting_id: &str, start_ms: i64, voice: Option<&[f32]>, secs: f32) -> i64 {
        db.with(|c| {
            c.execute(
                "INSERT INTO meeting_segments (meeting_id, start_ms, end_ms, speaker, text) VALUES (?1, ?2, ?2, 'them', 'text')",
                params![meeting_id, start_ms],
            )?;
            let id = c.last_insert_rowid();
            label(c, meeting_id, id, voice, secs)?;
            Ok(id)
        })
        .unwrap()
    }

    fn names(db: &Db, meeting_id: &str) -> Vec<String> {
        db.with(|c| {
            let roster = roster(c, meeting_id)?;
            c.prepare("SELECT speaker, speaker_id FROM meeting_segments WHERE meeting_id = ?1 ORDER BY start_ms")?
                .query_map([meeting_id], |r| {
                    Ok(display_name(&roster, &r.get::<_, String>(0)?, r.get(1)?))
                })?
                .collect()
        })
        .unwrap()
    }

    fn speaker_of(db: &Db, segment_id: i64) -> i64 {
        db.with(|c| {
            c.query_row(
                "SELECT speaker_id FROM meeting_segments WHERE id = ?1",
                [segment_id],
                |r| r.get(0),
            )
        })
        .unwrap()
    }

    /// (name, samples, embedding) of every remembered voice.
    fn voices(db: &Db) -> Vec<(String, i64, Vec<f32>)> {
        db.with(|c| {
            c.prepare("SELECT name, samples, embedding FROM voices ORDER BY id")?
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, from_blob(&r.get::<_, Vec<u8>>(2)?)))
                })?
                .collect()
        })
        .unwrap()
    }

    fn name(db: &Db, meeting_id: &str, speaker_id: i64, name: &str) -> Renamed {
        db.with(|c| rename(c, meeting_id, speaker_id, name))
            .unwrap()
    }

    fn close(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    #[test]
    fn speakers_are_numbered_by_first_appearance() {
        let db = db();
        meeting(&db, "m");
        say(&db, "m", 0, &ben(), 0.5); // too short to found a speaker
        say(&db, "m", 1000, &anna(), 5.0);
        say(&db, "m", 2000, &ben(), 5.0);
        say(&db, "m", 3000, &anna_again(), 5.0);
        say(&db, "m", 4000, &unit([0.0, 0.3, 1.0, 0.0]), 0.5); // unlike both: the closer one
        db.with(|c| {
            c.execute(
                "INSERT INTO meeting_segments (meeting_id, start_ms, end_ms, speaker, text) VALUES ('m', 5000, 5000, 'me', 'text')",
                [],
            )
        })
        .unwrap();
        assert_eq!(
            names(&db, "m"),
            [
                "Speaker 1",
                "Speaker 1",
                "Speaker 2",
                "Speaker 1",
                "Speaker 2",
                "Me"
            ]
        );
        // Only the long utterances count towards a speaker's embedding.
        let samples: Vec<i64> = db
            .with(|c| clusters(c, "m"))
            .unwrap()
            .iter()
            .map(|k| k.samples)
            .collect();
        assert_eq!(samples, [2, 1]);
    }

    #[test]
    fn named_voice_is_recognised_in_a_later_meeting() {
        let db = db();
        meeting(&db, "first");
        let line = say(&db, "first", 0, &anna(), 5.0);
        say(&db, "first", 1000, &ben(), 5.0);
        assert_eq!(
            name(&db, "first", speaker_of(&db, line), " Anna "),
            Renamed::Done
        );
        assert_eq!(names(&db, "first"), ["Anna", "Speaker 2"]);
        assert!(close(&voices(&db)[0].2, &anna()));

        meeting(&db, "second");
        say(&db, "second", 0, &cleo(), 5.0);
        let again = say(&db, "second", 1000, &anna_again(), 5.0);
        say(&db, "second", 2000, &ben(), 5.0);
        assert_eq!(names(&db, "second"), ["Speaker 1", "Anna", "Speaker 3"]);
        // Recognising is not vouching: the remembered voice is unchanged.
        assert_eq!(voices(&db)[0].1, 1);
        // The user confirming it is: now both days count.
        assert_eq!(
            name(&db, "second", speaker_of(&db, again), "anna"),
            Renamed::Done
        );
        assert_eq!(voices(&db)[0].1, 1, "same name, nothing to do");
        let ben_line = say(&db, "second", 3000, &ben(), 5.0);
        assert_eq!(
            name(&db, "second", speaker_of(&db, ben_line), "Anna"),
            Renamed::Done
        );
        assert_eq!(names(&db, "second"), ["Speaker 1", "Anna", "Anna", "Anna"]);
        assert_eq!(voices(&db)[0].1, 4);
    }

    #[test]
    fn a_wrong_match_is_corrected_without_spoiling_the_voice() {
        let db = db();
        meeting(&db, "first");
        let line = say(&db, "first", 0, &anna(), 5.0);
        name(&db, "first", speaker_of(&db, line), "Anna");
        meeting(&db, "second");
        let other = say(&db, "second", 0, &anna_again(), 5.0);
        assert_eq!(names(&db, "second"), ["Anna"]);
        // It was someone else: only this meeting changes.
        name(&db, "second", speaker_of(&db, other), "Dora");
        assert_eq!(names(&db, "second"), ["Dora"]);
        assert_eq!(names(&db, "first"), ["Anna"]);
        let voices = voices(&db);
        assert_eq!(voices.len(), 2);
        assert!(close(&voices[0].2, &anna()) && voices[0].1 == 1);
        assert!(close(&voices[1].2, &anna_again()) && voices[1].1 == 1);
    }

    #[test]
    fn renaming_the_only_source_renames_the_voice_everywhere() {
        let db = db();
        meeting(&db, "first");
        let line = say(&db, "first", 0, &anna(), 5.0);
        name(&db, "first", speaker_of(&db, line), "Ana");
        meeting(&db, "second");
        say(&db, "second", 0, &anna_again(), 5.0);
        name(&db, "first", speaker_of(&db, line), "Anna");
        assert_eq!(names(&db, "first"), ["Anna"]);
        assert_eq!(names(&db, "second"), ["Anna"]);
        assert_eq!(voices(&db).len(), 1);
    }

    #[test]
    fn renaming_to_a_name_in_use_merges() {
        let db = db();
        meeting(&db, "m");
        let a = say(&db, "m", 0, &anna(), 5.0);
        let b = say(&db, "m", 1000, &ben(), 5.0);
        let c = say(&db, "m", 2000, &cleo(), 5.0);
        // Unnamed into unnamed, by the label on screen.
        assert_eq!(
            name(&db, "m", speaker_of(&db, c), "speaker 1"),
            Renamed::Done
        );
        assert_eq!(names(&db, "m"), ["Speaker 1", "Speaker 2", "Speaker 1"]);
        name(&db, "m", speaker_of(&db, a), "Anna");
        name(&db, "m", speaker_of(&db, b), "Anna");
        assert_eq!(names(&db, "m"), ["Anna", "Anna", "Anna"]);
        let clusters = db.with(|c| clusters(c, "m")).unwrap();
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].samples, 3);
        let voices = voices(&db);
        assert_eq!((voices.len(), voices[0].1), (1, 3));
        assert!(close(&voices[0].2, &clusters[0].sum));
    }

    #[test]
    fn own_labels_are_not_names() {
        let db = db();
        meeting(&db, "m");
        let a = say(&db, "m", 0, &anna(), 5.0);
        for refused in ["", "  ", "Me", "them", "Speaker 9"] {
            assert_eq!(
                name(&db, "m", speaker_of(&db, a), refused),
                Renamed::Refused
            );
        }
        assert_eq!(names(&db, "m"), ["Speaker 1"]);
        assert!(voices(&db).is_empty());
    }

    #[test]
    fn one_line_moves_with_its_voice_sample() {
        let db = db();
        meeting(&db, "m");
        let a = say(&db, "m", 0, &anna(), 5.0);
        let b = say(&db, "m", 1000, &ben(), 5.0);
        let stray = say(&db, "m", 2000, &anna_again(), 5.0);
        name(&db, "m", speaker_of(&db, a), "Anna");
        assert_eq!(voices(&db)[0].1, 2);
        let move_to = |target| db.with(|c| reassign(c, stray, target)).unwrap();

        move_to(Target::Speaker(speaker_of(&db, b)));
        assert_eq!(names(&db, "m"), ["Anna", "Speaker 2", "Speaker 2"]);
        let voice = voices(&db).remove(0);
        assert!(
            voice.1 == 1 && close(&voice.2, &anna()),
            "sample left the voice"
        );

        move_to(Target::New);
        assert_eq!(names(&db, "m"), ["Anna", "Speaker 2", "Speaker 3"]);
        move_to(Target::Me);
        assert_eq!(names(&db, "m"), ["Anna", "Speaker 2", "Me"]);
        assert_eq!(
            db.with(|c| clusters(c, "m")).unwrap().len(),
            2,
            "emptied speaker is gone"
        );

        move_to(Target::Speaker(speaker_of(&db, a)));
        assert_eq!(names(&db, "m"), ["Anna", "Speaker 2", "Anna"]);
        assert_eq!(voices(&db)[0].1, 2);

        meeting(&db, "other");
        let elsewhere = say(&db, "other", 0, &cleo(), 5.0);
        let foreign = Target::Speaker(speaker_of(&db, elsewhere));
        assert!(db.with(|c| reassign(c, stray, foreign)).is_err());
    }

    #[test]
    fn moving_the_last_line_away_forgets_an_unvouched_voice() {
        let db = db();
        meeting(&db, "m");
        let a = say(&db, "m", 0, &anna(), 5.0);
        let b = say(&db, "m", 1000, &ben(), 5.0);
        name(&db, "m", speaker_of(&db, b), "Ben");
        let first = Target::Speaker(speaker_of(&db, a));
        db.with(|c| reassign(c, b, first)).unwrap();
        assert_eq!(names(&db, "m"), ["Speaker 1", "Speaker 1"]);
        assert!(voices(&db).is_empty());
    }

    #[test]
    fn deleting_meetings_and_voices() {
        let db = db();
        meeting(&db, "first");
        let a = say(&db, "first", 0, &anna(), 5.0);
        name(&db, "first", speaker_of(&db, a), "Anna");
        meeting(&db, "second");
        say(&db, "second", 0, &anna_again(), 5.0);
        // The voice outlives the meeting it was named in.
        db.with(|c| c.execute("DELETE FROM meetings WHERE id = 'first'", []))
            .unwrap();
        assert_eq!(voices(&db)[0].1, 1);
        assert_eq!(names(&db, "second"), ["Anna"]);
        db.with(|c| forget(c, 1)).unwrap();
        assert_eq!(names(&db, "second"), ["Speaker 1"]);
        assert!(voices(&db).is_empty());
    }

    #[test]
    fn transcript_json_gets_names() {
        let db = db();
        meeting(&db, "m");
        let a = say(&db, "m", 0, &anna(), 5.0);
        let b = say(&db, "m", 1000, &ben(), 5.0);
        name(&db, "m", speaker_of(&db, b), "Ben");
        let mut meeting = json!({ "segments": [
            { "id": a, "speaker": "them" }, { "id": b, "speaker": "them" }, { "id": 99, "speaker": "me" },
        ] });
        db.with(|c| annotate(c, "m", &mut meeting, true)).unwrap();
        assert_eq!(meeting["segments"][0]["speakerName"], "Speaker 1");
        assert_eq!(meeting["segments"][1]["speakerName"], "Ben");
        assert_eq!(meeting["segments"][1]["speakerId"], speaker_of(&db, b));
        assert_eq!(meeting["segments"][2]["speakerName"], "Me");
        assert_eq!(meeting["segments"][2]["speakerId"], Value::Null);
        assert_eq!(meeting["speakers"][1]["name"], "Ben");
        assert_eq!(meeting["speakers"][1]["index"], 2);
        assert_eq!(meeting["speakerModel"], true);
        let target: Target = serde_json::from_value(json!(5)).unwrap();
        assert_eq!(target, Target::Speaker(5));
        assert_eq!(
            serde_json::from_value::<Target>(json!("me")).unwrap(),
            Target::Me
        );
        assert_eq!(
            serde_json::from_value::<Target>(json!("new")).unwrap(),
            Target::New
        );
    }

    /// Deterministic stand-in for a random number generator.
    struct Lcg(u64);
    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n
        }
    }

    fn percentile(sorted: &[f32], p: f32) -> f32 {
        sorted[((sorted.len() - 1) as f32 * p / 100.0).round() as usize]
    }

    fn sorted(mut v: Vec<f32>) -> Vec<f32> {
        v.sort_by(f32::total_cmp);
        v
    }

    /// Equal error rate of a same/different decision, and the threshold where it is reached.
    fn eer(same: &[f32], different: &[f32]) -> (f32, f32) {
        (0..=100)
            .map(|i| i as f32 / 100.0)
            .map(|t| {
                let miss = same.iter().filter(|s| **s < t).count() as f32 / same.len() as f32;
                let alarm =
                    different.iter().filter(|s| **s >= t).count() as f32 / different.len() as f32;
                ((miss - alarm).abs(), (miss + alarm) / 2.0, t)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, rate, t)| (rate * 100.0, t))
            .unwrap()
    }

    /// The real model on real voices: similarity of same and different speakers by amount of
    /// speech, cost per utterance, then whole meetings through `label`. The thresholds at the top
    /// of this file come from its output. Needs the model and recordings of several people:
    ///   VERZAELL_SPEAKER_MODEL=<the .onnx file>
    ///   VERZAELL_VOICES=<folder with one folder of 16 kHz mono 16-bit WAVs per person, 14 or more each>
    ///   cargo test --lib real_voices -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_voices() {
        const ENROL: usize = 6;
        const PROBES: usize = 8;
        let mut embedder = Embedder::load(Path::new(
            &std::env::var("VERZAELL_SPEAKER_MODEL").expect("VERZAELL_SPEAKER_MODEL"),
        ))
        .unwrap();
        let mut folders: Vec<_> =
            std::fs::read_dir(std::env::var("VERZAELL_VOICES").expect("VERZAELL_VOICES"))
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.is_dir())
                .collect();
        folders.sort();
        let people: Vec<Vec<Vec<f32>>> = folders
            .iter()
            .map(|folder| {
                let mut files: Vec<_> = std::fs::read_dir(folder)
                    .unwrap()
                    .map(|e| e.unwrap().path())
                    .collect();
                files.sort();
                // Spread over the folder: neighbours are often one recording session.
                let step = (files.len() / (ENROL + PROBES)).max(1);
                files
                    .iter()
                    .step_by(step)
                    .take(ENROL + PROBES)
                    .map(|f| audio::read_wav(f).unwrap())
                    .collect()
            })
            .filter(|wavs: &Vec<Vec<f32>>| wavs.len() == ENROL + PROBES)
            .collect();
        println!(
            "{} people, {} recordings each",
            people.len(),
            ENROL + PROBES
        );
        assert!(people.len() >= 6);

        for secs in [3, 10, 28] {
            let audio: Vec<f32> = people[0]
                .iter()
                .flatten()
                .copied()
                .cycle()
                .take(secs * SAMPLE_RATE)
                .collect();
            embedder.embed(&audio).unwrap();
            let started = std::time::Instant::now();
            for _ in 0..5 {
                embedder.fbank.compute(&audio);
            }
            let features = started.elapsed() / 5;
            let started = std::time::Instant::now();
            for _ in 0..5 {
                embedder.embed(&audio).unwrap();
            }
            println!(
                "cost of {secs:>2} s of speech: {:?} in all, of which features {features:?}",
                started.elapsed() / 5
            );
        }

        // An utterance as the segmenter hands it over: the speech with silence on both sides.
        let utterance = |wav: &[f32], secs: f32| -> Vec<f32> {
            let n = ((secs * SAMPLE_RATE as f32) as usize).min(wav.len());
            let from = (wav.len() - n) / 2;
            let mut padded = vec![0.0; SAMPLE_RATE * 3 / 10];
            padded.extend_from_slice(&wav[from..from + n]);
            padded.extend(vec![0.0; SAMPLE_RATE * 6 / 10]);
            padded
        };
        let add = |sum: &mut Vec<f32>, e: &[f32]| accumulate(sum, e, 1.0);
        let prints: Vec<Vec<f32>> = people
            .iter()
            .map(|wavs| {
                let mut sum = Vec::new();
                for wav in &wavs[..ENROL] {
                    add(&mut sum, &embedder.embed(trim_silence(wav)).unwrap());
                }
                sum
            })
            .collect();

        const LENGTHS: [f32; 7] = [0.6, 1.0, 1.5, 2.0, 3.0, 5.0, 30.0];
        // probes[length][person][recording] = (embedding if there was enough speech, its seconds)
        type Probe = (Option<Vec<f32>>, f32);
        let mut probes: Vec<Vec<Vec<Probe>>> = Vec::new();
        for secs in LENGTHS {
            let mut untrimmed_same = Vec::new();
            let per_person: Vec<Vec<Probe>> = people
                .iter()
                .enumerate()
                .map(|(p, wavs)| {
                    wavs[ENROL..]
                        .iter()
                        .map(|wav| {
                            let padded = utterance(wav, secs);
                            untrimmed_same
                                .push(cosine(&embedder.embed(&padded).unwrap(), &prints[p]));
                            let speech = trim_silence(&padded);
                            (
                                embedder.embed(speech).ok(),
                                speech.len() as f32 / SAMPLE_RATE as f32,
                            )
                        })
                        .collect()
                })
                .collect();
            let (mut same, mut different, mut nearest) = (Vec::new(), Vec::new(), Vec::new());
            let (mut pair_same, mut pair_different) = (Vec::new(), Vec::new());
            for (p, own) in per_person.iter().enumerate() {
                for (i, (e, _)) in own.iter().enumerate() {
                    let Some(e) = e else { continue };
                    same.push(cosine(e, &prints[p]));
                    let others = prints
                        .iter()
                        .enumerate()
                        .filter(|(q, _)| *q != p)
                        .map(|(_, print)| cosine(e, print));
                    different.extend(others.clone());
                    nearest.push(others.fold(f32::MIN, f32::max));
                    pair_same.extend(
                        own[i + 1..]
                            .iter()
                            .filter_map(|(o, _)| Some(cosine(e, o.as_ref()?))),
                    );
                    for other in &per_person[p + 1..] {
                        pair_different.extend(
                            other
                                .iter()
                                .filter_map(|(o, _)| Some(cosine(e, o.as_ref()?))),
                        );
                    }
                }
            }
            let (same, different, nearest) = (sorted(same), sorted(different), sorted(nearest));
            let (pair_same, pair_different) = (sorted(pair_same), sorted(pair_different));
            let untrimmed_same = sorted(untrimmed_same);
            let (rate, at) = eer(&same, &different);
            let (pair_rate, pair_at) = eer(&pair_same, &pair_different);
            println!(
                "{secs:>4} s vs voice of 6 recordings: EER {rate:.2}% at {at:.2} | same p1 {:.2} p5 {:.2} p50 {:.2} (silence kept: p5 {:.2} p50 {:.2}) | other p50 {:.2} p99 {:.2} max {:.2} | closest other p50 {:.2} p95 {:.2} max {:.2} || vs one utterance of the same length: EER {pair_rate:.2}% at {pair_at:.2}, same p5 {:.2} p50 {:.2}, other p99 {:.2} max {:.2}",
                percentile(&same, 1.0), percentile(&same, 5.0), percentile(&same, 50.0),
                percentile(&untrimmed_same, 5.0), percentile(&untrimmed_same, 50.0),
                percentile(&different, 50.0), percentile(&different, 99.0), percentile(&different, 100.0),
                percentile(&nearest, 50.0), percentile(&nearest, 95.0), percentile(&nearest, 100.0),
                percentile(&pair_same, 5.0), percentile(&pair_same, 50.0),
                percentile(&pair_different, 99.0), percentile(&pair_different, 100.0),
            );
            probes.push(per_person);
        }

        // Meetings: 2 to 6 people take turns with utterances of mixed length.
        let mut rng = Lcg(7);
        let turns = |rng: &mut Lcg, cast: &[usize]| -> Vec<(usize, usize, usize)> {
            (0..cast.len() * PROBES)
                .map(|_| {
                    (
                        cast[rng.below(cast.len())],
                        rng.below(LENGTHS.len()),
                        rng.below(PROBES),
                    )
                })
                .collect()
        };
        let run = |db: &Db, id: &str, script: &[(usize, usize, usize)]| {
            meeting(db, id);
            for (i, (person, length, recording)) in script.iter().enumerate() {
                let (embedding, secs) = &probes[*length][*person][*recording];
                hear(db, id, i as i64 * 1000, embedding.as_deref(), *secs);
            }
        };
        let (mut lines, mut pure, mut exact, mut extra, mut fewer) = (0, 0, 0, 0, 0);
        const MEETINGS: usize = 60;
        for trial in 0..MEETINGS {
            let size = 2 + trial % 5;
            let mut cast = Vec::new();
            while cast.len() < size {
                let person = rng.below(people.len());
                if !cast.contains(&person) {
                    cast.push(person);
                }
            }
            let db = db();
            let script = turns(&mut rng, &cast);
            run(&db, "m", &script);
            let labelled: Vec<(usize, i64)> = db
                .with(|c| {
                    c.prepare("SELECT speaker_id FROM meeting_segments ORDER BY start_ms")?
                        .query_map([], |r| r.get::<_, Option<i64>>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .unwrap()
                .into_iter()
                .zip(&script)
                .filter_map(|(speaker, (person, _, _))| speaker.map(|s| (*person, s)))
                .collect();
            let mut by_cluster: HashMap<i64, HashMap<usize, usize>> = HashMap::new();
            for (person, speaker) in &labelled {
                *by_cluster
                    .entry(*speaker)
                    .or_default()
                    .entry(*person)
                    .or_default() += 1;
            }
            lines += script.len();
            pure += by_cluster
                .values()
                .map(|people| people.values().max().unwrap())
                .sum::<usize>();
            let heard = cast
                .iter()
                .filter(|p| script.iter().any(|(q, _, _)| q == *p))
                .count();
            match by_cluster.len().cmp(&heard) {
                std::cmp::Ordering::Equal => exact += 1,
                std::cmp::Ordering::Greater => extra += 1,
                std::cmp::Ordering::Less => fewer += 1,
            }
        }
        let purity = pure as f32 / lines as f32;
        println!("{MEETINGS} meetings, {lines} lines: {:.1}% of lines with the right speaker, speaker count exact in {exact}, too many in {extra}, too few in {fewer}", purity * 100.0);

        // Recognition: half the people are named in one meeting, then everyone meets again.
        let db = db();
        let known = people.len() / 2;
        meeting(&db, "enrol");
        for (person, wavs) in people.iter().enumerate().take(known) {
            for (i, wav) in wavs[..3].iter().enumerate() {
                let speech = trim_silence(wav);
                let embedding = embedder.embed(speech).unwrap();
                say(
                    &db,
                    "enrol",
                    (person * 10 + i) as i64 * 1000,
                    &embedding,
                    speech.len() as f32 / SAMPLE_RATE as f32,
                );
            }
        }
        // Name every cluster after the person most of its lines belong to.
        let enrolled: Vec<(i64, usize)> = db
            .with(|c| {
                c.prepare("SELECT speaker_id, MIN(start_ms) / 10000 FROM meeting_segments GROUP BY speaker_id")?
                    .query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize)))?
                    .collect()
            })
            .unwrap();
        for (speaker, person) in &enrolled {
            name(&db, "enrol", *speaker, &format!("Person {person}"));
        }
        let (mut right, mut unnamed, mut wrong, mut stranger_named, mut stranger_lines) =
            (0, 0, 0, 0, 0);
        for trial in 0..MEETINGS {
            let id = format!("later {trial}");
            let mut cast = Vec::new();
            while cast.len() < 4 {
                let person = rng.below(people.len());
                if !cast.contains(&person) {
                    cast.push(person);
                }
            }
            let script = turns(&mut rng, &cast);
            run(&db, &id, &script);
            let shown = names(&db, &id);
            for ((person, _, _), shown) in script.iter().zip(&shown) {
                let named = shown.starts_with("Person ");
                if *person >= known {
                    stranger_lines += 1;
                    stranger_named += named as usize;
                } else if *shown == format!("Person {person}") {
                    right += 1;
                } else if named {
                    wrong += 1;
                } else {
                    unnamed += 1;
                }
            }
        }
        println!("{MEETINGS} later meetings: lines of named people: {right} with the right name, {unnamed} without a name, {wrong} with a wrong name; lines of strangers: {stranger_named} of {stranger_lines} given a name");
        // Most of what is wrong: remarks under `RELIABLE_SECS` by someone with no speaker yet.
        assert!(purity > 0.88, "{purity}");
        let misnamed = wrong + stranger_named;
        assert!(
            misnamed * 12 < right + unnamed + wrong + stranger_lines,
            "wrong names"
        );
        assert!(right > unnamed * 4, "named voices are rarely recognised");
    }
}
