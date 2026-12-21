use anyhow::Result;
use parking_lot::Mutex;
use rusqlite::Connection;
use std::path::Path;

pub struct Db(Mutex<Connection>);

/// Append only. Index + 1 = schema version stored in `PRAGMA user_version`.
const MIGRATIONS: &[&str] = &[
    r#"
    CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE history (
        id TEXT PRIMARY KEY,
        ts INTEGER NOT NULL,
        raw_text TEXT NOT NULL,
        text TEXT NOT NULL,
        app TEXT NOT NULL DEFAULT '',
        window_title TEXT NOT NULL DEFAULT '',
        duration_ms INTEGER NOT NULL,
        num_words INTEGER NOT NULL,
        style_id TEXT NOT NULL DEFAULT 'raw',
        engine TEXT NOT NULL,
        language TEXT NOT NULL DEFAULT '',
        stt_ms INTEGER NOT NULL DEFAULT 0,
        llm_ms INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX history_ts ON history(ts);
    CREATE INDEX history_app ON history(app);
    CREATE TABLE dictionary (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        phrase TEXT NOT NULL UNIQUE,
        replacement TEXT
    );
    CREATE TABLE styles (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        prompt TEXT NOT NULL,
        builtin INTEGER NOT NULL DEFAULT 0,
        sort INTEGER NOT NULL DEFAULT 100
    );
    INSERT INTO styles (id, name, prompt, builtin, sort) VALUES
      ('raw', 'Raw', '', 1, 0),
      ('clean', 'Clean', 'Remove filler words (um, uh, like, you know), false starts and repetitions. Fix punctuation, capitalization and obvious speech recognition mistakes. When the speaker corrects themselves, keep only the corrected version. Change nothing else.', 1, 1),
      ('formal', 'Formal', 'Rewrite in a professional, formal tone suitable for business communication. Use complete sentences and correct grammar. Remove filler words.', 1, 2),
      ('casual', 'Casual', 'Rewrite in a relaxed, friendly tone as in a chat message to a colleague. Keep it short and natural. Remove filler words.', 1, 3),
      ('concise', 'Concise', 'Rewrite as briefly as possible while keeping every fact and request. Remove filler words and redundancy.', 1, 4),
      ('bullets', 'Bullet points', 'Rewrite as a short list of bullet points, one idea per line, each line starting with "- ".', 1, 5);
    CREATE TABLE meetings (
        id TEXT PRIMARY KEY,
        title TEXT NOT NULL,
        app TEXT NOT NULL DEFAULT '',
        started_at INTEGER NOT NULL,
        ended_at INTEGER,
        summary TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT 'recording'
    );
    CREATE TABLE meeting_segments (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
        start_ms INTEGER NOT NULL,
        end_ms INTEGER NOT NULL,
        speaker TEXT NOT NULL,
        text TEXT NOT NULL
    );
    CREATE INDEX meeting_segments_meeting ON meeting_segments(meeting_id, start_ms);
    "#,
    r#"
    -- A voice the user named. `embedding`: sum of the unit embeddings (f32 LE) of the clusters
    -- enrolled in it, `samples`: how many utterances that is.
    CREATE TABLE voices (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        embedding BLOB NOT NULL,
        samples INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL
    );
    -- One voice within one meeting. Unnamed ("Speaker 2") until linked to a voice.
    -- `enrolled`: the user named it by hand, so its embedding is part of the voice's.
    CREATE TABLE meeting_speakers (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
        voice_id INTEGER REFERENCES voices(id) ON DELETE SET NULL,
        enrolled INTEGER NOT NULL DEFAULT 0,
        embedding BLOB NOT NULL,
        samples INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX meeting_speakers_meeting ON meeting_speakers(meeting_id);
    CREATE UNIQUE INDEX meeting_speakers_voice ON meeting_speakers(meeting_id, voice_id) WHERE voice_id IS NOT NULL;
    -- `speaker` stays 'me' or 'them'. `speaker_id` says which of them, NULL when not told apart.
    -- `embedding` is set on the utterances that count towards their speaker's embedding.
    ALTER TABLE meeting_segments ADD COLUMN speaker_id INTEGER REFERENCES meeting_speakers(id) ON DELETE SET NULL;
    ALTER TABLE meeting_segments ADD COLUMN embedding BLOB;
    CREATE INDEX meeting_segments_speaker ON meeting_segments(speaker_id);
    "#,
];

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)?;
            tx.commit()?;
        }
        // A crash mid-meeting leaves rows stuck in a live state.
        conn.execute(
            "UPDATE meetings SET status = 'done', ended_at = COALESCE(ended_at, started_at) WHERE status != 'done'",
            [],
        )?;
        Ok(Self(Mutex::new(conn)))
    }

    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        Ok(f(&self.0.lock())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(db: &Db) -> i64 {
        db.with(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0)))
            .unwrap()
    }

    #[test]
    fn fresh_database_gets_every_migration() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        assert_eq!(version(&db), MIGRATIONS.len() as i64);
        db.with(|c| {
            c.execute(
                "INSERT INTO voices (name, embedding, created_at) VALUES ('Anna', x'', 0)",
                [],
            )
        })
        .unwrap();
        let duplicate = db.with(|c| {
            c.execute(
                "INSERT INTO voices (name, embedding, created_at) VALUES ('ANNA', x'', 0)",
                [],
            )
        });
        assert!(
            duplicate.is_err(),
            "voice names are unique whatever the case"
        );
    }

    #[test]
    fn version_1_database_keeps_its_meetings() {
        let path = std::env::temp_dir().join(format!("verzaell-migrate-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute_batch(
                "INSERT INTO meetings (id, title, started_at, status) VALUES ('m', 'Old', 1, 'done');
                 INSERT INTO meeting_segments (meeting_id, start_ms, end_ms, speaker, text) VALUES ('m', 0, 9, 'them', 'hello');",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(version(&db), MIGRATIONS.len() as i64);
        let row: (String, String, Option<i64>, Option<Vec<u8>>) = db
            .with(|c| {
                c.query_row(
                    "SELECT speaker, text, speaker_id, embedding FROM meeting_segments",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
            })
            .unwrap();
        assert_eq!(row, ("them".into(), "hello".into(), None, None));
        // Opening again changes nothing.
        drop(db);
        assert_eq!(version(&Db::open(&path).unwrap()), MIGRATIONS.len() as i64);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }
}
