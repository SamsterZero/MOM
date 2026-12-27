# History & Retention

## Recording History Window

Click the **History** button on the toolbar to open **Mom Recording History**:

- **Search & Filter:** Filter loaded recordings by title or status (`All`, `Completed`, `Interrupted`, `Recovered`, `Transcription Failed`, `Export Failed`). Searches cover only currently loaded recordings (the first 50 by default); click **Load More** to load and search older records, otherwise matching older entries will not appear and may show `"No matching recordings found."`
- **Date & Time Display:** Records are grouped by local date (`dd MMM YYYY`, e.g. `24 Dec 2026`) with the local start time in 12-hour format (`hh:mm AM/PM`) in the left column and total duration (`mm:ss`) on the right.
  - Note: SQLite stores `started_at` in UTC ISO-8601 format for consistent chronological sorting; the UI converts it to your system's local timezone.
- **Open Folder:** Click a recording's title/details row to open its session directory in your file manager.
- **Retry:** Failed/interrupted recordings with preserved `mixed.wav` show a **Retry transcription** button; `Export Failed` records with an existing `transcript.json` show **Retry Export**.
- **Delete:** The red trash button removes both the recording's files on disk and its SQLite record.

## Retention Policies

Retention runs **only after** a recording reaches `Completed` status (failed or interrupted recordings always preserve source audio). Reaching `Completed` does **not** guarantee that tracked audio or export files were deleted — if retention cleanup fails or is still pending, those files remain on disk. Always check the recording's retention status in History and verify remaining files in the recording folder before relying on deletion.

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:1db8cfe7a20433f56575065c5b8a73bbda39ab32f78373311c8ef7ab32f24222 -->

| Policy | Keeps | Removes after `Completed` |
| :--- | :--- | :--- |
| `KeepAll` | `mic.wav`, `system.wav`, `mixed.wav`, exports | Nothing |
| `KeepMixedAndTranscript` | `mixed.wav`, exports | `mic.wav`, `system.wav` |
| `KeepTranscriptOnly` | Exports (`transcript.*`) | Tracked final audio: `mic.wav`, `system.wav`, `mixed.wav` |
| `KeepAudioOnly` | `mic.wav`, `system.wav`, `mixed.wav` | Export files |

If temporary segment cleanup fails during finalization, Mom logs a warning and continues. Retention does not remove leftover `seg_*.wav` files. Before relying on all audio being removed, check the [logs for cleanup warnings](Troubleshooting.md#logs--diagnostics) and inspect the session folder for remaining audio.

<!-- /coderabbit-ai-generated:v1 -->

## Startup Crash Recovery

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:a1dae0397797ae3caa896a1fa8329daf74b99305bb640d104361e97b07f31968 -->

At startup, Mom attempts to merge segments from interrupted recordings that do not already have a `mixed.wav`. When the History store is available and registration succeeds, the recovered recording can be retried from History.

If the History store is unavailable or registration fails, the merge can still produce `mixed.wav` without creating a History entry. Later startups skip segment recovery for that folder because `mixed.wav` already exists. If the recovered recording is missing from History, preserve its session folder, including `mixed.wav`.

<!-- /coderabbit-ai-generated:v1 -->
