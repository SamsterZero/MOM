use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Instant, SystemTime};

use crate::app::ServiceSnapshot;
use crate::audio::capture::{ActiveCapture, CaptureArtifacts};
use crate::core::lifecycle::{RecordingSession, RecordingState, TransitionError};
use crate::core::logging;
use crate::core::time::format_iso8601_utc;
use crate::services::capture_mode::CaptureMode;
use crate::services::finalize::{
    EXPORT_ERR_PREFIX, PipelineFailure, TranscribeJobConfig, finalize_segments,
    retry_export_from_transcript, state_status_label, transcribe_and_export_detailed,
};
use crate::services::history::{
    build_active_record, build_record, complete_and_apply_retention, delete_recording_and_files,
    persist_failed_session, reconcile_store_records, register_recovered_session, save_record,
};
use crate::services::jobs::{BackgroundJobs, FinalizeResult, TranscribeResult};
use crate::services::recovery::recover_orphaned_sessions;
use crate::storage::database::{RecordingRecord, RecordingStatus, RecordingStore};
use crate::storage::settings::AppSettings;
use crate::transcription::engine::{TranscriptionEngine, TranscriptionOptions};
use crate::transcription::models::resolve_model_path;
use crate::transcription::whisper::WhisperCliEngine;
use crate::transcription::worker::LiveTranscriptionWorker;

/// Recording orchestration service coordinating lifecycle, multi-segment
/// GStreamer capture (gapless pause/resume), WAV finalization, recovery, and transcription.
pub struct RecordingService {
    session: RecordingSession,
    mode: CaptureMode,
    session_dir: Option<PathBuf>,
    started_at_iso: Option<String>,
    active_capture: Option<ActiveCapture>,
    segments: Vec<CaptureArtifacts>,
    segment_index: usize,
    jobs: BackgroundJobs,
    transcribe_cfg: TranscribeJobConfig,
    transcribe_progress: Arc<AtomicU8>,
    live_worker: Option<LiveTranscriptionWorker>,
    current_segment_mixed: Option<PathBuf>,
    store: Option<RecordingStore>,
    current_record: Option<RecordingRecord>,
    active_job_id: u64,
    next_job_id: u64,
    engine: Arc<dyn TranscriptionEngine>,
    last_artifacts: Option<CaptureArtifacts>,
    last_exports: Vec<PathBuf>,
    warning: Option<String>,
}

impl RecordingService {
    pub fn from_settings(settings: &AppSettings) -> Self {
        let store = match RecordingStore::open_default() {
            Ok(db) => Some(db),
            Err(err) => {
                logging::warn(&format!("failed to open SQLite history store: {err}"));
                None
            }
        };
        Self::from_settings_with_store(settings, store)
    }

    pub fn from_settings_with_store(settings: &AppSettings, store: Option<RecordingStore>) -> Self {
        let recovered = recover_orphaned_sessions(&settings.output_dir);
        let warning = (!recovered.is_empty()).then(|| {
            let msg = format!("Recovered {} interrupted recording(s)", recovered.len());
            logging::warn(&msg);
            msg
        });
        let cfg = TranscribeJobConfig::from_settings(settings);
        let now_iso = format_iso8601_utc(SystemTime::now());
        for dir in &recovered {
            if let Err(err) = register_recovered_session(store.as_ref(), dir, &now_iso, &cfg) {
                logging::warn(&format!("recovered session registration warning: {err}"));
            }
        }
        if let Some(db) = store.as_ref()
            && let Err(err) = reconcile_store_records(db)
        {
            logging::warn(&format!("startup history reconciliation warning: {err}"));
        }
        Self {
            session: RecordingSession::new(),
            mode: CaptureMode::from_settings(settings),
            session_dir: None,
            started_at_iso: None,
            active_capture: None,
            segments: Vec::new(),
            segment_index: 0,
            jobs: BackgroundJobs::default(),
            transcribe_cfg: cfg,
            transcribe_progress: Arc::new(AtomicU8::new(0)),
            live_worker: None,
            current_segment_mixed: None,
            store,
            current_record: None,
            active_job_id: 0,
            next_job_id: 1,
            engine: Arc::new(WhisperCliEngine),
            last_artifacts: None,
            last_exports: Vec::new(),
            warning,
        }
    }

