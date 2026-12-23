use std::fmt;
use std::time::{Duration, Instant};

/// Explicit recording lifecycle state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordingState {
    Idle,
    Initializing,
    Recording,
    Paused,
    Finalizing,
    Transcribing,
    Completed,
    Error(String),
}

impl fmt::Display for RecordingState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Idle => write!(f, "Idle"),
            Self::Initializing => write!(f, "Initializing"),
            Self::Recording => write!(f, "Recording"),
            Self::Paused => write!(f, "Paused"),
            Self::Finalizing => write!(f, "Finalizing"),
            Self::Transcribing => write!(f, "Transcribing"),
            Self::Completed => write!(f, "Completed"),
            Self::Error(msg) => write!(f, "Error({msg})"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionError {
    pub from: RecordingState,
    pub to: RecordingState,
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid lifecycle transition: {} -> {}",
            self.from, self.to
        )
    }
}

impl std::error::Error for TransitionError {}

/// Tracks recording state alongside separate wall-clock and audio-relative timelines.
///
/// Paused intervals are excluded from `audio_elapsed` so that resume never
/// introduces artificial gaps into the audio-relative timeline.
#[derive(Debug, Clone)]
pub struct RecordingSession {
    state: RecordingState,
    wall_started_at: Option<Instant>,
    active_segment_started_at: Option<Instant>,
    accumulated_audio: Duration,
}

impl Default for RecordingSession {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordingSession {
    pub fn new() -> Self {
        Self {
            state: RecordingState::Idle,
            wall_started_at: None,
            active_segment_started_at: None,
            accumulated_audio: Duration::ZERO,
        }
    }

    pub fn state(&self) -> &RecordingState {
        &self.state
    }

    pub fn begin_initializing(&mut self) -> Result<(), TransitionError> {
        match self.state {
            RecordingState::Idle | RecordingState::Completed | RecordingState::Error(_) => {
                self.state = RecordingState::Initializing;
                self.wall_started_at = None;
                self.active_segment_started_at = None;
                self.accumulated_audio = Duration::ZERO;
                Ok(())
            }
            _ => Err(TransitionError {
                from: self.state.clone(),
                to: RecordingState::Initializing,
            }),
        }
    }

    /// Marks capture as actually running.
    pub fn mark_recording(&mut self, now: Instant) -> Result<(), TransitionError> {
        match self.state {
            RecordingState::Initializing => {
                self.state = RecordingState::Recording;
                self.wall_started_at = Some(now);
                self.active_segment_started_at = Some(now);
                Ok(())
            }
            _ => Err(TransitionError {
                from: self.state.clone(),
                to: RecordingState::Recording,
            }),
        }
    }

    pub fn pause(&mut self, now: Instant) -> Result<(), TransitionError> {
        match self.state {
            RecordingState::Recording => {
                if let Some(seg_start) = self.active_segment_started_at.take() {
                    self.accumulated_audio += now.saturating_duration_since(seg_start);
                }
                self.state = RecordingState::Paused;
                Ok(())
            }
            _ => Err(TransitionError {
                from: self.state.clone(),
                to: RecordingState::Paused,
            }),
        }
    }

    pub fn resume(&mut self, now: Instant) -> Result<(), TransitionError> {
        match self.state {
            RecordingState::Paused => {
                self.active_segment_started_at = Some(now);
                self.state = RecordingState::Recording;
                Ok(())
            }
            _ => Err(TransitionError {
                from: self.state.clone(),
                to: RecordingState::Recording,
            }),
        }
    }

    pub fn begin_finalizing(&mut self, now: Instant) -> Result<(), TransitionError> {
        match self.state {
            RecordingState::Recording | RecordingState::Paused => {
                if let Some(seg_start) = self.active_segment_started_at.take() {
                    self.accumulated_audio += now.saturating_duration_since(seg_start);
                }
                self.state = RecordingState::Finalizing;
                Ok(())
            }
            _ => Err(TransitionError {
                from: self.state.clone(),
                to: RecordingState::Finalizing,
            }),
        }
    }

    pub fn begin_transcribing(&mut self) -> Result<(), TransitionError> {
        match self.state {
            RecordingState::Finalizing | RecordingState::Error(_) => {
                self.state = RecordingState::Transcribing;
                Ok(())
            }
            _ => Err(TransitionError {
                from: self.state.clone(),
                to: RecordingState::Transcribing,
            }),
        }
    }

    pub fn mark_completed(&mut self) -> Result<(), TransitionError> {
        match self.state {
            RecordingState::Finalizing | RecordingState::Transcribing => {
                self.state = RecordingState::Completed;
                Ok(())
            }
            _ => Err(TransitionError {
                from: self.state.clone(),
                to: RecordingState::Completed,
            }),
        }
    }

    pub fn fail(&mut self, reason: impl Into<String>) {
        let msg = reason.into();
        crate::core::logging::error(&format!("lifecycle failure: {msg}"));
        self.active_segment_started_at = None;
        self.state = RecordingState::Error(msg);
    }

    /// Total wall-clock elapsed time since recording first started.
    pub fn wall_elapsed(&self, now: Instant) -> Duration {
        self.wall_started_at
            .map(|start| now.saturating_duration_since(start))
            .unwrap_or(Duration::ZERO)
    }

    /// Active recorded audio duration, excluding any paused intervals.
    pub fn audio_elapsed(&self, now: Instant) -> Duration {
        match self.active_segment_started_at {
            Some(seg_start) => self.accumulated_audio + now.saturating_duration_since(seg_start),
            None => self.accumulated_audio,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_happy_path_and_pause_timeline() {
        let t0 = Instant::now();
        let mut session = RecordingSession::new();
        assert_eq!(session.state(), &RecordingState::Idle);

        session.begin_initializing().unwrap();
        session.mark_recording(t0).unwrap();

        let t1 = t0 + Duration::from_secs(10);
        assert_eq!(session.audio_elapsed(t1), Duration::from_secs(10));
        assert_eq!(session.wall_elapsed(t1), Duration::from_secs(10));

        session.pause(t1).unwrap();
        let t2 = t1 + Duration::from_secs(30);
        // Paused time increases wall_elapsed, NOT audio_elapsed.
        assert_eq!(session.audio_elapsed(t2), Duration::from_secs(10));
        assert_eq!(session.wall_elapsed(t2), Duration::from_secs(40));

        session.resume(t2).unwrap();
        let t3 = t2 + Duration::from_secs(5);
        assert_eq!(session.audio_elapsed(t3), Duration::from_secs(15));
        assert_eq!(session.wall_elapsed(t3), Duration::from_secs(45));

        session.begin_finalizing(t3).unwrap();
        session.begin_transcribing().unwrap();
        session.mark_completed().unwrap();
        assert_eq!(session.state(), &RecordingState::Completed);
        assert_eq!(
            session.audio_elapsed(t3 + Duration::from_secs(100)),
            Duration::from_secs(15)
        );
    }

    #[test]
    fn invalid_transition_is_rejected() {
        let mut session = RecordingSession::new();
        let err = session.pause(Instant::now()).unwrap_err();
        assert_eq!(err.from, RecordingState::Idle);
        assert_eq!(err.to, RecordingState::Paused);
    }
}
