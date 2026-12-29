//! The start-of-recording cue that doubles as a system-audio permission probe.
//!
//! The system-audio tap delivers exact zeros both when nothing is playing and
//! when the "System Audio Recording" permission is missing, so silence alone
//! proves nothing (you may be recording a voice memo, or the meeting has not
//! started). Right after a recording starts we play a short, quiet chime
//! through the normal output; if the tap captures any of it the permission is
//! fine. Only when the chime does not show up do we suspect the permission.
//!
//! The chime is played by `afplay` (a separate process, captured by the global
//! tap like any other app) so playback needs no audio code here.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const RATE: u32 = 48_000;

/// A soft two-note chime (E6 → A6, ~0.22 s, about -24 dBFS peak).
pub fn chime_wav() -> Vec<u8> {
    let notes: [(f32, f32); 2] = [(1318.5, 0.09), (1760.0, 0.13)];
    let amp = 0.06_f32;
    let fade = (RATE as f32 * 0.012) as usize;
    let mut samples: Vec<i16> = Vec::new();
    for (freq, secs) in notes {
        let n = (RATE as f32 * secs) as usize;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            // Raised-cosine fades so the note starts and ends without a click.
            let env = if i < fade {
                0.5 - 0.5 * (std::f32::consts::PI * i as f32 / fade as f32).cos()
            } else if i > n - fade {
                0.5 - 0.5 * (std::f32::consts::PI * (n - i) as f32 / fade as f32).cos()
            } else {
                1.0
            };
            let x = (2.0 * std::f32::consts::PI * freq * t).sin() * amp * env;
            samples.push((x * i16::MAX as f32) as i16);
        }
    }
    wav_mono16(&samples)
}

fn wav_mono16(samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut v = Vec::with_capacity(44 + data_len as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&1u16.to_le_bytes()); // mono
    v.extend_from_slice(&RATE.to_le_bytes());
    v.extend_from_slice(&(RATE * 2).to_le_bytes()); // byte rate
    v.extend_from_slice(&2u16.to_le_bytes()); // block align
    v.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

/// Writes the chime under `local_dir` (once) and plays it; blocks until
/// playback has finished (a fraction of a second).
pub fn play_chime(local_dir: &Path) -> std::io::Result<()> {
    let path = chime_path(local_dir);
    let wav = chime_wav();
    if std::fs::read(&path).ok().as_deref() != Some(wav.as_slice()) {
        std::fs::create_dir_all(local_dir)?;
        let mut f = std::fs::File::create(&path)?;
        f.write_all(&wav)?;
    }
    let status = Command::new("/usr/bin/afplay").arg(&path).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "afplay exited with {status}"
        )))
    }
}

fn chime_path(local_dir: &Path) -> PathBuf {
    local_dir.join("start-chime.wav")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chime_is_a_valid_quiet_wav() {
        let w = chime_wav();
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        let data_len = u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize;
        assert_eq!(w.len(), 44 + data_len);
        let samples: Vec<i16> = w[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
        // Audible but quiet, and never digital silence.
        assert!(peak > 1000 && peak < 3000, "peak {peak}");
        assert_eq!(samples[0], 0);
        let secs = samples.len() as f32 / RATE as f32;
        assert!((0.15..0.4).contains(&secs), "{secs}");
    }
}
