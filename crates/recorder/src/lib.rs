//! Records the microphone and the system audio (all apps) into one stereo
//! AAC-LC M4A file: left = microphone, right = system audio, 24 kHz, 64 kbps,
//! per-channel automatic gain control. Requires macOS 14.2+ (process taps).
//!
//! While recording, audio is appended live to a crash-safe ADTS journal
//! (`<start>_recording.aac`) in the journal directory; `RecordingHandle::stop`
//! remuxes it losslessly into `<start>_<end>.m4a` in the same directory, and
//! `Recorder::recover_orphans` does the same for journals left behind by a
//! crash. A recording can be paused: the capture is torn down meanwhile, and the
//! file continues without a gap. Capture follows the system default input/output devices, idle sleep
//! is prevented while recording, and a lid close / system sleep stops and
//! saves the recording before the Mac is allowed to sleep.
//!
//! Diagnostics go to the `log` crate; everything the UI should react to is a
//! [`RecEvent`].

mod agc;
mod audio;
mod control;
mod convert;
mod coreaudio;
mod encoder;
mod events;
mod finalize;
mod journal;
mod m4a;
mod meter;
mod output;
mod power;
mod resample;
mod session;
mod silent;
mod writer;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Local, TimeZone};

pub use meter::{Levels, METER_FLOOR_DB, SILENCE_DB, meter_fraction};
pub use silent::SILENT_AFTER;

/// Output sample rate in Hz.
pub const SAMPLE_RATE_HZ: u32 = audio::SAMPLE_RATE as u32;
/// Output channels: 0 = microphone (left), 1 = system audio (right).
pub const CHANNELS: usize = audio::CHANNELS;
/// AAC bit rate in bits per second.
pub const AAC_BITRATE: u32 = encoder::AAC_BITRATE;

/// Something the UI may want to show. Sent on an unbounded channel, so the
/// recorder never blocks on a slow (or absent) reader.
#[derive(Debug, Clone, PartialEq)]
pub enum RecEvent {
    /// The first audio arrived: the recording (and `elapsed()`) starts now.
    Started {
        at: DateTime<Local>,
        /// Name of the microphone (default input device).
        mic: String,
        /// Name of the default output device whose audio clocks the capture.
        output: String,
    },
    /// The capture is being rebuilt (default device changed, device unplugged,
    /// IO stalled…). The file keeps going; the gap is filled with silence.
    Reconnecting { reason: String },
    /// Capture runs again after `Reconnecting`, on these devices (the names may
    /// be unchanged if only the IO was restarted).
    DeviceSwitched { mic: String, output: String },
    /// `SILENT_AFTER` (5 s) into the recording these channels have delivered
    /// nothing but digital zeros — usually a missing privacy permission
    /// (`mic`: Microphone; `system`: Screen & System Audio Recording › System
    /// Audio Recording Only, or simply nothing playing). Sent at most once.
    Silent { mic: bool, system: bool },
    /// The Mac is going to sleep or the lid was closed (the reason, in English).
    /// The recording has already been stopped *and saved* when this arrives;
    /// call `RecordingHandle::stop` to get the result.
    PowerStop(String),
    /// The recording stopped by itself because of a failure (e.g. the disk
    /// is full). Everything recorded so far stays in the journal (which
    /// `Recorder::recover_orphans` converts later). Call
    /// `RecordingHandle::stop` to get the error.
    Error(String),
}

/// A recording saved as M4A.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// `<start>_<end>.m4a` (`-<n>` appended if taken) inside the journal
    /// directory; the caller moves it.
    pub m4a_path: PathBuf,
    /// When the first audio arrived (for recovered recordings: when the
    /// recording was started, from the journal name).
    pub started_at: DateTime<Local>,
    /// Audio length in frames at `SAMPLE_RATE_HZ`.
    pub frames: u64,
    pub duration_ms: u64,
    /// Converted from a journal left behind by a crash.
    pub recovered: bool,
}

impl Saved {
    fn new(m4a_path: PathBuf, started_at: DateTime<Local>, frames: u64, recovered: bool) -> Self {
        Self {
            m4a_path,
            started_at,
            frames,
            duration_ms: frames * 1000 / SAMPLE_RATE_HZ as u64,
            recovered,
        }
    }
}

/// A leftover journal that could not be converted. It is kept on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoverError {
    pub journal: PathBuf,
    pub message: String,
}

impl fmt::Display for RecoverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "could not recover {}: {}",
            self.journal.display(),
            self.message
        )
    }
}

impl std::error::Error for RecoverError {}

/// Set while a `RecordingHandle` exists (one recording per process).
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Clears `ACTIVE` when dropped.
struct ActiveGuard;

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// Entry points. There is at most one recording per process.
pub struct Recorder;

