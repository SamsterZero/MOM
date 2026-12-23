use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crate::core::logging;
use crate::transcription::TranscriptSegment;
use crate::transcription::engine::{TranscriptionEngine, TranscriptionOptions};
use crate::transcription::streaming::reconcile_provisional_segments;

const BOUNDED_QUEUE_CAP: usize = 4;

struct ChunkJob {
    wav_path: PathBuf,
    offset_seconds: f64,
}

#[derive(Default)]
struct LiveState {
    segments: Vec<TranscriptSegment>,
    last_error: Option<String>,
}

/// Bounded background worker for non-blocking live provisional transcription.
///
/// If inference falls behind, new chunks are dropped via `try_send` so audio
/// capture is never blocked or delayed.
pub struct LiveTranscriptionWorker {
    tx: Option<SyncSender<ChunkJob>>,
    handle: Option<JoinHandle<()>>,
    state: Arc<Mutex<LiveState>>,
    dropped_chunks: Arc<AtomicU64>,
    work_dir: PathBuf,
    chunk_counter: usize,
    next_pcm_offset: u64,
}

impl LiveTranscriptionWorker {
    pub fn start(
        engine: Arc<dyn TranscriptionEngine>,
        options: TranscriptionOptions,
        work_dir: PathBuf,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel::<ChunkJob>(BOUNDED_QUEUE_CAP);
        let state = Arc::new(Mutex::new(LiveState::default()));
        let dropped_chunks = Arc::new(AtomicU64::new(0));

        let state_ref = Arc::clone(&state);
        let handle = thread::spawn(move || {
            for job in rx {
                match engine.transcribe_file(&job.wav_path, &options) {
                    Ok(out) => {
                        if let Ok(mut guard) = state_ref.lock() {
                            reconcile_provisional_segments(
                                &mut guard.segments,
                                out.segments,
                                job.offset_seconds,
                            );
                            guard.last_error = None;
                        }
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        logging::warn(&format!("live transcription chunk skipped: {msg}"));
                        if let Ok(mut guard) = state_ref.lock() {
                            guard.last_error = Some(msg);
                        }
                    }
                }
                let _ = fs::remove_file(&job.wav_path);
            }
        });

        Self {
            tx: Some(tx),
            handle: Some(handle),
            state,
            dropped_chunks,
            work_dir,
            chunk_counter: 0,
            next_pcm_offset: 0,
        }
    }

    /// Resets the incremental PCM read offset when a new capture segment starts.
    pub fn reset_segment_cursor(&mut self) {
        self.next_pcm_offset = 0;
    }

    /// Polls `mixed_wav` and enqueues a 6s chunk (with 1.5s overlap) when enough new PCM arrives.
    pub fn maybe_poll_file(&mut self, mixed_wav: &Path) {
        const CHUNK_BYTES: u64 = 192_000; // 6s @ 16kHz mono S16LE
        const OVERLAP_BYTES: u64 = 48_000; // 1.5s overlap
        const BYTES_PER_SEC: f64 = 32_000.0;

        let Ok(meta) = fs::metadata(mixed_wav) else {
            return;
        };
        let pcm_len = meta.len().saturating_sub(44);
        if pcm_len >= self.next_pcm_offset + CHUNK_BYTES {
            let offset_secs = (self.next_pcm_offset as f64) / BYTES_PER_SEC;
            self.enqueue_pcm_slice(mixed_wav, self.next_pcm_offset, CHUNK_BYTES, offset_secs);
            self.next_pcm_offset += CHUNK_BYTES - OVERLAP_BYTES;
        }
    }

    /// Extracts a 16 kHz mono S16LE byte slice from `source_wav` and enqueues it.
    pub fn enqueue_pcm_slice(
        &mut self,
        source_wav: &Path,
        byte_offset: u64,
        byte_len: u64,
        offset_seconds: f64,
    ) {
        let Some(tx) = self.tx.as_ref() else {
            return;
        };
        if byte_len < 32_000 {
            return;
        }
        let chunk_path = self
            .work_dir
            .join(format!("live_chunk_{:04}.wav", self.chunk_counter));
        self.chunk_counter += 1;

        if write_pcm_slice_wav(source_wav, byte_offset, byte_len, &chunk_path).is_err() {
            return;
        }

        match tx.try_send(ChunkJob {
            wav_path: chunk_path.clone(),
            offset_seconds,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                let _ = fs::remove_file(&chunk_path);
                self.dropped_chunks.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {
                let _ = fs::remove_file(&chunk_path);
            }
        }
    }

    pub fn latest_snippet(&self) -> Option<String> {
        let guard = self.state.lock().ok()?;
        let last = guard.segments.last()?;
        Some(last.text.clone())
    }

    pub fn dropped_chunks(&self) -> u64 {
        self.dropped_chunks.load(Ordering::Relaxed)
    }

    pub fn stop(mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn write_pcm_slice_wav(src: &Path, offset: u64, len: u64, dest: &Path) -> std::io::Result<()> {
    let mut f = File::open(src)?;
    let file_len = f.metadata()?.len();
    let header_len = 44u64;
    if file_len <= header_len + offset {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "not enough PCM data yet",
        ));
    }
    let avail = (file_len - header_len - offset).min(len);
    let data_bytes = u32::try_from(avail).unwrap_or(u32::MAX - 36);

    f.seek(SeekFrom::Start(header_len + offset))?;
    let mut buf = vec![0u8; data_bytes as usize];
    f.read_exact(&mut buf)?;

    let mut out = File::create(dest)?;
    out.write_all(b"RIFF")?;
    out.write_all(&(36 + data_bytes).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?;
    out.write_all(&16_000u32.to_le_bytes())?;
    out.write_all(&32_000u32.to_le_bytes())?;
    out.write_all(&2u16.to_le_bytes())?;
    out.write_all(&16u16.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&data_bytes.to_le_bytes())?;
    out.write_all(&buf)?;
    Ok(())
}
