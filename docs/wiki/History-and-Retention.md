# History & Retention

## Recording History Window

Click the **History** button on the toolbar to open **Mom Recording History**:

- **Search & Filter:** Filter recordings by title or status (`All`, `Completed`, `Interrupted`, `Recovered`, `Transcription Failed`, `Export Failed`).
- **Date & Time Display:** Records are grouped by local date (`dd MMM YYYY`, e.g. `24 Dec 2026`) with the local start time in 12-hour format (`hh:mm AM/PM`) in the left column and total duration (`mm:ss`) on the right.
  - Note: SQLite stores `started_at` in UTC ISO-8601 format for consistent chronological sorting; the UI converts it to your system's local timezone.
- **Open Folder:** Click a recording's title/details row to open its session directory in your file manager.
- **Retry:** Failed/interrupted recordings with preserved `mixed.wav` show a **Retry transcription** button; `Export Failed` records with an existing `transcript.json` show **Retry Export**.
- **Delete:** The red trash button removes both the recording's files on disk and its SQLite record.

## Retention Policies

Retention runs **only after** a recording reaches `Completed` status (failed or interrupted recordings always preserve source audio):

| Policy | Keeps | Removes after `Completed` |
| :--- | :--- | :--- |
| `KeepAll` | `mic.wav`, `system.wav`, `mixed.wav`, exports | Nothing |
| `KeepMixedAndTranscript` | `mixed.wav`, exports | `mic.wav`, `system.wav` |
| `KeepTranscriptOnly` | Exports (`transcript.*`) | All `.wav` audio files |
| `KeepAudioOnly` | `mic.wav`, `system.wav`, `mixed.wav` | Export files |

## Startup Crash Recovery

If Mom exits unexpectedly while recording, any orphaned segment directories (`seg_*`) are reconciled on the next startup: segments are merged into `mixed.wav`, registered as `Recovered` in SQLite, and made available for transcription retry in History.