impl Recorder {
    /// Convert journals left behind by a crashed or killed recorder in
    /// `journal_dir` into `<start>_<end>.m4a` files in the same directory
    /// (`recovered: true`). The end time is the journal's last modification.
    ///
    /// Journals that fail to convert are kept and reported as errors (also
    /// when they contain no complete AAC packet). Journals too short to hold
    /// even one packet header (the recorder died before any audio was
    /// written) are deleted silently. The journal of a live recording is locked and skipped, so
    /// this is safe to call at any time.
    pub fn recover_orphans(journal_dir: &Path) -> Vec<Result<Saved, RecoverError>> {
        let mut results = Vec::new();
        for orphan in finalize::orphans(journal_dir) {
            let fail = |e: anyhow::Error| RecoverError {
                journal: orphan.journal.clone(),
                message: format!("{e:#}"),
            };
            // Created but never written to: the recorder died before any audio.
            if std::fs::metadata(&orphan.journal)
                .is_ok_and(|m| m.len() < journal::HEADER_LEN as u64)
            {
                log::info!("removing empty journal {}", orphan.journal.display());
                let _ = std::fs::remove_file(&orphan.journal);
                continue;
            }
            let dst = output::unique(output::final_path(journal_dir, &orphan.start, &orphan.end));
            let result = finalize::remux(&orphan.journal, &dst, None)
                .map(|r| Saved::new(r.path, parse_timestamp(&orphan.start), r.frames, true))
                .map_err(fail);
            match &result {
                Ok(s) => log::info!("recovered {} ({} ms)", s.m4a_path.display(), s.duration_ms),
                Err(e) => log::warn!("{e}"),
            }
            results.push(result);
        }
        results
    }

    /// Start recording into a new journal in `journal_dir` (created if
    /// missing; must be on a local disk, not in iCloud).
    ///
    /// Returns once the capture is running. Fails if another recording is in
    /// progress in this process, or if the audio devices / encoder / journal
    /// cannot be set up. Must not be called from a real-time audio thread;
    /// any other thread (including the main/UI thread) is fine: everything
    /// runs on threads owned by the returned handle, no run loop is needed.
    pub fn start(journal_dir: &Path) -> Result<RecordingHandle> {
        if ACTIVE
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            bail!("A recording is already in progress");
        }
        let active = ActiveGuard;
        std::fs::create_dir_all(journal_dir)
            .with_context(|| format!("Creating {}", journal_dir.display()))?;

        let (tx, events) = async_channel::unbounded();
        let levels = Arc::new(Levels::default());
        let shared = Arc::new(Shared::default());
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let ctx = control::Context {
            dir: journal_dir.to_owned(),
            levels: levels.clone(),
            shared: shared.clone(),
            events: events::Events::new(tx),
        };
        let control = thread::Builder::new()
            .name("an-recorder-control".into())
            .spawn(move || control::run(ctx, ready_tx))
            .context("Starting the recorder thread")?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(RecordingHandle {
                levels,
                events,
                shared,
                control: Some(control),
                _active: active,
            }),
            Ok(Err(e)) => {
                let _ = control.join();
                Err(e)
            }
            Err(_) => {
                let _ = control.join();
                Err(anyhow!("The recorder thread crashed while starting"))
            }
        }
    }
}

/// State shared between the handle and the control thread.
#[derive(Default)]
struct Shared {
    /// Set by `stop()`.
    stop: AtomicBool,
    /// The user wants the recording paused.
    pause: AtomicBool,
    clock: Mutex<Clock>,
}

/// Measures the recorded time.
#[derive(Default)]
struct Clock {
    /// When the first audio arrived.
    first: Option<Instant>,
    /// When the recording ended.
    end: Option<Instant>,
    /// Stopped since (paused, or resuming but still without audio).
    paused_at: Option<Instant>,
    /// Total length of the pauses that are over.
    paused: Duration,
}

impl Clock {
    fn elapsed(&self, now: Instant) -> Duration {
        let Some(first) = self.first else {
            return Duration::ZERO;
        };
        self.paused_at
            .or(self.end)
            .unwrap_or(now)
            .saturating_duration_since(first)
            .saturating_sub(self.paused)
    }

    fn pause(&mut self, now: Instant) {
        if self.end.is_none() {
            self.paused_at.get_or_insert(now);
        }
    }

    /// Audio is arriving. True for the very first time.
    fn running(&mut self, now: Instant) -> bool {
        let since = self.paused_at.take();
        if self.first.is_none() {
            self.first = Some(now);
            return true;
        }
        if let Some(since) = since {
            self.paused += now.saturating_duration_since(since);
        }
        false
    }
}

