//! Atomic file writes: write a hidden temp file in the same directory, fsync,
//! then rename over the target. Readers never see a half-written file.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, SystemTime};

use rand::Rng;
use serde::Serialize;

/// Marker inside temp file names: `.<name>.tmp-<rand>`.
const TMP_MARK: &str = ".tmp-";

/// Atomically replaces `path` with `bytes`. The parent directory must already
/// exist; it is never created here, so a write into a deleted recording fails
/// instead of resurrecting it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_with_mode(path, bytes, 0o666) // less the umask, as usual
}

/// [`write_atomic`] for a file that only this user may read.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_with_mode(path, bytes, 0o600)
}

fn write_with_mode(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let suffix: u32 = rand::thread_rng().r#gen();
    let tmp = dir.join(format!(".{name}{TMP_MARK}{suffix:08x}"));
    let result = (|| {
        let mut f = File::options()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Serializes `value` as pretty JSON and writes it atomically.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    bytes.push(b'\n');
    write_atomic(path, &bytes)
}

/// Copies `src` to `dst` atomically (temp copy + fsync + rename).
pub fn copy_atomic(src: &Path, dst: &Path) -> io::Result<()> {
    let dir = dst
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    let name = dst.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let suffix: u32 = rand::thread_rng().r#gen();
    let tmp = dir.join(format!(".{name}{TMP_MARK}{suffix:08x}"));
    let result = (|| {
        fs::copy(src, &tmp)?;
        File::open(&tmp)?.sync_all()?;
        fs::rename(&tmp, dst)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// True for names produced by [`write_atomic`].
pub fn is_temp_name(name: &str) -> bool {
    name.starts_with('.') && name.contains(TMP_MARK)
}

/// Removes leftover temp files in `dir` older than `min_age` (another Mac may
/// still be about to rename a fresh one). Returns how many were removed.
pub fn cleanup_temp(dir: &Path, min_age: Duration) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let now = SystemTime::now();
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !is_temp_name(name) {
            continue;
        }
        let old_enough = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| now.duration_since(t).unwrap_or_default() >= min_age)
            .unwrap_or(true);
        if old_enough && fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_replaces_content() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("meta.json");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        // No temp files left behind.
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names.len(), 1);
    }

    #[test]
    fn failed_write_keeps_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("meta.json");
        write_atomic(&p, b"good").unwrap();
        // Make the rename fail: a non-empty directory sits where the target
        // would go in a second path, simulating a crash before rename.
        let blocked = dir.path().join("blocked");
        fs::create_dir(&blocked).unwrap();
        fs::write(blocked.join("x"), b"x").unwrap();
        assert!(write_atomic(&blocked, b"new").is_err());
        assert_eq!(fs::read(&p).unwrap(), b"good");
        // The failed write cleaned its temp file up.
        let temps = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| is_temp_name(e.file_name().to_str().unwrap()))
            .count();
        assert_eq!(temps, 0);
    }

    #[test]
    fn write_into_missing_dir_fails() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("gone").join("meta.json");
        assert!(write_atomic(&p, b"x").is_err());
        assert!(!dir.path().join("gone").exists());
    }

    #[test]
    fn cleanup_removes_leftover_temp() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".meta.json.tmp-0000abcd"), b"half").unwrap();
        fs::write(dir.path().join("meta.json"), b"{}").unwrap();
        assert_eq!(cleanup_temp(dir.path(), Duration::ZERO), 1);
        assert!(dir.path().join("meta.json").exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn cleanup_keeps_fresh_temp() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".meta.json.tmp-0000abcd"), b"half").unwrap();
        assert_eq!(cleanup_temp(dir.path(), Duration::from_secs(60)), 0);
    }
}
