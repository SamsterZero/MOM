use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::storage::settings::RetentionPolicy;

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
    pub session_dir: PathBuf,
    pub mic_path: Option<PathBuf>,
    pub system_path: Option<PathBuf>,
    pub mixed_path: Option<PathBuf>,
    pub export_paths: Vec<PathBuf>,
    pub retention_policy: RetentionPolicy,
    pub retention_applied: bool,
    pub retention_summary: Option<String>,
    pub settings_snapshot_json: String,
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

impl RecordingStore {
    pub fn open_default() -> Result<Self, String> {
        Self::open(&default_db_path())
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS recordings (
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
        .map_err(|e| e.to_string())?;
        Ok(Self { conn })
    }

    pub fn upsert(&self, rec: &RecordingRecord) -> Result<(), String> {
        let exports_json = serde_json::to_string(&rec.export_paths).map_err(|e| e.to_string())?;
        let policy_json =
            serde_json::to_string(&rec.retention_policy).map_err(|e| e.to_string())?;

        self.conn
            .execute(
                "INSERT INTO recordings (
                    id, title, started_at, duration_seconds, status, error_message,
                    session_dir, mic_path, system_path, mixed_path, export_paths_json,
                    retention_policy, retention_applied, retention_summary, settings_snapshot_json
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title,
                    started_at = excluded.started_at,
                    duration_seconds = excluded.duration_seconds,
                    status = excluded.status,
                    error_message = excluded.error_message,
                    session_dir = excluded.session_dir,
                    mic_path = excluded.mic_path,
                    system_path = excluded.system_path,
                    mixed_path = excluded.mixed_path,
                    export_paths_json = excluded.export_paths_json,
                    retention_policy = excluded.retention_policy,
                    retention_applied = excluded.retention_applied,
                    retention_summary = excluded.retention_summary,
                    settings_snapshot_json = excluded.settings_snapshot_json",
                params![
                    rec.id,
                    rec.title,
                    rec.started_at,
                    rec.duration_seconds,
                    rec.status.as_str(),
                    rec.error_message,
                    rec.session_dir.to_string_lossy().as_ref(),
                    rec.mic_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                    rec.system_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                    rec.mixed_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                    exports_json,
                    policy_json,
                    i32::from(rec.retention_applied),
                    rec.retention_summary,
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
                        session_dir, mic_path, system_path, mixed_path, export_paths_json,
                        retention_policy, retention_applied, retention_summary, settings_snapshot_json
                 FROM recordings WHERE id = ?1",
            )
            .map_err(|e| e.to_string())?;

        stmt.query_row(params![id], row_to_record)
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn list_recent(&self, limit: usize) -> Result<Vec<RecordingRecord>, String> {
        self.list_page(limit, 0)
    }

    pub fn list_page(&self, limit: usize, offset: usize) -> Result<Vec<RecordingRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, started_at, duration_seconds, status, error_message,
                        session_dir, mic_path, system_path, mixed_path, export_paths_json,
                        retention_policy, retention_applied, retention_summary, settings_snapshot_json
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
                        session_dir, mic_path, system_path, mixed_path, export_paths_json,
                        retention_policy, retention_applied, retention_summary, settings_snapshot_json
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
    let exports_json: String = row.get(10)?;
    let policy_json: String = row.get(11)?;
    let applied_int: i32 = row.get(12)?;

    let export_paths: Vec<PathBuf> = serde_json::from_str(&exports_json).unwrap_or_default();
    let retention_policy: RetentionPolicy =
        serde_json::from_str(&policy_json).unwrap_or(RetentionPolicy::KeepAll);

    Ok(RecordingRecord {
        id: row.get(0)?,
        title: row.get(1)?,
        started_at: row.get(2)?,
        duration_seconds: row.get(3)?,
        status: RecordingStatus::from_db(&status_str),
        error_message: row.get(5)?,
        session_dir: PathBuf::from(row.get::<_, String>(6)?),
        mic_path: row.get::<_, Option<String>>(7)?.map(PathBuf::from),
        system_path: row.get::<_, Option<String>>(8)?.map(PathBuf::from),
        mixed_path: row.get::<_, Option<String>>(9)?.map(PathBuf::from),
        export_paths,
        retention_policy,
        retention_applied: applied_int != 0,
        retention_summary: row.get(13)?,
        settings_snapshot_json: row.get(14)?,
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
            session_dir: dir.join("rec-1"),
            mic_path: Some(dir.join("rec-1/mic.wav")),
            system_path: None,
            mixed_path: Some(dir.join("rec-1/mixed.wav")),
            export_paths: vec![],
            retention_policy: RetentionPolicy::KeepAll,
            retention_applied: false,
            retention_summary: None,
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
}