    pub fn new_synthetic(output_root: PathBuf) -> Self {
        Self {
            session: RecordingSession::new(),
            mode: CaptureMode::Synthetic { output_root },
            session_dir: None,
            started_at_iso: None,
            active_capture: None,
            segments: Vec::new(),
            segment_index: 0,
            jobs: BackgroundJobs::default(),
            transcribe_cfg: TranscribeJobConfig::from_settings(&AppSettings::default()),
            transcribe_progress: Arc::new(AtomicU8::new(0)),
            live_worker: None,
            current_segment_mixed: None,
            store: None,
            current_record: None,
            active_job_id: 0,
            next_job_id: 1,
            engine: Arc::new(WhisperCliEngine),
            last_artifacts: None,
            last_exports: Vec::new(),
            warning: None,
        }
    }

    pub fn store(&self) -> Option<&RecordingStore> {
        self.store.as_ref()
    }

    pub fn delete_history_record(&mut self, record: &RecordingRecord) -> Result<(), String> {
        if self.jobs.is_busy()
            && self
                .current_record
                .as_ref()
                .is_some_and(|r| r.id == record.id)
        {
            return Err("cannot delete a recording while it is being processed".into());
        }
        if !matches!(
            self.session.state(),
            RecordingState::Idle | RecordingState::Completed | RecordingState::Error(_)
        ) && self
            .current_record
            .as_ref()
            .is_some_and(|r| r.id == record.id)
        {
            return Err("cannot delete an active recording".into());
        }
        delete_recording_and_files(self.store.as_ref(), record)?;
        if self
            .current_record
            .as_ref()
            .is_some_and(|r| r.id == record.id)
        {
            self.current_record = None;
            self.last_artifacts = None;
            self.last_exports.clear();
        }
        Ok(())
    }

    pub fn set_engine(&mut self, engine: Arc<dyn TranscriptionEngine>) {
        self.engine = engine;
    }

    pub fn update_settings(&mut self, settings: &AppSettings) {
        self.mode.update_from_settings(settings);
        self.transcribe_cfg = TranscribeJobConfig::from_settings(settings);
    }

    pub fn last_artifacts(&self) -> Option<&CaptureArtifacts> {
        self.last_artifacts.as_ref()
    }

    pub fn last_exports(&self) -> &[PathBuf] {
        &self.last_exports
    }

    pub fn start(&mut self, now: Instant) -> Result<(), TransitionError> {
        self.session.begin_initializing()?;
        self.segments.clear();
        self.segment_index = 0;
        self.warning = None;
        self.last_artifacts = None;
        self.last_exports.clear();
        self.transcribe_progress.store(0, Ordering::Relaxed);
        self.started_at_iso = Some(format_iso8601_utc(SystemTime::now()));

        let dir = self.mode.allocate_session_dir();
        self.session_dir = Some(dir.clone());
        if let Some(worker) = self.live_worker.take() {
            worker.stop();
        }
        if self.transcribe_cfg.live_transcription {
            let opts = TranscriptionOptions {
                model_path: resolve_model_path(
                    &self.transcribe_cfg.model_dir,
                    &self.transcribe_cfg.model_name,
                ),
                model_name: self.transcribe_cfg.model_name.clone(),
                language: self.transcribe_cfg.language.clone(),
                backend: self.transcribe_cfg.backend,
                whisper_cli_path: self.transcribe_cfg.whisper_cli_path.clone(),
            };
            self.live_worker = Some(LiveTranscriptionWorker::start(
                Arc::clone(&self.engine),
                opts,
                dir.clone(),
            ));
        }

        let idx = self.segment_index;
        self.segment_index += 1;
        let started_at = self
            .started_at_iso
            .clone()
            .unwrap_or_else(|| format_iso8601_utc(SystemTime::now()));
        match self.mode.spawn_segment(&dir, idx) {
            Ok(cap) => {
                self.current_segment_mixed = Some(dir.join(format!("seg_{idx:03}_mixed.wav")));
                self.active_capture = Some(cap);
                let rec = build_active_record(
                    &dir,
                    &started_at,
                    &self.transcribe_cfg,
                    RecordingStatus::Recording,
                );
                if let Err(save_err) = save_record(self.store.as_ref(), &rec) {
                    logging::warn(&format!("history save warning: {save_err}"));
                }
                self.current_record = Some(rec);
                self.session.mark_recording(now)?;
            }
            Err(err) => {
                if let Ok(rec) = persist_failed_session(
                    self.store.as_ref(),
                    &dir,
                    &started_at,
                    self.current_record.as_ref(),
                    &self.transcribe_cfg,
                    &err,
                ) {
                    self.current_record = Some(rec);
                }
                self.session.fail(err);
            }
        }
        Ok(())
    }

