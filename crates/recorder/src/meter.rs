//! Live input levels: the writer thread publishes, any thread reads.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::audio::{CHANNELS, SAMPLE_RATE, power_db};

/// Lowest level reported, in dBFS (also what "no signal" reads as).
pub const SILENCE_DB: f32 = -100.0;
/// Bottom of the 0..1 meter scale (`Levels::mic` / `Levels::system`).
pub const METER_FLOOR_DB: f32 = -60.0;
/// Levels are published once per this many frames (50 ms).
const WINDOW_FRAMES: u64 = (SAMPLE_RATE * 0.05) as u64;
/// A level older than this (no audio arriving, e.g. while reconnecting) reads as silence.
const STALE_AFTER: Duration = Duration::from_millis(300);

/// Current RMS level of each channel, measured on the captured audio *before*
/// gain control (so it shows what the devices deliver).
///
/// Values are dBFS in `[-100, 0]` (`SILENCE_DB` = nothing / pure digital zero),
/// each averaged over the most recent 50 ms window. `mic()` / `system()` map
/// the same values to `0.0..=1.0` on a -60..0 dBFS scale for meters. All
/// readers are lock-free and may be called from any thread.
pub struct Levels {
    /// Sum of squares per channel and frame count of the window being filled
    /// (writer thread only; not real-time, so a mutex is fine).
    acc: Mutex<([f64; CHANNELS], u64)>,
    /// Last published level per channel, as `f32` bits.
    db: [AtomicU32; CHANNELS],
    /// Milliseconds since `epoch` of the last publish (0 = never).
    updated_ms: AtomicU64,
    epoch: Instant,
    /// Frames so far in which each channel was not exactly zero.
    signal: [AtomicU64; CHANNELS],
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            acc: Mutex::new(([0.0; CHANNELS], 0)),
            db: [const { AtomicU32::new(SILENCE_DB.to_bits()) }; CHANNELS],
            updated_ms: AtomicU64::new(0),
            epoch: Instant::now(),
            signal: [const { AtomicU64::new(0) }; CHANNELS],
        }
    }
}

impl Levels {
    /// Accumulate interleaved (mic, system) frames; publishes every 50 ms of audio.
    pub(crate) fn record(&self, frames: &[f32]) {
        let mut acc = self.acc.lock().unwrap_or_else(|e| e.into_inner());
        let mut signal = [0u64; CHANNELS];
        for frame in frames.as_chunks::<CHANNELS>().0 {
            for ((a, n), &x) in acc.0.iter_mut().zip(signal.iter_mut()).zip(frame) {
                *a += (x as f64) * (x as f64);
                *n += (x != 0.0) as u64;
            }
            acc.1 += 1;
            if acc.1 >= WINDOW_FRAMES {
                let n = acc.1 as f64;
                for (slot, sum) in self.db.iter().zip(acc.0) {
                    let db = power_db((sum / n) as f32).max(SILENCE_DB);
                    slot.store(db.to_bits(), Ordering::Relaxed);
                }
                let ms = self.epoch.elapsed().as_millis().max(1) as u64;
                self.updated_ms.store(ms, Ordering::Relaxed);
                *acc = ([0.0; CHANNELS], 0);
            }
        }
        for (total, n) in self.signal.iter().zip(signal) {
            if n > 0 {
                total.fetch_add(n, Ordering::Relaxed);
            }
        }
    }

    fn channel_db(&self, ch: usize) -> f32 {
        let updated = self.updated_ms.load(Ordering::Relaxed);
        let now = self.epoch.elapsed().as_millis() as u64;
        if updated == 0 || now.saturating_sub(updated) > STALE_AFTER.as_millis() as u64 {
            return SILENCE_DB;
        }
        f32::from_bits(self.db[ch].load(Ordering::Relaxed))
    }

    /// Microphone (left channel) level in dBFS, `[-100, 0]`.
    pub fn mic_db(&self) -> f32 {
        self.channel_db(0)
    }

    /// System audio (right channel) level in dBFS, `[-100, 0]`.
    pub fn system_db(&self) -> f32 {
        self.channel_db(1)
    }

    /// Microphone level as a meter fraction `0.0..=1.0` (-60 dBFS → 0, 0 dBFS → 1).
    pub fn mic(&self) -> f32 {
        meter_fraction(self.mic_db())
    }

    /// System audio level as a meter fraction `0.0..=1.0` (-60 dBFS → 0, 0 dBFS → 1).
    pub fn system(&self) -> f32 {
        meter_fraction(self.system_db())
    }

    /// Captured microphone frames so far that were not exactly zero.
    pub fn mic_signal_frames(&self) -> u64 {
        self.signal[0].load(Ordering::Relaxed)
    }

    /// Captured system-audio frames so far that were not exactly zero. The
    /// system tap delivers exact zeros both when nothing plays and when the
    /// "System Audio Recording" permission is missing; a sound played on
    /// purpose tells the two apart (it raises this count only with permission).
    pub fn system_signal_frames(&self) -> u64 {
        self.signal[1].load(Ordering::Relaxed)
    }
}

/// Map dBFS to `0.0..=1.0` on a `METER_FLOOR_DB..0` scale.
pub fn meter_fraction(db: f32) -> f32 {
    ((db - METER_FLOOR_DB) / -METER_FLOOR_DB).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishes_per_window() {
        let l = Levels::default();
        assert_eq!(l.mic_db(), SILENCE_DB);
        // Full-scale square wave on the mic (0 dBFS), half amplitude on system (≈ -6 dBFS).
        let block: Vec<f32> = (0..WINDOW_FRAMES)
            .flat_map(|i| {
                let s = if i % 2 == 0 { 1.0 } else { -1.0 };
                [s, s * 0.5]
            })
            .collect();
        l.record(&block);
        assert!(l.mic_db().abs() < 0.01, "{}", l.mic_db());
        assert!((l.system_db() + 6.02).abs() < 0.05, "{}", l.system_db());
        assert_eq!(l.mic(), 1.0);
        assert!((l.system() - 0.9).abs() < 0.01);
        l.record(&vec![0.0; WINDOW_FRAMES as usize * CHANNELS]);
        assert_eq!(l.mic_db(), SILENCE_DB);
        assert_eq!(l.mic(), 0.0);
    }

    #[test]
    fn counts_non_zero_frames_per_channel() {
        let l = Levels::default();
        l.record(&[0.0, 0.0, 0.1, 0.0, 0.0, 0.0]);
        assert_eq!((l.mic_signal_frames(), l.system_signal_frames()), (1, 0));
        l.record(&[0.0, -0.001, 0.2, 0.3]);
        assert_eq!((l.mic_signal_frames(), l.system_signal_frames()), (2, 2));
    }
}
