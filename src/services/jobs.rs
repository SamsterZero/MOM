use std::any::Any;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};

use crate::audio::capture::CaptureArtifacts;
use crate::core::logging;

pub type FinalizeResult = Result<(CaptureArtifacts, Option<String>), String>;
pub type TranscribeResult = Result<Vec<PathBuf>, String>;

struct JobSlot<T> {
    rx: Option<Receiver<Result<T, String>>>,
    handle: Option<JoinHandle<()>>,
}

impl<T> Default for JobSlot<T> {
    fn default() -> Self {
        Self {
            rx: None,
            handle: None,
        }
    }
}

impl<T: Send + 'static> JobSlot<T> {
    fn spawn<F>(&mut self, task: F)
    where
        F: FnOnce() -> Result<T, String> + Send + 'static,
    {
        // Ensure any previous finished/abandoned handle is joined before overwriting.
        let _ = self.join();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.handle = Some(thread::spawn(move || {
            let _ = tx.send(task());
        }));
    }

    fn is_active(&self) -> bool {
        self.handle.is_some() || self.rx.is_some()
    }

    fn poll(&mut self) -> Option<Result<T, String>> {
        let res = match self.rx.as_ref()?.try_recv() {
            Ok(val) => Some(val),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        self.rx = None;

        if let Some(handle) = self.handle.take()
            && let Err(panic_payload) = handle.join()
        {
            let msg = format!(
                "background worker panicked: {}",
                panic_message(panic_payload)
            );
            logging::error(&msg);
            return Some(Err(msg));
        }

        Some(res.unwrap_or_else(|| {
            let msg = "background worker exited without returning a result".to_string();
            logging::error(&msg);
            Err(msg)
        }))
    }

    fn join(&mut self) -> Option<Result<T, String>> {
        let handle = self.handle.take();
        let join_res = handle.map(|h| h.join());
        let recv_res = self.rx.take().and_then(|rx| rx.try_recv().ok());

        if let Some(Err(panic_payload)) = join_res {
            let msg = format!(
                "background worker panicked: {}",
                panic_message(panic_payload)
            );
            logging::error(&msg);
            return Some(Err(msg));
        }
        recv_res
    }
}

fn panic_message(payload: Box<dyn Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

/// Coordinates background finalization and transcription worker threads.
#[derive(Default)]
pub struct BackgroundJobs {
    finalize: JobSlot<(CaptureArtifacts, Option<String>)>,
    transcribe: JobSlot<Vec<PathBuf>>,
}

impl BackgroundJobs {
    pub fn spawn_finalize<F>(&mut self, task: F)
    where
        F: FnOnce() -> FinalizeResult + Send + 'static,
    {
        self.finalize.spawn(task);
    }

    pub fn spawn_transcribe<F>(&mut self, task: F)
    where
        F: FnOnce() -> TranscribeResult + Send + 'static,
    {
        self.transcribe.spawn(task);
    }

    pub fn is_busy(&self) -> bool {
        self.finalize.is_active() || self.transcribe.is_active()
    }

    pub fn poll_finalize(&mut self) -> Option<FinalizeResult> {
        self.finalize.poll()
    }

    pub fn poll_transcribe(&mut self) -> Option<TranscribeResult> {
        self.transcribe.poll()
    }

    pub fn join_finalize(&mut self) -> Option<FinalizeResult> {
        self.finalize.join()
    }

    pub fn join_transcribe(&mut self) -> Option<TranscribeResult> {
        self.transcribe.join()
    }

    pub fn has_active_jobs(&self) -> bool {
        self.finalize.is_active() || self.transcribe.is_active()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[test]
    fn successful_completion_joins_and_clears_handles() {
        let mut jobs = BackgroundJobs::default();
        let finished = Arc::new(AtomicBool::new(false));
        let finished_ref = Arc::clone(&finished);

        jobs.spawn_transcribe(move || {
            finished_ref.store(true, Ordering::SeqCst);
            Ok(vec![PathBuf::from("transcript.json")])
        });

        let mut result = None;
        for _ in 0..50 {
            if let Some(res) = jobs.poll_transcribe() {
                result = Some(res);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(
            result.unwrap().unwrap(),
            vec![PathBuf::from("transcript.json")]
        );
        assert!(finished.load(Ordering::SeqCst));
        assert!(!jobs.has_active_jobs());
    }

    #[test]
    fn worker_panic_is_surfaced_and_handle_cleaned() {
        let mut jobs = BackgroundJobs::default();
        jobs.spawn_transcribe(|| -> TranscribeResult {
            panic!("simulated whisper crash");
        });

        let mut result = None;
        for _ in 0..50 {
            if let Some(res) = jobs.poll_transcribe() {
                result = Some(res);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        let err = result.unwrap().unwrap_err();
        assert!(err.contains("simulated whisper crash"));
        assert!(!jobs.has_active_jobs());
    }

    #[test]
    fn shutdown_waits_for_active_worker() {
        let mut jobs = BackgroundJobs::default();
        let completed = Arc::new(AtomicBool::new(false));
        let completed_ref = Arc::clone(&completed);

        jobs.spawn_transcribe(move || {
            thread::sleep(Duration::from_millis(60));
            completed_ref.store(true, Ordering::SeqCst);
            Ok(vec![PathBuf::from("out.txt")])
        });

        assert!(jobs.has_active_jobs());
        let res = jobs.join_transcribe().unwrap().unwrap();
        assert_eq!(res, vec![PathBuf::from("out.txt")]);
        assert!(completed.load(Ordering::SeqCst));
        assert!(!jobs.has_active_jobs());
    }
}
