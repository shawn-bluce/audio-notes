//! iCloud "Optimize Mac Storage" may evict audio files, leaving a dataless
//! placeholder. Before playing, transcribing or exporting audio we ask iCloud
//! to download it and wait.

use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};

/// `SF_DATALESS` from `<sys/stat.h>`.
const SF_DATALESS: u32 = 0x4000_0000;

/// True when `path` is an iCloud placeholder whose content is not on disk.
pub fn is_dataless(path: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: valid C string and out pointer.
    if unsafe { libc::lstat(c.as_ptr(), &mut st) } != 0 {
        return false;
    }
    st.st_flags & SF_DATALESS != 0
}

fn start_download(path: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let ns_path = NSString::from_str(&path.to_string_lossy());
    let url = NSURL::fileURLWithPath(&ns_path);
    let fm = NSFileManager::defaultManager();
    fm.startDownloadingUbiquitousItemAtURL_error(&url)
        .map_err(|e| e.localizedDescription().to_string())
}

/// Makes sure the content of `path` is local, downloading it from iCloud if
/// needed. Blocks up to `timeout`; call from a background thread.
pub fn ensure_local(path: &Path, timeout: Duration) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("音频文件不存在：{}", path.display()));
    }
    if !is_dataless(path) {
        return Ok(());
    }
    log::info!("downloading {} from iCloud", path.display());
    if let Err(e) = start_download(path) {
        log::warn!("startDownloadingUbiquitousItem failed: {e}; trying brctl");
        let ok = std::process::Command::new("/usr/bin/brctl")
            .arg("download")
            .arg(path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return Err(format!("音频无法从 iCloud 下载：{e}"));
        }
    }
    let start = Instant::now();
    while is_dataless(path) {
        if start.elapsed() >= timeout {
            return Err("音频无法从 iCloud 下载：等待超时，请检查网络".into());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regular_file_is_local() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.m4a");
        std::fs::write(&p, b"x").unwrap();
        assert!(!is_dataless(&p));
        assert!(ensure_local(&p, Duration::from_secs(1)).is_ok());
    }

    #[test]
    fn missing_file_errors() {
        assert!(ensure_local(Path::new("/nonexistent/a.m4a"), Duration::from_secs(1)).is_err());
    }
}