impl Shared {
    fn clock(&self) -> std::sync::MutexGuard<'_, Clock> {
        self.clock.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A running recording. Dropping it without `stop()` also stops and saves
/// (the M4A then stays in the journal directory; the result is only logged).
pub struct RecordingHandle {
    /// Live input levels, readable from any thread.
    pub levels: Arc<Levels>,
    /// Events for the UI. The channel closes once the recording has fully ended.
    pub events: async_channel::Receiver<RecEvent>,
    shared: Arc<Shared>,
    control: Option<JoinHandle<Result<Option<Saved>>>>,
    /// Declared last: released only after the control thread has finished.
    _active: ActiveGuard,
}

impl RecordingHandle {
    /// Time since the first audio arrived (zero before that), pauses not
    /// counted. Stops advancing once the recording has ended (e.g. after
    /// `PowerStop`).
    pub fn elapsed(&self) -> Duration {
        self.shared.clock().elapsed(Instant::now())
    }

    /// Pauses or continues. While paused nothing is captured (the devices are
    /// released) and nothing is written: the file goes on where it stopped.
    /// Returns at once; sleep and lid close still stop and save.
    pub fn set_paused(&self, paused: bool) {
        self.shared.pause.store(paused, Ordering::SeqCst);
        if paused {
            self.shared.clock().pause(Instant::now());
        }
        if let Some(control) = &self.control {
            control.thread().unpark();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.shared.pause.load(Ordering::SeqCst)
    }

    /// Stop recording and save it: stop IO → drain the writer → remux the
    /// journal into M4A → release the power assertion. Blocks until done
    /// (usually well under a second; longer for very long recordings).
    ///
    /// Returns `Ok(None)` if no audio was ever delivered (the journal is
    /// deleted). If the recording already ended by itself (`PowerStop` /
    /// `Error`), returns that result. On error the journal is kept so that
    /// `Recorder::recover_orphans` can convert it later.
    pub fn stop(mut self) -> Result<Option<Saved>> {
        self.finish()
    }

    fn finish(&mut self) -> Result<Option<Saved>> {
        let Some(control) = self.control.take() else {
            return Ok(None);
        };
        self.shared.stop.store(true, Ordering::SeqCst);
        control.thread().unpark();
        control
            .join()
            .unwrap_or_else(|_| Err(anyhow!("The recorder thread crashed")))
    }
}

impl Drop for RecordingHandle {
    fn drop(&mut self) {
        if self.control.is_some() {
            match self.finish() {
                Ok(Some(s)) => log::warn!(
                    "recording dropped without stop(); saved {}",
                    s.m4a_path.display()
                ),
                Ok(None) => {}
                Err(e) => log::error!("recording dropped without stop(); {e:#}"),
            }
        }
    }
}

// The UI keeps the handle in its state and reads levels from other threads.
const _: () = {
    const fn send_sync<T: Send + Sync>() {}
    send_sync::<RecordingHandle>();
    send_sync::<Levels>();
    send_sync::<RecEvent>();
};

/// File name timestamp (`YYYYMMDDhhmmss`, local time) → `DateTime<Local>`.
fn parse_timestamp(ts: &str) -> DateTime<Local> {
    chrono::NaiveDateTime::parse_from_str(ts, output::TS_FORMAT)
        .ok()
        .and_then(|n| Local.from_local_datetime(&n).earliest())
        .unwrap_or_else(Local::now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finalize::tests::{temp_dir, test_pcm, write_journal};

    #[test]
    fn timestamp_round_trip() {
        let t = parse_timestamp("20261105123455");
        assert_eq!(t.format(output::TS_FORMAT).to_string(), "20261105123455");
    }

    /// A journal cut off mid-frame (as after `kill -9`) recovers to a valid
    /// M4A holding every complete packet; a broken journal is kept.
    #[test]
    fn recover_truncated_journal() {
        let dir = temp_dir("recover");
        let start = "20261105123455";
        let journal = output::journal_path(&dir, start);
        let pcm = test_pcm();
        write_journal(&journal, &pcm);

        // Cut the last ADTS frame in half.
        let mut data = std::fs::read(&journal).unwrap();
        let packets = journal::parse(&data);
        let last = packets.last().unwrap().clone();
        data.truncate(last.start + last.len() / 2);
        std::fs::write(&journal, &data).unwrap();
        let complete = journal::parse(&data).len();
        assert_eq!(complete, packets.len() - 1);

        // An empty journal (crash before any audio) is just removed.
        let empty = output::journal_path(&dir, "20261105120000");
        std::fs::write(&empty, b"").unwrap();
        // Garbage that is not ADTS at all cannot be converted and must be kept.
        let broken = output::journal_path(&dir, "20261105130000");
        std::fs::write(&broken, b"definitely not an ADTS stream").unwrap();

        let results = Recorder::recover_orphans(&dir);
        assert_eq!(results.len(), 2, "{results:?}");
        let saved = results[0].as_ref().unwrap();
        assert!(saved.recovered);
        assert!(!journal.exists(), "recovered journal is removed");
        assert!(!empty.exists(), "empty journal is removed");
        assert_eq!(
            saved.started_at.format(output::TS_FORMAT).to_string(),
            start
        );
        let name = saved.m4a_path.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("20261105123455_") && name.ends_with(".m4a"));

        // Frames = complete packets × 1024 − encoder priming; decoding agrees.
        let priming = encoder::AacEncoder::new().unwrap().info().priming as u64;
        assert_eq!(saved.frames, complete as u64 * 1024 - priming);
        assert_eq!(saved.duration_ms, saved.frames * 1000 / 24_000);
        let decoded = m4a::channel_levels(&saved.m4a_path, 1).unwrap().len() as u64;
        assert_eq!(decoded, saved.frames);
        let total = (pcm.len() / CHANNELS) as u64;
        assert!(total - saved.frames < 2048, "lost at most ~2 packets");
        // M4A box structure: ftyp first, then moov and mdat somewhere.
        let m4a = std::fs::read(&saved.m4a_path).unwrap();
        assert_eq!(&m4a[4..8], b"ftyp");
        let boxes = top_level_boxes(&m4a);
        assert!(
            boxes.contains(b"moov") && boxes.contains(b"mdat"),
            "{boxes:?}"
        );

        let err = results[1].as_ref().unwrap_err();
        assert_eq!(err.journal, broken);
        assert!(broken.exists(), "failed journal is kept");

        // Nothing left to do on a second run except the broken journal again.
        let again = Recorder::recover_orphans(&dir);
        assert_eq!(again.len(), 1);
        assert!(again[0].is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn locked_journal_is_skipped() {
        let dir = temp_dir("recover-locked");
        let path = output::journal_path(&dir, "20261105123455");
        let live = journal::Journal::create(&path).unwrap(); // holds the lock
        assert!(Recorder::recover_orphans(&dir).is_empty());
        assert!(path.exists());
        drop(live);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn clock_leaves_out_pauses() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let secs = |c: &Clock, s: u64| c.elapsed(at(s)).as_secs();
        let mut c = Clock::default();
        assert_eq!(secs(&c, 5), 0);
        assert!(c.running(at(10)));
        assert!(!c.running(at(11)));
        assert_eq!(secs(&c, 20), 10);
        c.pause(at(20));
        c.pause(at(25));
        assert_eq!(secs(&c, 80), 10);
        // Only counts again once audio arrives.
        assert!(!c.running(at(82)));
        assert_eq!(secs(&c, 90), 18);
        // Ended while paused.
        c.pause(at(90));
        c.end = Some(at(300));
        assert_eq!(secs(&c, 400), 18);
        // Paused before any audio arrived.
        let mut c = Clock::default();
        c.pause(at(1));
        assert!(c.running(at(5)));
        assert_eq!(secs(&c, 7), 2);
    }

    /// Needs real audio devices (and ideally permissions), so not run by default:
    /// `cargo test -p an-recorder -- --ignored`.
    #[test]
    #[ignore]
    fn live_single_instance_and_quick_stop() {
        let dir = temp_dir("live");
        let h = Recorder::start(&dir).unwrap();
        let second = Recorder::start(&dir);
        assert!(second.is_err(), "a second recording must be refused");
        std::thread::sleep(Duration::from_millis(1500));
        assert!(h.elapsed() > Duration::ZERO);
        let saved = h.stop().unwrap().expect("audio after 1.5 s");
        assert!(saved.m4a_path.exists() && !saved.recovered);
        assert!(saved.duration_ms > 500, "{saved:?}");

        // Free again after stop; stopping at once yields no file or a tiny one.
        let h = Recorder::start(&dir).unwrap();
        let quick = h.stop().unwrap();
        if let Some(s) = &quick {
            assert!(s.m4a_path.exists());
        }
        // Dropping a handle also stops it and frees the slot.
        drop(Recorder::start(&dir).unwrap());
        drop(Recorder::start(&dir).unwrap());
        let leftovers: Vec<_> = output::find_journals(&dir);
        assert!(leftovers.is_empty(), "{leftovers:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn top_level_boxes(data: &[u8]) -> Vec<[u8; 4]> {
        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos + 8 <= data.len() {
            let size = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
            out.push(data[pos + 4..pos + 8].try_into().unwrap());
            if size < 8 {
                break;
            }
            pos += size;
        }
        out
    }
}