    pub fn pause(&mut self, now: Instant) -> Result<(), TransitionError> {
        self.session.pause(now)?;
        if let Some(cap) = self.active_capture.take() {
            match cap.stop_cleanly() {
                Ok(artifacts) => self.segments.push(artifacts),
                Err(err) => {
                    let msg = format!("pause failed: {err}");
                    if let Some(dir) = self.session_dir.as_deref() {
                        let started_at = self
                            .started_at_iso
                            .clone()
                            .unwrap_or_else(|| format_iso8601_utc(SystemTime::now()));
                        if let Ok(rec) = persist_failed_session(
                            self.store.as_ref(),
                            dir,
                            &started_at,
                            self.current_record.as_ref(),
                            &self.transcribe_cfg,
                            &msg,
                        ) {
                            self.current_record = Some(rec);
                        }
                    }
                    self.session.fail(msg);
                }
            }
        }
        Ok(())
    }

    pub fn resume(&mut self, now: Instant) -> Result<(), TransitionError> {
        self.session.resume(now)?;
        let Some(dir) = self.session_dir.clone() else {
            self.session.fail("missing session directory on resume");
            return Ok(());
        };
        let idx = self.segment_index;
        self.segment_index += 1;
        if let Some(w) = self.live_worker.as_mut() {
            w.reset_segment_cursor();
        }
        match self.mode.spawn_segment(&dir, idx) {
            Ok(cap) => {
                self.current_segment_mixed = Some(dir.join(format!("seg_{idx:03}_mixed.wav")));
                self.active_capture = Some(cap);
            }
            Err(err) => {
                let msg = format!("resume failed: {err}");
                let started_at = self
                    .started_at_iso
                    .clone()
                    .unwrap_or_else(|| format_iso8601_utc(SystemTime::now()));
                if let Ok(rec) = persist_failed_session(
                    self.store.as_ref(),
                    &dir,
                    &started_at,
                    self.current_record.as_ref(),
                    &self.transcribe_cfg,
                    &msg,
                ) {
                    self.current_record = Some(rec);
                }
                self.session.fail(msg);
            }
        }
        Ok(())
    }

    pub fn stop(&mut self, now: Instant) -> Result<(), TransitionError> {
        self.session.begin_finalizing(now)?;
        self.current_segment_mixed = None;
        let live_worker = self.live_worker.take();
        let active = self.active_capture.take();
        let segments = std::mem::take(&mut self.segments);
        let Some(dir) = self.session_dir.clone() else {
            if let Some(worker) = live_worker {
                worker.stop();
            }
            self.session.fail("missing session directory");
            return Ok(());
        };

        self.jobs.spawn_finalize(move || {
            let res = finalize_segments(active, segments, &dir);
            if let Some(worker) = live_worker {
                worker.stop();
            }
            res
        });
        Ok(())
    }

