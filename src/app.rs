use std::time::{Duration, Instant};

use crate::core::lifecycle::{RecordingSession, RecordingState, TransitionError};

/// UI-facing snapshot of the recording service state.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceSnapshot {
    pub state: RecordingState,
    pub audio_elapsed: Duration,
    pub wall_elapsed: Duration,
    /// Simulated or real normalized activity level in `[0.0, 1.0]`.
    pub mic_level: f64,
    /// Simulated or real normalized activity level in `[0.0, 1.0]`.
    pub system_level: f64,
    pub status_label: String,
    pub warning: Option<String>,
    pub live_snippet: Option<String>,
    pub can_retry: bool,
}

/// Phase 1 mock recording service backed by `RecordingSession`.
///
/// Simulates device initialization, live mic/system activity levels, and
/// finalization/transcription phases without touching real audio hardware yet.
#[derive(Debug)]
pub struct MockRecordingService {
    session: RecordingSession,
    phase_entered_at: Instant,
    tick_counter: u64,
    system_audio_enabled: bool,
}

impl Default for MockRecordingService {
    fn default() -> Self {
        Self::new(true)
    }
}

impl MockRecordingService {
    pub fn new(system_audio_enabled: bool) -> Self {
        Self {
            session: RecordingSession::new(),
            phase_entered_at: Instant::now(),
            tick_counter: 0,
            system_audio_enabled,
        }
    }

    pub fn set_system_audio_enabled(&mut self, enabled: bool) {
        self.system_audio_enabled = enabled;
    }

    pub fn start(&mut self, now: Instant) -> Result<(), TransitionError> {
        self.session.begin_initializing()?;
        self.phase_entered_at = now;
        self.tick_counter = 0;
        Ok(())
    }

    pub fn pause(&mut self, now: Instant) -> Result<(), TransitionError> {
        self.session.pause(now)?;
        self.phase_entered_at = now;
        Ok(())
    }

    pub fn resume(&mut self, now: Instant) -> Result<(), TransitionError> {
        self.session.resume(now)?;
        self.phase_entered_at = now;
        Ok(())
    }

    pub fn stop(&mut self, now: Instant) -> Result<(), TransitionError> {
        self.session.begin_finalizing(now)?;
        self.phase_entered_at = now;
        Ok(())
    }

    pub fn reset(&mut self, now: Instant) {
        self.session = RecordingSession::new();
        self.phase_entered_at = now;
        self.tick_counter = 0;
    }

    /// Advances simulated async phases (`Initializing -> Recording`, `Finalizing -> Transcribing -> Completed`).
    pub fn tick(&mut self, now: Instant) {
        self.tick_counter = self.tick_counter.wrapping_add(1);
        let in_phase = now.saturating_duration_since(self.phase_entered_at);

        match self.session.state().clone() {
            RecordingState::Initializing
                if in_phase >= Duration::from_millis(350)
                    && self.session.mark_recording(now).is_ok() =>
            {
                self.phase_entered_at = now;
            }
            RecordingState::Finalizing
                if in_phase >= Duration::from_millis(450)
                    && self.session.begin_transcribing().is_ok() =>
            {
                self.phase_entered_at = now;
            }
            RecordingState::Transcribing
                if in_phase >= Duration::from_millis(900)
                    && self.session.mark_completed().is_ok() =>
            {
                self.phase_entered_at = now;
            }
            _ => {}
        }
    }

    pub fn snapshot(&self, now: Instant) -> ServiceSnapshot {
        let state = self.session.state().clone();
        let (mic_level, system_level) = match state {
            RecordingState::Recording => {
                let phase = (self.tick_counter as f64) * 0.45;
                let mic = 0.25 + 0.65 * ((phase.sin() + 1.0) * 0.5);
                let sys = if self.system_audio_enabled {
                    0.15 + 0.55 * (((phase * 0.7 + 1.2).cos() + 1.0) * 0.5)
                } else {
                    0.0
                };
                (mic, sys)
            }
            _ => (0.0, 0.0),
        };

        let status_label = match &state {
            RecordingState::Idle => "Ready".to_string(),
            RecordingState::Initializing => "Starting…".to_string(),
            RecordingState::Recording => "Recording".to_string(),
            RecordingState::Paused => "Paused".to_string(),
            RecordingState::Finalizing => "Finalizing…".to_string(),
            RecordingState::Transcribing => "Transcribing…".to_string(),
            RecordingState::Completed => "Completed".to_string(),
            RecordingState::Error(msg) => format!("Error: {msg}"),
        };

        ServiceSnapshot {
            state,
            audio_elapsed: self.session.audio_elapsed(now),
            wall_elapsed: self.session.wall_elapsed(now),
            mic_level,
            system_level,
            status_label,
            warning: None,
            live_snippet: None,
            can_retry: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_service_transitions_through_full_cycle() {
        let t0 = Instant::now();
        let mut svc = MockRecordingService::new(true);

        assert_eq!(svc.snapshot(t0).state, RecordingState::Idle);
        svc.start(t0).unwrap();
        assert_eq!(svc.snapshot(t0).state, RecordingState::Initializing);

        let t1 = t0 + Duration::from_millis(400);
        svc.tick(t1);
        let snap1 = svc.snapshot(t1);
        assert_eq!(snap1.state, RecordingState::Recording);
        assert!(snap1.mic_level > 0.0);
        assert!(snap1.system_level > 0.0);

        let t2 = t1 + Duration::from_secs(5);
        svc.pause(t2).unwrap();
        assert_eq!(svc.snapshot(t2).state, RecordingState::Paused);
        assert_eq!(svc.snapshot(t2).mic_level, 0.0);

        let t3 = t2 + Duration::from_secs(10);
        svc.resume(t3).unwrap();
        assert_eq!(svc.snapshot(t3).state, RecordingState::Recording);
        assert_eq!(svc.snapshot(t3).audio_elapsed, Duration::from_secs(5));

        let t4 = t3 + Duration::from_secs(3);
        svc.stop(t4).unwrap();
        assert_eq!(svc.snapshot(t4).state, RecordingState::Finalizing);

        let t5 = t4 + Duration::from_millis(500);
        svc.tick(t5);
        assert_eq!(svc.snapshot(t5).state, RecordingState::Transcribing);

        let t6 = t5 + Duration::from_millis(950);
        svc.tick(t6);
        let snap_done = svc.snapshot(t6);
        assert_eq!(snap_done.state, RecordingState::Completed);
        assert_eq!(snap_done.audio_elapsed, Duration::from_secs(8));
    }
}
