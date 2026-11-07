//! Detecting channels that deliver nothing but digital zeros.
//!
//! A real microphone always has some noise, and the system-audio tap delivers
//! exact zeros only when nothing plays *or* when the process lacks the
//! "System Audio Recording" permission. Exact zeros on the microphone almost
//! always mean the microphone permission is missing. Either way the user
//! should be told once, early in the recording.

use std::time::Duration;

use crate::audio::CHANNELS;

/// How long into the recording a channel may stay all-zero before it is reported.
pub const SILENT_AFTER: Duration = Duration::from_secs(5);

/// Which channels have delivered only digital zeros so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SilentChannels {
    pub mic: bool,
    pub system: bool,
}

/// Pure decision logic: feed it every captured block together with the
/// recording time reached at the end of that block. It answers at most once.
pub struct SilenceDetector {
    after: Duration,
    nonzero: [bool; CHANNELS],
    decided: bool,
}

impl SilenceDetector {
    pub fn new(after: Duration) -> Self {
        Self {
            after,
            nonzero: [false; CHANNELS],
            decided: false,
        }
    }

    /// Feed interleaved (mic, system) frames. `elapsed` is the recording time
    /// at the end of `block`. Returns `Some` exactly once: the first time
    /// `elapsed >= after` while at least one channel has never been non-zero.
    pub fn feed(&mut self, block: &[f32], elapsed: Duration) -> Option<SilentChannels> {
        if self.decided {
            return None;
        }
        if !self.nonzero.iter().all(|&n| n) {
            for frame in block.as_chunks::<CHANNELS>().0 {
                for (seen, &x) in self.nonzero.iter_mut().zip(frame) {
                    *seen |= x != 0.0;
                }
            }
        }
        if elapsed < self.after {
            return None;
        }
        self.decided = true;
        let silent = SilentChannels {
            mic: !self.nonzero[0],
            system: !self.nonzero[1],
        };
        (silent.mic || silent.system).then_some(silent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: usize = 240; // 10 ms at 24 kHz

    fn block(mic: f32, sys: f32) -> Vec<f32> {
        (0..BLOCK).flat_map(|_| [mic, sys]).collect()
    }

    /// Feed `secs` seconds of 10 ms blocks; collect every answer.
    fn run(d: &mut SilenceDetector, from_ms: u64, secs: u64, b: &[f32]) -> Vec<SilentChannels> {
        (1..=secs * 100)
            .filter_map(|i| d.feed(b, Duration::from_millis(from_ms + i * 10)))
            .collect()
    }

    #[test]
    fn both_silent_reported_once_after_5s() {
        let mut d = SilenceDetector::new(SILENT_AFTER);
        let zeros = block(0.0, 0.0);
        assert!(run(&mut d, 0, 4, &zeros).is_empty(), "nothing before 5 s");
        let got = run(&mut d, 4000, 10, &zeros);
        assert_eq!(
            got,
            vec![SilentChannels {
                mic: true,
                system: true
            }]
        );
    }

    #[test]
    fn only_system_silent() {
        let mut d = SilenceDetector::new(SILENT_AFTER);
        let got = run(&mut d, 0, 6, &block(1e-6, 0.0));
        assert_eq!(
            got,
            vec![SilentChannels {
                mic: false,
                system: true
            }]
        );
    }

    #[test]
    fn single_nonzero_sample_counts_as_signal() {
        let mut d = SilenceDetector::new(SILENT_AFTER);
        let mut b = block(0.0, 0.0);
        b[1] = -1e-9; // one system sample
        assert_eq!(d.feed(&b, Duration::from_millis(10)), None);
        let got = run(&mut d, 10, 6, &block(0.0, 0.0));
        assert_eq!(
            got,
            vec![SilentChannels {
                mic: true,
                system: false
            }]
        );
    }

    #[test]
    fn audio_on_both_never_reports() {
        let mut d = SilenceDetector::new(SILENT_AFTER);
        assert!(run(&mut d, 0, 20, &block(0.1, -0.1)).is_empty());
    }

    #[test]
    fn signal_arriving_before_deadline_clears_channel() {
        let mut d = SilenceDetector::new(SILENT_AFTER);
        assert!(run(&mut d, 0, 3, &block(0.0, 0.0)).is_empty());
        // Sound starts at 3 s on both channels: nothing to report at 5 s.
        assert!(run(&mut d, 3000, 5, &block(0.2, 0.2)).is_empty());
    }

    #[test]
    fn signal_after_deadline_does_not_retract() {
        let mut d = SilenceDetector::new(SILENT_AFTER);
        let got = run(&mut d, 0, 5, &block(0.0, 0.3));
        assert_eq!(got.len(), 1);
        assert!(run(&mut d, 5000, 5, &block(0.3, 0.3)).is_empty());
    }
}