    pub fn retry_history_record(&mut self, record: RecordingRecord) -> Result<(), TransitionError> {
        if self.jobs.is_busy()
            || !matches!(
                self.session.state(),
                RecordingState::Idle | RecordingState::Completed | RecordingState::Error(_)
            )
        {
            return Err(TransitionError {
                from: self.session.state().clone(),
                to: RecordingState::Transcribing,
            });
        }
        let Some(mixed_path) = record.mixed_path.clone() else {
            return Ok(());
        };
        if !mixed_path.exists() {
            self.session.fail("mixed audio file missing for retry");
            return Ok(());
        }

        let artifacts = CaptureArtifacts {
            mic_path: record.mic_path.clone(),
            system_path: record.system_path.clone(),
            mixed_path,
        };
        let mut retry_cfg = self.transcribe_cfg.clone();
        retry_cfg.mic_enabled = record.mic_path.is_some();
        retry_cfg.system_audio_enabled = record.system_path.is_some();
        retry_cfg.retention_policy = record.retention_policy;

        self.session.begin_initializing()?;
        self.session.mark_recording(Instant::now())?;
        self.session.begin_finalizing(Instant::now())?;
        self.session.begin_transcribing()?;

        self.session_dir = Some(record.session_dir.clone());
        self.started_at_iso = Some(record.started_at.clone());
        self.last_artifacts = Some(artifacts.clone());
        self.current_record = Some(record);
        self.spawn_transcription_with_cfg(artifacts, retry_cfg);
        Ok(())
    }

    pub fn retry_export_history_record(
        &mut self,
        record: RecordingRecord,
    ) -> Result<(), TransitionError> {
        if self.jobs.is_busy()
            || !matches!(
                self.session.state(),
                RecordingState::Idle | RecordingState::Completed | RecordingState::Error(_)
            )
        {
            return Err(TransitionError {
                from: self.session.state().clone(),
                to: RecordingState::Transcribing,
            });
        }
        let transcript_json = record
            .export_paths
            .iter()
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("json") && p.exists())
            .cloned()
            .unwrap_or_else(|| record.session_dir.join("transcript.json"));
        if !transcript_json.exists() {
            self.session
                .fail("usable transcript.json missing for export retry");
            return Ok(());
        }

        self.session.begin_initializing()?;
        self.session.mark_recording(Instant::now())?;
        self.session.begin_finalizing(Instant::now())?;
        self.session.begin_transcribing()?;

        let out_dir = record.session_dir.clone();
        let formats = self.transcribe_cfg.export_formats.clone();
        self.session_dir = Some(out_dir.clone());
        self.started_at_iso = Some(record.started_at.clone());
        self.current_record = Some(record);
        self.transcribe_progress.store(100, Ordering::Relaxed);
        self.active_job_id = self.next_job_id;
        self.next_job_id += 1;

