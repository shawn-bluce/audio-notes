//! Turning a recording journal into the final file: `remux` converts the ADTS
//! journal into `<start>_<end>.m4a` (lossless, no re-encoding).
//!
//! Also used at startup to rescue journals left behind by a crash.

use anyhow::{Context, Result, bail};
use std::fs::File;
use std::path::{Path, PathBuf};

use crate::encoder::AacEncoder;
use crate::{journal, m4a, output};

/// A finished recording.
pub struct Remuxed {
    pub path: PathBuf,
    /// Audio length in frames.
    pub frames: u64,
}

/// Remux `journal` into `dst` and delete the journal. `frames` is the exact
/// audio length if known (otherwise derived from the packet count).
pub fn remux(journal_path: &Path, dst: &Path, frames: Option<u64>) -> Result<Remuxed> {
    // A fresh encoder with identical settings describes the stream (cookie, priming).
    let info = AacEncoder::new()?.info().clone();
    let data = std::fs::read(journal_path)
        .with_context(|| format!("Reading {}", journal_path.display()))?;
    let packets = journal::parse(&data);
    if packets.is_empty() {
        bail!("{} contains no audio", journal_path.display());
    }
    let available = (packets.len() as u64 * info.format.frames_per_packet as u64)
        .saturating_sub(info.priming as u64);
    let frames = frames.map_or(available, |f| f.min(available));
    m4a::write(dst, &info, &data, &packets, frames)?;
    std::fs::remove_file(journal_path)
        .with_context(|| format!("Removing {}", journal_path.display()))?;
    Ok(Remuxed {
        path: dst.to_owned(),
        frames,
    })
}

/// A journal left behind by a recording that never finished.
pub struct Orphan {
    pub journal: PathBuf,
    pub start: String,
    pub end: String,
    /// Holds the journal's lock while we convert it.
    _lock: File,
}

/// Journals in `dir` whose recorder is gone (live recordings hold a lock).
pub fn orphans(dir: &Path) -> Vec<Orphan> {
    output::find_journals(dir)
        .into_iter()
        .filter_map(|journal| {
            let start = output::journal_start(&journal)?;
            let file = File::open(&journal).ok()?;
            file.try_lock().ok()?;
            // The last write is the best estimate of when the recording ended.
            let modified = file.metadata().and_then(|m| m.modified()).ok()?;
            Some(Orphan {
                journal,
                start,
                end: output::timestamp(modified),
                _lock: file,
            })
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::audio::{CHANNELS, SAMPLE_RATE};
    use crate::journal::Journal;

    /// A fresh temporary directory for one test.
    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("an-recorder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// sound(3 s) | silence(8 s) | sound(3 s), stereo, at the pipeline rate.
    pub(crate) fn test_pcm() -> Vec<f32> {
        let rate = SAMPLE_RATE as usize;
        let mut pcm = Vec::new();
        for (secs, amp) in [(3, 0.2f32), (8, 0.0), (3, 0.2)] {
            for i in 0..secs * rate {
                let s = amp * (i as f32 * 300.0 * std::f32::consts::TAU / rate as f32).sin();
                pcm.extend_from_slice(&[s, s * 0.5]);
            }
        }
        pcm
    }

    /// Encode `pcm` through the real encoder into a journal at `path`.
    pub(crate) fn write_journal(path: &Path, pcm: &[f32]) {
        let mut enc = AacEncoder::new().unwrap();
        let mut journal = Journal::create(path).unwrap();
        let mut sink = |p: &[u8]| journal.append(p);
        for chunk in pcm.chunks(4096) {
            enc.encode(chunk, &mut sink).unwrap();
        }
        enc.finish(&mut sink).unwrap();
        drop(journal.close().unwrap());
    }

    /// The real encoder → journal → remux path, decoded back.
    #[test]
    fn end_to_end_remux() {
        let dir = temp_dir("finalize");
        let journal_path = dir.join("j.aac");
        let pcm = test_pcm();
        let frames = (pcm.len() / CHANNELS) as u64;
        write_journal(&journal_path, &pcm);

        let rec = remux(&journal_path, &dir.join("full.m4a"), Some(frames)).unwrap();
        assert!(
            !journal_path.exists(),
            "journal should be removed after remux"
        );
        assert_eq!(rec.frames, frames);
        let rate = SAMPLE_RATE as usize;
        let levels = m4a::channel_levels(&rec.path, rate).unwrap();
        assert_eq!(levels.len(), 14, "decoded length should be exactly 14 s");
        // Second 5 is inside the silence, second 1 is not.
        assert!(levels[5][0] < 1e-6, "{:?}", levels[5]);
        assert!(
            levels[1][0] > 1e-3 && levels[1][1] > 1e-4,
            "{:?}",
            levels[1]
        );
        // Exact frame count after priming/padding trimming.
        let decoded = m4a::channel_levels(&rec.path, 1).unwrap().len() as u64;
        assert_eq!(decoded, frames);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn empty_journal_is_rejected_and_kept() {
        let dir = temp_dir("finalize-empty");
        let j = dir.join("j.aac");
        std::fs::write(&j, b"").unwrap();
        assert!(remux(&j, &dir.join("x.m4a"), None).is_err());
        assert!(j.exists());
        assert!(!dir.join("x.m4a").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
