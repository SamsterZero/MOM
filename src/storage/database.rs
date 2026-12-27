use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::core::logging;
use crate::storage::settings::RetentionPolicy;

pub const TRANSCRIPT_FILENAMES: &[&str] = &[
    "transcript.json",
    "transcript.md",
    "transcript.txt",
    "transcript.srt",
];

const CREATE_RECORDINGS_TABLE_SQL: &str = "
CREATE TABLE recordings (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    started_at TEXT NOT NULL,
    duration_seconds REAL NOT NULL DEFAULT 0
        CHECK (duration_seconds >= 0),

    status TEXT NOT NULL
        CHECK (status IN (
            'recording',
            'transcribing',
            'completed',
            'interrupted',
            'recovered',
            'transcription_failed',
            'export_failed',
            'failed'
        )),

    error_message TEXT,
    output_dir TEXT NOT NULL,

    retention_policy TEXT NOT NULL,
    retention_applied INTEGER NOT NULL DEFAULT 0
        CHECK (retention_applied IN (0, 1)),

    settings_snapshot_json TEXT NOT NULL
);";

const CREATE_RECORDINGS_INDEX_SQL: &str = "
CREATE INDEX IF NOT EXISTS idx_recordings_started_at
    ON recordings(started_at DESC);";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingStatus {
    Recording,
    Transcribing,
    Completed,
    Interrupted,
    Recovered,
    TranscriptionFailed,
    ExportFailed,
    Failed,
}

impl RecordingStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Transcribing => "transcribing",
            Self::Completed => "completed",
            Self::Interrupted => "interrupted",
            Self::Recovered => "recovered",
            Self::TranscriptionFailed => "transcription_failed",
            Self::ExportFailed => "export_failed",
            Self::Failed => "failed",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "recording" => Self::Recording,
            "transcribing" => Self::Transcribing,
            "completed" => Self::Completed,
            "interrupted" => Self::Interrupted,
            "recovered" => Self::Recovered,
            "transcription_failed" => Self::TranscriptionFailed,
            "export_failed" => Self::ExportFailed,
            _ => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordingRecord {
    pub id: String,
    pub title: String,
    pub started_at: String,
    pub duration_seconds: f64,
    pub status: RecordingStatus,
    pub error_message: Option<String>,
    pub output_dir: PathBuf,
    pub retention_policy: RetentionPolicy,
    pub retention_applied: bool,
    pub settings_snapshot_json: String,
}

impl RecordingRecord {
    pub fn mic_wav_path(&self) -> PathBuf {
        self.output_dir.join("mic.wav")
    }

    pub fn system_wav_path(&self) -> PathBuf {
        self.output_dir.join("system.wav")
    }

    pub fn mixed_wav_path(&self) -> PathBuf {
        self.output_dir.join("mixed.wav")
    }

    pub fn transcript_json_path(&self) -> PathBuf {
        self.output_dir.join("transcript.json")
    }

    pub fn existing_mic_path(&self) -> Option<PathBuf> {
        let p = self.mic_wav_path();
        p.exists().then_some(p)
    }

    pub fn existing_system_path(&self) -> Option<PathBuf> {
        let p = self.system_wav_path();
        p.exists().then_some(p)
    }

    pub fn existing_mixed_path(&self) -> Option<PathBuf> {
        let p = self.mixed_wav_path();
        p.exists().then_some(p)
    }

    pub fn existing_export_paths(&self) -> Vec<PathBuf> {
        TRANSCRIPT_FILENAMES
            .iter()
            .map(|name| self.output_dir.join(name))
            .filter(|p| p.exists())
            .collect()
    }
}

pub struct RecordingStore {
    conn: Connection,
}

pub fn default_db_path() -> PathBuf {
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("mom").join("mom.db")
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, String> {
    let found: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![table],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(found.is_some())
}

fn table_columns(conn: &Connection, table: &str) -> Result<HashSet<String>, String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|e| e.to_string())?;
    let cols = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .collect::<Result<HashSet<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(cols)
}

