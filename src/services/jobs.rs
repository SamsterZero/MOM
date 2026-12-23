use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};

use crate::audio::capture::CaptureArtifacts;

pub type FinalizeResult = Result<(CaptureArtifacts, Option<String>), String>;
pub type TranscribeResult = Result<Vec<PathBuf>, String>;

#[derive(Default)]
pub struct BackgroundJobs {
    finalize_rx: Option<Receiver<FinalizeResult>>,
    finalize_handle: Option<JoinHandle<()>>,
    transcribe_rx: Option<Receiver<TranscribeResult>>,
    transcribe_handle: Option<JoinHandle<()>>,
}

impl BackgroundJobs {
    pub fn spawn_finalize<F>(&mut self, task: F)
    where
        F: FnOnce() -> FinalizeResult + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        self.finalize_rx = Some(rx);
        self.finalize_handle = Some(thread::spawn(move || {
            let _ = tx.send(task());
        }));
    }

    pub fn spawn_transcribe<F>(&mut self, task: F)
    where
        F: FnOnce() -> TranscribeResult + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        self.transcribe_rx = Some(rx);
        self.transcribe_handle = Some(thread::spawn(move || {
            let _ = tx.send(task());
        }));
    }

    pub fn poll_finalize(&mut self) -> Option<FinalizeResult> {
        let rx = self.finalize_rx.as_ref()?;
        let res = rx.try_recv().ok()?;
        self.finalize_rx = None;
        self.finalize_handle = None;
        Some(res)
    }

    pub fn poll_transcribe(&mut self) -> Option<TranscribeResult> {
        let rx = self.transcribe_rx.as_ref()?;
        let res = rx.try_recv().ok()?;
        self.transcribe_rx = None;
        self.transcribe_handle = None;
        Some(res)
    }

    pub fn join_finalize(&mut self) -> Option<FinalizeResult> {
        if let Some(handle) = self.finalize_handle.take() {
            let _ = handle.join();
        }
        self.poll_finalize()
    }

    pub fn join_transcribe(&mut self) -> Option<TranscribeResult> {
        if let Some(handle) = self.transcribe_handle.take() {
            let _ = handle.join();
        }
        self.poll_transcribe()
    }
}
