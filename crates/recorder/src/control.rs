//! The control thread of one recording (arec's `main` loop as a library).
//!
//! It owns everything that is not `Send` (the capture sessions, the power
//! notifications), sets the recording up, ticks every 100 ms (power stop,
//! device polling, first-audio timestamp) and finally stops and saves. Both
//! `RecordingHandle::stop` and a power stop end up in the same shutdown path.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use chrono::{DateTime, Local};

use crate::encoder::{AAC_BITRATE, AacEncoder};
use crate::events::Events;
use crate::journal::Journal;
use crate::meter::Levels;
use crate::power::Power;
use crate::session::Supervisor;
use crate::{RecEvent, Saved, Shared, agc, audio, finalize, output, writer};

const TICK: Duration = Duration::from_millis(100);
/// Log diagnostics every this many ticks.
const DEBUG_EVERY_TICKS: u64 = 10;

/// Inputs for the control thread.
pub struct Context {
    pub dir: PathBuf,
    pub levels: Arc<Levels>,
    pub shared: Arc<Shared>,
    pub events: Events,
}

/// Why the recording loop ended.
enum Cause {
    /// `RecordingHandle::stop` (or drop).
    Requested,
    /// Lid closed / system sleep.
    Power(&'static str),
    /// The writer thread failed (disk error…).
    WriterFailed,
}

/// Everything a running recording consists of.
struct Recording {
    devices: Supervisor,
    power: Power,
    writer: JoinHandle<Result<(u64, std::fs::File)>>,
    writer_done: Arc<AtomicBool>,
    writer_failed: Arc<AtomicBool>,
    journal_path: PathBuf,
    started: DateTime<Local>,
}

/// Thread body. Reports the setup result on `ready`; returns the final result
/// (which `RecordingHandle::stop` hands to the caller).
pub fn run(ctx: Context, ready: SyncSender<Result<()>>) -> Result<Option<Saved>> {
    let mut rec = match setup(&ctx) {
        Ok(rec) => rec,
        Err(e) => {
            let _ = ready.send(Err(e));
            return Ok(None);
        }
    };
    let _ = ready.send(Ok(()));
    let (cause, audio_start) = tick_loop(&ctx, &mut rec);
    let result = shutdown(&ctx, rec, audio_start);
    match cause {
        Cause::Requested => {}
        Cause::Power(reason) => ctx.events.send(RecEvent::PowerStop(reason.to_string())),
        Cause::WriterFailed => {
            let msg = match &result {
                Err(e) => format!("{e:#}"),
                Ok(_) => "Writing audio failed".to_string(),
            };
            ctx.events.send(RecEvent::Error(msg));
        }
    }
    result
}

fn setup(ctx: &Context) -> Result<Recording> {
    let (tx, rx) = mpsc::channel();
    let mut devices = Supervisor::new(tx, ctx.events.clone())?;
    let started = Local::now();
    let journal_path = output::journal_path(&ctx.dir, &ts(&started));
    let encoder = AacEncoder::new()?;
    let journal = Journal::create(&journal_path)?;
    let power = Power::new();
    log_spec(&devices, &journal_path, &power);

    let writer_done = Arc::new(AtomicBool::new(false));
    let writer_failed = Arc::new(AtomicBool::new(false));
    let spawned = {
        let (levels, events) = (ctx.levels.clone(), ctx.events.clone());
        let (done, failed) = (writer_done.clone(), writer_failed.clone());
        thread::Builder::new()
            .name("an-recorder-writer".into())
            .spawn(move || {
                let r = writer::run(rx, encoder, journal, &levels, &events, &done);
                if let Err(e) = &r {
                    log::error!("writer failed: {e:#}");
                    failed.store(true, Ordering::SeqCst); // abort recording on disk errors
                }
                r
            })
    };
    let writer = match spawned {
        Ok(w) => w,
        Err(e) => {
            let _ = std::fs::remove_file(&journal_path);
            return Err(anyhow!(e).context("Starting the writer thread"));
        }
    };

    if let Err(e) = devices.start() {
        drop(devices);
        writer_done.store(true, Ordering::SeqCst);
        let _ = writer.join();
        let _ = std::fs::remove_file(&journal_path);
        return Err(e);
    }
    Ok(Recording {
        devices,
        power,
        writer,
        writer_done,
        writer_failed,
        journal_path,
        started,
    })
}

/// Runs until a stop is requested or forced. Returns the cause and the time
/// of the first audio, if any arrived.
fn tick_loop(ctx: &Context, rec: &mut Recording) -> (Cause, Option<DateTime<Local>>) {
    let mut ticks = 0u64;
    let mut audio_start: Option<DateTime<Local>> = None;
    let cause = loop {
        if ctx.shared.stop.load(Ordering::SeqCst) {
            break Cause::Requested;
        }
        if rec.writer_failed.load(Ordering::SeqCst) {
            break Cause::WriterFailed;
        }
        if let Some(reason) = rec.power.stop_reason() {
            log::info!("{reason}: stopping and saving");
            break Cause::Power(reason);
        }
        // `stop()` unparks us, so a stop request is handled immediately.
        thread::park_timeout(TICK);
        ticks += 1;
        let paused = ctx.shared.pause.load(Ordering::SeqCst);
        if paused != rec.devices.is_paused() {
            log::info!("{}", if paused { "paused" } else { "continuing" });
            rec.devices.set_paused(paused);
            if paused {
                // `running` below may just have undone what the handle did.
                ctx.shared.clock().pause(Instant::now());
            }
        }
        if !paused && rec.devices.has_audio() && ctx.shared.clock().running(Instant::now()) {
            let now = Local::now();
            audio_start = Some(now);
            let (mic, output) = rec.devices.device_names().unwrap_or_default();
            ctx.events.send(RecEvent::Started {
                at: now,
                mic,
                output,
            });
        }
        rec.devices.poll();
        if ticks.is_multiple_of(DEBUG_EVERY_TICKS) {
            log::debug!(
                "{} dropped={}",
                rec.devices.debug_line(),
                rec.devices.dropped_frames()
            );
        }
    };
    (cause, audio_start)
}

/// Stop IO first, then let the writer drain everything and flush the journal,
/// remux it into M4A, and only then let a pending system sleep proceed.
fn shutdown(
    ctx: &Context,
    rec: Recording,
    audio_start: Option<DateTime<Local>>,
) -> Result<Option<Saved>> {
    let Recording {
        devices,
        mut power,
        writer,
        writer_done,
        journal_path,
        started,
        ..
    } = rec;
    let end = Local::now();
    {
        let mut clock = ctx.shared.clock();
        if clock.first.is_some() {
            clock.end = Some(Instant::now());
        }
    }
    let dropped = devices.dropped_frames();
    drop(devices);
    writer_done.store(true, Ordering::SeqCst);
    let joined = writer
        .join()
        .unwrap_or_else(|_| Err(anyhow!("The writer thread crashed")))
        .context("Writing audio failed");

    let result = match joined {
        Err(e) => Err(keep_journal(e, &journal_path)),
        Ok((0, lock)) => {
            drop(lock);
            let _ = std::fs::remove_file(&journal_path);
            log::info!("no audio was recorded; nothing saved");
            Ok(None)
        }
        Ok((frames, lock)) => {
            let started_at = audio_start.unwrap_or(started);
            let dst = output::unique(output::final_path(&ctx.dir, &ts(&started_at), &ts(&end)));
            let r = finalize::remux(&journal_path, &dst, Some(frames))
                .with_context(|| format!("Saving {} failed", dst.display()));
            drop(lock);
            match r {
                Ok(r) => {
                    if dropped > 0 {
                        log::warn!("{dropped} frames dropped (writer fell behind)");
                    }
                    log::info!("saved {} ({} frames)", r.path.display(), r.frames);
                    Ok(Some(Saved::new(r.path, started_at, r.frames, false)))
                }
                Err(e) => Err(keep_journal(e, &journal_path)),
            }
        }
    };
    // The recording is safe on disk (or kept as a journal): a pending system
    // sleep may go ahead now, and idle sleep is allowed again.
    power.release();
    drop(power);
    result
}

fn keep_journal(e: anyhow::Error, journal: &Path) -> anyhow::Error {
    log::error!("{e:#}");
    e.context(format!(
        "everything recorded so far is kept in {} and will be recovered on the next start",
        journal.display()
    ))
}

fn ts(t: &DateTime<Local>) -> String {
    t.format(output::TS_FORMAT).to_string()
}

fn log_spec(devices: &Supervisor, journal: &Path, power: &Power) {
    log::info!(
        "recording: AAC-LC {} kbps stereo {} kHz M4A; left = microphone, right = system \
         audio; per-channel AGC (target {} dBFS)",
        AAC_BITRATE / 1000,
        audio::SAMPLE_RATE / 1000.0,
        agc::TARGET_DB
    );
    if let Some(s) = devices.session() {
        log::info!(
            "capture {} Hz Float32; microphone: {}; system: all apps (output: {})",
            s.rate(),
            s.mic.name,
            s.output.name
        );
    }
    log::info!("power: {}", power.summary());
    log::info!("journal: {}", journal.display());
}
