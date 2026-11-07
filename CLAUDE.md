# AudioNotes

macOS menu bar app (pure Rust, GPUI) that records the microphone + system audio
into one stereo M4A, transcribes it with Doubao (Volcengine) ASR, and writes an
AI summary with DeepSeek. Data is plain files in iCloud Drive shared by several
Macs; no database, no server. Planning artifacts live in
`openspec/changes/macos-audio-notes-app/` (proposal, specs, design, tasks).

Replaces two older projects that are now behaviour references only:
`~/Workstation/audio_record_cli` (arec, the recorder) and
`~/Workstation/audio_notes` (Go + SvelteKit web app). Do not add Go code.

## Layout and crate boundaries

```
crates/
  recorder/  an-recorder  arec's capture core as a library (CoreAudio process tap, device
                          following, AGC, AAC journal -> M4A, orphan recovery, power/sleep).
                          No GPUI. Public API in lib.rs: Recorder::{start, recover_orphans},
                          RecordingHandle::{elapsed, stop}, RecEvent, Levels, Saved.
  core/      an-core      Pure logic, no IO: model types (Utterance, Summary, Speakers, Source),
                          validate, tags, transcript (TranscriptView: overrides, speaker
                          numbering/labels), textfmt, search, export (Markdown), summary_input.
  store/     an-store     The iCloud library: paths, protocol v1 types, atomic writes, scan into
                          an in-memory index, conflict copies, FSEvents watcher, iCloud download,
                          import validation, device id.
  services/  an-services  Blocking HTTP clients (ureq): asr (Doubao), llm (DeepSeek summary).
  pipeline/  an-pipeline  Stage state machine, run rules, scheduler + workers, simplified
                          lease (holder + heartbeat), run_id guard, automation.
  app/       audio-notes  GPUI + gpui-component UI, NSStatusItem menu bar, AVAudioPlayer,
                          Keychain, logging. Only crate that depends on GPUI.
```

Dependency direction: `app -> pipeline -> {store, services} -> core`; `app -> recorder`.
Keep GPUI out of every crate but `app` so `cargo test -p <crate>` stays fast.

## Library protocol v1 (`iCloud Drive/AudioNotes/`)

```
library.json      {"version":1}  (refuse to open a newer version)
settings.json     {auto_transcribe, auto_summarize, model, effort}  lenient parse, defaults on junk
hotwords.txt      one per line
recordings/<id>/  id = YYYYMMDD-HHMMSS-xxxxxx (local time + random), never renamed
  audio.<ext>     immutable once written
  meta.json       title, title_manual, created_at (RFC3339 + offset), duration_ms, source
                  (recorded|imported), mime, tags, summary_context, origin_device, recovered
  transcript.json run_id, utterances[{start_ms,end_ms,speaker,text}], text, raw
  edits.json      transcript_run, speaker_names{id:name}, me, overrides{index:text}
  summary.json    Summary fields (flattened) + model, transcript_run, run_id, created_at
  job.json        {transcription: Stage, summary: Stage}
                  Stage = state idle|queued|running|done|failed, error, run_id, holder
                  {device_id, device_name}, heartbeat_at, attempts, next_at, task_id, submitted_at
  .owner          only while a folder is being created (device id); orphan cleanup uses it
```

Rules that keep multi-Mac sync safe:
- Every write is temp file + fsync + rename in the same dir (`store::atomic`). Writes never
  create a recording folder except `Library::create_recording` (audio first, `meta.json` last).
- Split files by writer: user edits touch `meta.json` / `edits.json`; background work touches
  `transcript.json` / `summary.json` / `job.json`.
- `job.json`'s run ids are the source of truth. A transcript/edits/summary file whose run id
  doesn't match is treated as absent (`Library::load_dir`). Pipeline result writes re-read
  `job.json` inside `Library::transaction` and drop stale results.