        self.jobs.spawn_transcribe(move || {
            retry_export_from_transcript(&transcript_json, &out_dir, &formats)
                .map_err(|e| format!("{EXPORT_ERR_PREFIX}{e}"))
        });
        Ok(())
    }

    pub fn retry_transcription(&mut self) -> Result<(), TransitionError> {
        if self.jobs.is_busy() {
            return Err(TransitionError {
                from: self.session.state().clone(),
                to: RecordingState::Transcribing,
            });
        }
        if let Some(rec) = self.current_record.clone()
            && rec.status == RecordingStatus::ExportFailed
            && rec.session_dir.join("transcript.json").exists()
        {
            return self.retry_export_history_record(rec);
        }
        let Some(artifacts) = self.last_artifacts.clone() else {
            return Ok(());
        };
        if !artifacts.mixed_path.exists() {
            self.session.fail("mixed audio file missing for retry");
            return Ok(());
        }
        self.session.begin_transcribing()?;
        let cfg = self.transcribe_cfg.clone();
        self.spawn_transcription_with_cfg(artifacts, cfg);
        Ok(())
    }

    /// Safely completes any active recording or in-flight transcription before app exit.
    pub fn finalize_blocking(&mut self, now: Instant) {
        self.current_segment_mixed = None;
        if let Some(worker) = self.live_worker.take() {
            worker.stop();
        }
        if matches!(
            self.session.state(),
            RecordingState::Recording | RecordingState::Paused
        ) {
            let _ = self.session.begin_finalizing(now);
            let active = self.active_capture.take();
            let segments = std::mem::take(&mut self.segments);
            if let Some(dir) = self.session_dir.clone() {
                match finalize_segments(active, segments, &dir) {
                    Ok((artifacts, warn)) => {
                        self.last_artifacts = Some(artifacts.clone());
                        if warn.is_some() {
                            self.warning = warn;
                        }
                        let started_at = self
                            .started_at_iso
                            .clone()
                            .unwrap_or_else(|| format_iso8601_utc(SystemTime::now()));
                        let mut rec = build_record(
                            &dir,
                            &started_at,
                            &artifacts,
                            &self.transcribe_cfg,
                            RecordingStatus::Failed,
                        );
                        rec.error_message =
                            Some("Finalized during shutdown; ready to transcribe".into());
                        if let Err(err) = save_record(self.store.as_ref(), &rec) {
                            logging::warn(&format!("shutdown history save warning: {err}"));
                        }
                        self.current_record = Some(rec);
                        let _ = self.session.mark_completed();
                    }
                    Err(err) => self.session.fail(err),
                }
            }
        }
        if let Some(res) = self.jobs.join_finalize() {
            self.handle_finalize_result(res);
        }
        if let Some(res) = self.jobs.join_transcribe() {
            self.handle_transcribe_result(res);
        }
    }

    pub fn tick(&mut self, _now: Instant) {
        if let Some(cap) = self.active_capture.as_mut() {
            if let Some(err) = cap.poll_unexpected_exit() {
                self.active_capture.take();
                self.session.fail(err);
                return;
            }
            if let Some(warn) = cap.metrics().warning {
                logging::warn(&format!("capture warning: {warn}"));
                self.warning = Some(warn);
            }
            if let (Some(worker), Some(mixed_path)) = (
                self.live_worker.as_mut(),
                self.current_segment_mixed.as_deref(),
            ) {
                worker.maybe_poll_file(mixed_path);
            }
        }
        if let Some(res) = self.jobs.poll_finalize() {
            self.handle_finalize_result(res);
        }
        if let Some(res) = self.jobs.poll_transcribe() {
            self.handle_transcribe_result(res);
        }
    }

    fn handle_finalize_result(&mut self, result: FinalizeResult) {
        match result {
            Ok((artifacts, warn)) => {
                self.last_artifacts = Some(artifacts.clone());
                if let Some(w) = &warn {
                    logging::warn(w);
                }
                if warn.is_some() {
                    self.warning = warn;
                }
                if let Some(dir) = &self.session_dir {
                    let started_at = self
                        .current_record
                        .as_ref()
                        .map(|r| r.started_at.clone())
                        .or_else(|| self.started_at_iso.clone())
                        .unwrap_or_else(|| format_iso8601_utc(SystemTime::now()));
                    let mut rec = build_record(
                        dir,
                        &started_at,
                        &artifacts,
                        &self.transcribe_cfg,
                        RecordingStatus::Transcribing,
                    );
                    if let Some(old) = &self.current_record {
                        rec.title = old.title.clone();
                        rec.settings_snapshot_json = old.settings_snapshot_json.clone();
                    }
                    if let Err(err) = save_record(self.store.as_ref(), &rec) {
                        logging::warn(&format!("history save warning: {err}"));
                    }
                    self.current_record = Some(rec);
                }
                if self.session.begin_transcribing().is_ok() {
                    let cfg = self.transcribe_cfg.clone();
                    self.spawn_transcription_with_cfg(artifacts, cfg);
                }
            }
            Err(err) => {
                if let Some(dir) = self.session_dir.as_deref() {
                    let started_at = self
                        .started_at_iso
                        .clone()
                        .unwrap_or_else(|| format_iso8601_utc(SystemTime::now()));
                    if let Ok(rec) = persist_failed_session(
                        self.store.as_ref(),
                        dir,
                        &started_at,
                        self.current_record.as_ref(),
                        &self.transcribe_cfg,
                        &err,
                    ) {
                        self.current_record = Some(rec);
                    }
                }
                self.session.fail(err);
            }
        }
    }

    fn handle_transcribe_result(&mut self, result: TranscribeResult) {
        match result {
            Ok(exports) => {
                self.last_exports = exports.clone();
                if let Some(rec) = self.current_record.as_mut() {
                    match complete_and_apply_retention(self.store.as_ref(), rec, exports) {
                        Ok(Some(warn)) => {
                            logging::warn(&warn);
                            self.warning = Some(warn);
                        }
                        Ok(None) => {}
                        Err(err) => {
                            logging::warn(&format!("history/retention warning: {err}"));
                            self.warning = Some(err);
                        }
                    }
                }
                let _ = self.session.mark_completed();
            }
            Err(err) => {
                let (status, clean_err) =
                    if let Some(export_err) = err.strip_prefix(EXPORT_ERR_PREFIX) {
                        (RecordingStatus::ExportFailed, export_err.to_string())
                    } else {
                        (RecordingStatus::TranscriptionFailed, err)
                    };
                if let Some(rec) = self.current_record.as_mut() {
                    rec.status = status;
                    rec.error_message = Some(clean_err.clone());
                    if let Err(save_err) = save_record(self.store.as_ref(), rec) {
                        logging::warn(&format!("history save warning: {save_err}"));
                    }
                }
                self.session.fail(clean_err);
            }
        }
    }

    fn spawn_transcription_with_cfg(
        &mut self,
        artifacts: CaptureArtifacts,
        cfg: TranscribeJobConfig,
    ) {
        let Some(dir) = self.session_dir.clone() else {
            self.session.fail("missing session directory");
            return;
        };
        let recording_id = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "recording".to_string());
        let started_at = self
            .started_at_iso
            .clone()
            .unwrap_or_else(|| format_iso8601_utc(SystemTime::now()));
        let engine = Arc::clone(&self.engine);
        let progress = Arc::clone(&self.transcribe_progress);
        progress.store(0, Ordering::Relaxed);
        self.active_job_id = self.next_job_id;
        self.next_job_id += 1;

        self.jobs.spawn_transcribe(move || {
            transcribe_and_export_detailed(
                engine.as_ref(),
                &artifacts.mixed_path,
                &dir,
                &recording_id,
                &started_at,
                &cfg,
                &|pct| progress.store(pct, Ordering::Relaxed),
            )
            .map_err(|failure| match failure {
                PipelineFailure::Transcription(e) => e,
                PipelineFailure::Export(e) => format!("{EXPORT_ERR_PREFIX}{e}"),
            })
        });
    }

    pub fn snapshot(&self, now: Instant) -> ServiceSnapshot {
        let state = self.session.state().clone();
        let (mic_level, system_level) = match (&state, self.active_capture.as_ref()) {
            (RecordingState::Recording, Some(cap)) => {
                let m = cap.metrics();
                (m.mic_level, m.system_level)
            }
            _ => (0.0, 0.0),
        };
        let can_retry = matches!(state, RecordingState::Error(_))
            && self
                .last_artifacts
                .as_ref()
                .is_some_and(|a| a.mixed_path.exists());

        let warning = match &state {
            RecordingState::Error(msg) => Some(msg.clone()),
            _ => self.warning.clone(),
        };

        let pct = self.transcribe_progress.load(Ordering::Relaxed);
        let live_snippet = self.live_worker.as_ref().and_then(|w| w.latest_snippet());

        ServiceSnapshot {
            status_label: state_status_label(&state, pct),
            state,
            audio_elapsed: self.session.audio_elapsed(now),
            wall_elapsed: self.session.wall_elapsed(now),
            mic_level,
            system_level,
            warning,
            live_snippet,
            can_retry,
        }
    }
}