fn verify_legacy_paths_match_output_dir(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, session_dir, mic_path, system_path, mixed_path, export_paths_json
             FROM recordings",
        )
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    for row in rows {
        let (id, session_dir, mic_path, system_path, mixed_path, export_paths_json) =
            row.map_err(|e| e.to_string())?;
        let out_dir = PathBuf::from(&session_dir);
        for (label, opt_path) in [
            ("mic_path", mic_path),
            ("system_path", system_path),
            ("mixed_path", mixed_path),
        ] {
            if let Some(raw) = opt_path {
                let p = Path::new(&raw);
                if p.parent() != Some(out_dir.as_path()) {
                    logging::warn(&format!(
                        "migration notice for {id}: legacy {label} ({}) is outside output_dir ({})",
                        p.display(),
                        out_dir.display()
                    ));
                }
            }
        }
        if let Ok(exports) = serde_json::from_str::<Vec<PathBuf>>(&export_paths_json) {
            for p in exports {
                if p.parent() != Some(out_dir.as_path()) {
                    logging::warn(&format!(
                        "migration notice for {id}: legacy export path ({}) is outside output_dir ({})",
                        p.display(),
                        out_dir.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

fn ensure_schema(conn: &mut Connection) -> Result<(), String> {
    if !table_exists(conn, "recordings")? {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        tx.execute_batch(CREATE_RECORDINGS_TABLE_SQL)
            .map_err(|e| e.to_string())?;
        tx.execute_batch(CREATE_RECORDINGS_INDEX_SQL)
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        return Ok(());
    }

    let cols = table_columns(conn, "recordings")?;
    let has_legacy_cols = cols.contains("session_dir")
        || cols.contains("mic_path")
        || cols.contains("system_path")
        || cols.contains("mixed_path")
        || cols.contains("export_paths_json")
        || cols.contains("retention_summary");

    if !has_legacy_cols && cols.contains("output_dir") {
        conn.execute_batch(CREATE_RECORDINGS_INDEX_SQL)
            .map_err(|e| e.to_string())?;
        return Ok(());
    }

    if !cols.contains("session_dir") {
        return Err(
            "unsupported recordings table schema: missing both session_dir and output_dir"
                .to_string(),
        );
    }

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;

    verify_legacy_paths_match_output_dir(&tx)?;

    tx.execute_batch(
        "DROP TABLE IF EXISTS recordings_new;
        CREATE TABLE recordings_new (
            id TEXT PRIMARY KEY NOT NULL,
            title TEXT NOT NULL,
            started_at TEXT NOT NULL,
            duration_seconds REAL NOT NULL DEFAULT 0
                CHECK (duration_seconds >= 0),

            status TEXT NOT NULL
                CHECK (status IN (
                    'recording',
                    'transcribing',
                    'completed',
                    'interrupted',
                    'recovered',
                    'transcription_failed',
                    'export_failed',
                    'failed'
                )),

            error_message TEXT,
            output_dir TEXT NOT NULL,

            retention_policy TEXT NOT NULL,
            retention_applied INTEGER NOT NULL DEFAULT 0
                CHECK (retention_applied IN (0, 1)),

            settings_snapshot_json TEXT NOT NULL
        );

        INSERT INTO recordings_new (
            id, title, started_at, duration_seconds, status, error_message,
            output_dir, retention_policy, retention_applied, settings_snapshot_json
        )
        SELECT
            id,
            title,
            started_at,
            CASE WHEN duration_seconds < 0 THEN 0.0 ELSE duration_seconds END,
            status,
            error_message,
            session_dir,
            retention_policy,
            CASE WHEN retention_applied != 0 THEN 1 ELSE 0 END,
            settings_snapshot_json
        FROM recordings;

        DROP TABLE recordings;
        ALTER TABLE recordings_new RENAME TO recordings;",
    )
    .map_err(|e| e.to_string())?;

    tx.execute_batch(CREATE_RECORDINGS_INDEX_SQL)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;

    Ok(())
}

impl RecordingStore {
    pub fn open_default() -> Result<Self, String> {
        Self::open(&default_db_path())
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut conn = Connection::open(path).map_err(|e| e.to_string())?;
        ensure_schema(&mut conn)?;
        Ok(Self { conn })
    }

    pub fn upsert(&self, rec: &RecordingRecord) -> Result<(), String> {
        let policy_json =
            serde_json::to_string(&rec.retention_policy).map_err(|e| e.to_string())?;

        self.conn
            .execute(
                "INSERT INTO recordings (
                    id, title, started_at, duration_seconds, status, error_message,
                    output_dir, retention_policy, retention_applied, settings_snapshot_json
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title,
                    started_at = excluded.started_at,
                    duration_seconds = excluded.duration_seconds,
                    status = excluded.status,
                    error_message = excluded.error_message,
                    output_dir = excluded.output_dir,
                    retention_policy = excluded.retention_policy,
                    retention_applied = excluded.retention_applied,
                    settings_snapshot_json = excluded.settings_snapshot_json",
                params![
                    rec.id,
                    rec.title,
                    rec.started_at,
                    rec.duration_seconds,
                    rec.status.as_str(),
                    rec.error_message,
                    rec.output_dir.to_string_lossy().as_ref(),
                    policy_json,
                    i32::from(rec.retention_applied),
                    rec.settings_snapshot_json,
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<RecordingRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, started_at, duration_seconds, status, error_message,
                        output_dir, retention_policy, retention_applied, settings_snapshot_json
                 FROM recordings WHERE id = ?1",
            )
            .map_err(|e| e.to_string())?;

        stmt.query_row(params![id], row_to_record)
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn get_by_output_dir(&self, output_dir: &Path) -> Result<Option<RecordingRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, started_at, duration_seconds, status, error_message,
                        output_dir, retention_policy, retention_applied, settings_snapshot_json
                 FROM recordings WHERE output_dir = ?1",
            )
            .map_err(|e| e.to_string())?;

        let raw = output_dir.to_string_lossy().into_owned();
        if let Some(found) = stmt
            .query_row(params![raw], row_to_record)
            .optional()
            .map_err(|e| e.to_string())?
        {
            return Ok(Some(found));
        }

        if let Ok(canon) = output_dir.canonicalize() {
            let canon_str = canon.to_string_lossy().into_owned();
            return stmt
                .query_row(params![canon_str], row_to_record)
                .optional()
                .map_err(|e| e.to_string());
        }

        Ok(None)
    }

    pub fn list_recent(&self, limit: usize) -> Result<Vec<RecordingRecord>, String> {
        self.list_page(limit, 0)
    }

    pub fn list_page(&self, limit: usize, offset: usize) -> Result<Vec<RecordingRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, started_at, duration_seconds, status, error_message,
                        output_dir, retention_policy, retention_applied, settings_snapshot_json
                 FROM recordings ORDER BY started_at DESC LIMIT ?1 OFFSET ?2",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(params![limit as i64, offset as i64], row_to_record)
            .map_err(|e| e.to_string())?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn count_all(&self) -> Result<usize, String> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM recordings", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        Ok(count.max(0) as usize)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM recordings WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Returns all records that were interrupted (`recording` / `transcribing`) or have
    /// pending retention cleanup (`completed` with `retention_applied = 0`), regardless of age.
    pub fn list_requiring_recovery(&self) -> Result<Vec<RecordingRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, started_at, duration_seconds, status, error_message,
                        output_dir, retention_policy, retention_applied, settings_snapshot_json
                 FROM recordings
                 WHERE status IN ('recording', 'transcribing')
                    OR (status = 'completed' AND retention_applied = 0)
                 ORDER BY started_at DESC",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], row_to_record)
            .map_err(|e| e.to_string())?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<RecordingRecord> {
    let status_str: String = row.get(4)?;
    let policy_json: String = row.get(7)?;
    let applied_int: i32 = row.get(8)?;

    let retention_policy: RetentionPolicy =
        serde_json::from_str(&policy_json).unwrap_or(RetentionPolicy::KeepAll);

    Ok(RecordingRecord {
        id: row.get(0)?,
        title: row.get(1)?,
        started_at: row.get(2)?,
        duration_seconds: row.get(3)?,
        status: RecordingStatus::from_db(&status_str),
        error_message: row.get(5)?,
        output_dir: PathBuf::from(row.get::<_, String>(6)?),
        retention_policy,
        retention_applied: applied_int != 0,
        settings_snapshot_json: row.get(9)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_store_round_trip_and_order() {
        let dir = env::temp_dir().join("mom_sqlite_store_test");
        let _ = fs::remove_dir_all(&dir);
        let store = RecordingStore::open(&dir.join("mom.db")).unwrap();

        let r1 = RecordingRecord {
            id: "rec-1".into(),
            title: "First".into(),
            started_at: "2026-12-23T10:00:00Z".into(),
            duration_seconds: 12.0,
            status: RecordingStatus::Failed,
            error_message: Some("model missing".into()),
            output_dir: dir.join("rec-1"),
            retention_policy: RetentionPolicy::KeepAll,
            retention_applied: false,
            settings_snapshot_json: "{}".into(),
        };
        store.upsert(&r1).unwrap();

        let mut r2 = r1.clone();
        r2.id = "rec-2".into();
        r2.started_at = "2026-12-23T11:00:00Z".into();
        r2.status = RecordingStatus::Completed;
        r2.error_message = None;
        store.upsert(&r2).unwrap();

        let list = store.list_recent(10).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "rec-2");
        assert_eq!(list[1].id, "rec-1");
        assert_eq!(
            store.get("rec-1").unwrap().unwrap().status,
            RecordingStatus::Failed
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fresh_database_enforces_schema_constraints_and_all_statuses() {
        let dir = env::temp_dir().join("mom_sqlite_schema_constraints_test");
        let _ = fs::remove_dir_all(&dir);
        let db_path = dir.join("mom.db");
        let store = RecordingStore::open(&db_path).unwrap();

        let all_statuses = [
            RecordingStatus::Recording,
            RecordingStatus::Transcribing,
            RecordingStatus::Completed,
            RecordingStatus::Interrupted,
            RecordingStatus::Recovered,
            RecordingStatus::TranscriptionFailed,
            RecordingStatus::ExportFailed,
            RecordingStatus::Failed,
        ];

        for (idx, status) in all_statuses.iter().enumerate() {
            let rec = RecordingRecord {
                id: format!("status-{idx}"),
                title: format!("Status {idx}"),
                started_at: format!("2026-12-23T10:0{idx}:00Z"),
                duration_seconds: idx as f64,
                status: *status,
                error_message: None,
                output_dir: dir.join(format!("rec-{idx}")),
                retention_policy: RetentionPolicy::KeepAll,
                retention_applied: idx % 2 == 0,
                settings_snapshot_json: "{}".into(),
            };
            store.upsert(&rec).unwrap();
            assert_eq!(store.get(&rec.id).unwrap().unwrap().status, *status);
        }

        // Verify CHECK constraints reject invalid status, negative duration, and invalid retention_applied.
        let conn = Connection::open(&db_path).unwrap();
        assert!(
            conn.execute(
                "INSERT INTO recordings (id, title, started_at, duration_seconds, status, output_dir, retention_policy, retention_applied, settings_snapshot_json)
                 VALUES ('bad-status', 'Bad', '2026-12-23T10:00:00Z', 1.0, 'unknown', '/tmp', '\"keep_all\"', 0, '{}')",
                [],
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO recordings (id, title, started_at, duration_seconds, status, output_dir, retention_policy, retention_applied, settings_snapshot_json)
                 VALUES ('bad-dur', 'Bad', '2026-12-23T10:00:00Z', -1.0, 'completed', '/tmp', '\"keep_all\"', 0, '{}')",
                [],
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO recordings (id, title, started_at, duration_seconds, status, output_dir, retention_policy, retention_applied, settings_snapshot_json)
                 VALUES ('bad-ret', 'Bad', '2026-12-23T10:00:00Z', 1.0, 'completed', '/tmp', '\"keep_all\"', 2, '{}')",
                [],
            )
            .is_err()
        );

        let cols = table_columns(&conn, "recordings").unwrap();
        for removed in [
            "session_dir",
            "mic_path",
            "system_path",
            "mixed_path",
            "export_paths_json",
            "retention_summary",
        ] {
            assert!(!cols.contains(removed), "column {removed} must be absent");
        }
        assert!(cols.contains("output_dir"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_database_preserving_all_data_and_is_idempotent() {
        let dir = env::temp_dir().join("mom_sqlite_migration_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("mom.db");

        let sess_1 = dir.join("sess_1");
        let sess_2 = dir.join("sess_2");
        fs::create_dir_all(&sess_1).unwrap();
        fs::create_dir_all(&sess_2).unwrap();
        fs::write(sess_1.join("mic.wav"), b"mic").unwrap();
        fs::write(sess_1.join("mixed.wav"), b"mix").unwrap();
        fs::write(sess_1.join("transcript.json"), b"{}").unwrap();

        // Build a legacy database with the old 15-column schema.
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE recordings (
                    id TEXT PRIMARY KEY,
                    title TEXT NOT NULL,
                    started_at TEXT NOT NULL,
                    duration_seconds REAL NOT NULL,
                    status TEXT NOT NULL,
                    error_message TEXT,
                    session_dir TEXT NOT NULL,
                    mic_path TEXT,
                    system_path TEXT,
                    mixed_path TEXT,
                    export_paths_json TEXT NOT NULL,
                    retention_policy TEXT NOT NULL,
                    retention_applied INTEGER NOT NULL DEFAULT 0,
                    retention_summary TEXT,
                    settings_snapshot_json TEXT NOT NULL
                );",
            )
            .unwrap();

            conn.execute(
                "INSERT INTO recordings VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    sess_1.to_string_lossy().as_ref(),
                    "Legacy Completed",
                    "2026-12-20T08:00:00Z",
                    42.5,
                    "completed",
                    Option::<String>::None,
                    sess_1.to_string_lossy().as_ref(),
                    Some(sess_1.join("mic.wav").to_string_lossy().into_owned()),
                    Option::<String>::None,
                    Some(sess_1.join("mixed.wav").to_string_lossy().into_owned()),
                    serde_json::to_string(&vec![sess_1.join("transcript.json")]).unwrap(),
                    serde_json::to_string(&RetentionPolicy::KeepMixedAndTranscript).unwrap(),
                    1i32,
                    Some("kept mixed audio and transcript".to_string()),
                    r#"{"whisper_model":"small"}"#,
                ],
            )
            .unwrap();

            conn.execute(
                "INSERT INTO recordings VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    sess_2.to_string_lossy().as_ref(),
                    "Legacy Transcription Failed",
                    "2026-12-21T09:30:00Z",
                    15.0,
                    "transcription_failed",
                    Some("whisper binary missing"),
                    sess_2.to_string_lossy().as_ref(),
                    Option::<String>::None,
                    Option::<String>::None,
                    Some(sess_2.join("mixed.wav").to_string_lossy().into_owned()),
                    "[]",
                    serde_json::to_string(&RetentionPolicy::KeepAll).unwrap(),
                    0i32,
                    Option::<String>::None,
                    r#"{"whisper_model":"base"}"#,
                ],
            )
            .unwrap();
        }

        // Open via RecordingStore -> triggers migration.
        let store = RecordingStore::open(&db_path).unwrap();
        let all = store.list_recent(10).unwrap();
        assert_eq!(all.len(), 2);

        let r2 = store
            .get(sess_2.to_string_lossy().as_ref())
            .unwrap()
            .unwrap();
        assert_eq!(r2.title, "Legacy Transcription Failed");
        assert_eq!(r2.started_at, "2026-12-21T09:30:00Z");
        assert_eq!(r2.duration_seconds, 15.0);
        assert_eq!(r2.status, RecordingStatus::TranscriptionFailed);
        assert_eq!(r2.error_message.as_deref(), Some("whisper binary missing"));
        assert_eq!(r2.output_dir, sess_2);
        assert_eq!(r2.retention_policy, RetentionPolicy::KeepAll);
        assert!(!r2.retention_applied);
        assert_eq!(r2.settings_snapshot_json, r#"{"whisper_model":"base"}"#);

        let r1 = store
            .get(sess_1.to_string_lossy().as_ref())
            .unwrap()
            .unwrap();
        assert_eq!(r1.title, "Legacy Completed");
        assert_eq!(r1.status, RecordingStatus::Completed);
        assert_eq!(r1.output_dir, sess_1);
        assert_eq!(r1.retention_policy, RetentionPolicy::KeepMixedAndTranscript);
        assert!(r1.retention_applied);
        assert_eq!(r1.existing_mic_path(), Some(sess_1.join("mic.wav")));
        assert_eq!(r1.existing_mixed_path(), Some(sess_1.join("mixed.wav")));
        assert_eq!(
            r1.existing_export_paths(),
            vec![sess_1.join("transcript.json")]
        );
        assert!(sess_1.join("mic.wav").exists());
        assert!(sess_1.join("mixed.wav").exists());
        assert!(sess_1.join("transcript.json").exists());
        drop(store);

        // Re-opening must be idempotent and preserve all data.
        let store_again = RecordingStore::open(&db_path).unwrap();
        assert_eq!(store_again.count_all().unwrap(), 2);
        assert_eq!(
            store_again
                .get(sess_1.to_string_lossy().as_ref())
                .unwrap()
                .unwrap(),
            r1
        );

        let index_exists: Option<String> = store_again
            .conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'index' AND name = 'idx_recordings_started_at'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(index_exists.as_deref(), Some("idx_recordings_started_at"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_audio_and_transcript_paths_from_output_dir() {
        let dir = env::temp_dir().join("mom_path_resolution_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let rec = RecordingRecord {
            id: "rec-paths".into(),
            title: "Paths".into(),
            started_at: "2026-12-27T10:00:00Z".into(),
            duration_seconds: 3.0,
            status: RecordingStatus::Completed,
            error_message: None,
            output_dir: dir.clone(),
            retention_policy: RetentionPolicy::KeepAll,
            retention_applied: true,
            settings_snapshot_json: "{}".into(),
        };

        assert_eq!(rec.mic_wav_path(), dir.join("mic.wav"));
        assert_eq!(rec.system_wav_path(), dir.join("system.wav"));
        assert_eq!(rec.mixed_wav_path(), dir.join("mixed.wav"));
        assert_eq!(rec.transcript_json_path(), dir.join("transcript.json"));
        assert!(rec.existing_mic_path().is_none());
        assert!(rec.existing_system_path().is_none());
        assert!(rec.existing_mixed_path().is_none());
        assert!(rec.existing_export_paths().is_empty());

        fs::write(rec.mic_wav_path(), b"mic").unwrap();
        fs::write(rec.mixed_wav_path(), b"mix").unwrap();
        fs::write(rec.transcript_json_path(), b"{}").unwrap();
        fs::write(dir.join("transcript.md"), b"# md").unwrap();

        assert_eq!(rec.existing_mic_path(), Some(dir.join("mic.wav")));
        assert!(rec.existing_system_path().is_none());
        assert_eq!(rec.existing_mixed_path(), Some(dir.join("mixed.wav")));
        assert_eq!(
            rec.existing_export_paths(),
            vec![dir.join("transcript.json"), dir.join("transcript.md")]
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