- iCloud conflict copies (`meta 2.json`) are resolved on scan/reload: newest mtime wins.
- A stage held by another Mac with a heartbeat < 5 min is "running there"; older is
  "interrupted" and only rerun manually (no auto takeover).
- Automation (auto transcribe / summarize) fires only on `meta.origin_device`.

Local-only data: `~/Library/Application Support/AudioNotes/` (`device.json`, `journal/` for
in-progress recordings). Logs: `~/Library/Logs/AudioNotes/app.log`. API keys: Keychain,
service `dev.audionotes.app`, accounts `asr` / `deepseek`. Never log, print, export or commit keys.

Dev overrides: `AUDIO_NOTES_LIBRARY` (library root) and `AUDIO_NOTES_LOCAL` (local data dir);
`make dev` uses scratch dirs under `target/` so development never touches the real iCloud library.

## External APIs (ported from audio_notes, keep behaviour)

- Doubao 录音文件识别: resource `volc.seedasr.auc`, `/api/v3/auc/bigmodel/{submit,query}`,
  header `X-Api-Key`, client-generated `X-Api-Request-Id` is the task id, audio base64 inline
  (streamed body, memory independent of file size). Status in the `X-Api-Status-Code` header:
  20000000 done, 20000001/2 pending, 20000003 silence (done, empty), 45xxxxxx permanent,
  55xxxxxx retryable. Speaker separation: `enable_speaker_info` + `show_utterances` +
  `ssd_version:"300"`; language unset. Hotwords: JSON string `{"hotwords":[{"word":..}]}` in
  `request.corpus.context`, omitted when empty. Dual-channel audio is sent as-is.
- DeepSeek Responses API `POST /responses`, Bearer auth, `reasoning.effort`
  (none/low/high/max), `text.format: json_schema`. The Chinese instructions in
  `services/src/llm/prompt.rs` are copied verbatim from Go and production-proven: change them
  deliberately, not casually. The note addresses the user as "你".
- Retries: ASR 10s/30s/2m/10m; LLM 10s/1m/5m. ASR polling 3s → 10s → 30s, give up at 6h.

## Build, test, run

- Toolchain: Homebrew Rust ≥ 1.96 (gpui-pre needs newer std APIs). No full Xcode needed.
- GPUI comes through `gpui-kit = 0.9` (pins `gpui-pre = 0.3.11` + `gpui-component 0.9`).
  0.x crates: keep versions pinned in Cargo.lock and upgrade deliberately.
- `make test` (all crates), `make lint`, `make dev` (debug app on scratch library),
  `make bundle` / `make install` (signed `dist/AudioNotes.app`). Sign with the self-signed
  `AudioNotes Dev` identity (`make cert`) so privacy grants survive rebuilds.
- Tests: pure crates have unit tests; `store` uses temp dirs; `services` uses `tiny_http`
  fake servers; `pipeline` uses fake services + fake clock + two pipeline instances sharing a
  temp library to simulate two Macs. Real ASR/LLM calls cost money: only run them manually.
- The app crate has no UI tests; verify UI changes by running the app. `scripts/dev-run.sh`
  runs the debug build on scratch dirs; `AN_SCRIPT` drives it (steps in README) and `snap:NAME`
  writes PNGs of the app's own window to `AN_SNAPSHOT_DIR` (no screen-recording permission
  needed). `scripts/seed-dev-library.py` fills the scratch library. Always run dev builds through
  `scripts/dev-run.sh` / `make dev`: a bare `target/debug/audio-notes` uses the real iCloud library.
- Never call a nested-run-loop API (NSAlert.runModal etc.) inside a GPUI callback; dispatch it
  to the main queue (see `request_quit`) and send the result back through a channel.

## Conventions

- UI text is Simplified Chinese only; follow the system light/dark appearance.
- User-facing errors are Chinese and specific (say why something can't run).
- Keep blocking work (IO, HTTP, recorder start/stop) off the GPUI main thread.
