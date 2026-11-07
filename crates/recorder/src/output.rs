//! File naming inside the journal directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const TS_FORMAT: &str = "%Y%m%d%H%M%S";
const JOURNAL_SUFFIX: &str = "_recording.aac";

/// Local time as used in file names: `YYYYMMDDhhmmss`.
pub fn timestamp(t: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t.max(SystemTime::UNIX_EPOCH))
        .format(TS_FORMAT)
        .to_string()
}

/// Crash-safe stream written while recording (end time unknown yet).
pub fn journal_path(dir: &Path, start: &str) -> PathBuf {
    dir.join(format!("{start}{JOURNAL_SUFFIX}"))
}

/// Final recording: `<start>_<end>.m4a`.
pub fn final_path(dir: &Path, start: &str, end: &str) -> PathBuf {
    dir.join(format!("{start}_{end}.m4a"))
}

/// `path`, or `<stem>-<n>.<ext>` with the smallest `n` that does not exist yet
/// (two recordings within the same second must not overwrite each other).
pub fn unique(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    (1..)
        .map(|n| path.with_file_name(format!("{stem}-{n}.{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(path)
}

/// Start timestamp of a journal left behind by an interrupted recording.
pub fn journal_start(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let start = name.strip_suffix(JOURNAL_SUFFIX)?;
    (start.len() == 14 && start.bytes().all(|b| b.is_ascii_digit())).then(|| start.to_string())
}

/// Journals of interrupted recordings in `dir` (live ones are filtered out later by their lock).
pub fn find_journals(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| journal_start(p).is_some())
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let d = Path::new("/tmp");
        let f = final_path(d, "20261105123455", "20261105125623");
        assert_eq!(f, PathBuf::from("/tmp/20261105123455_20261105125623.m4a"));
        let j = journal_path(d, "20261105123455");
        assert_eq!(j, PathBuf::from("/tmp/20261105123455_recording.aac"));
        assert_eq!(journal_start(&j).as_deref(), Some("20261105123455"));
        assert_eq!(journal_start(Path::new("/tmp/x_recording.aac")), None);
    }

    #[test]
    fn unique_names() {
        let dir = std::env::temp_dir().join(format!("an-recorder-unique-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = final_path(&dir, "20261105123455", "20261105123455");
        assert_eq!(unique(p.clone()), p);
        fs::write(&p, b"").unwrap();
        let p1 = unique(p.clone());
        assert_eq!(p1, dir.join("20261105123455_20261105123455-1.m4a"));
        fs::write(&p1, b"").unwrap();
        assert_eq!(unique(p), dir.join("20261105123455_20261105123455-2.m4a"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
