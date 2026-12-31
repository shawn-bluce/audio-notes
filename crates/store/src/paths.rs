//! Where things live: the shared iCloud library and this Mac's local data.

use std::fs;
use std::path::{Path, PathBuf};

use crate::atomic::write_json;
use crate::model::{LIBRARY_VERSION, LibraryFile};

/// Environment variable overriding the library root (development and tests).
pub const LIBRARY_ENV: &str = "AUDIO_NOTES_LIBRARY";
/// Environment variable overriding the local data dir (development and tests).
pub const LOCAL_ENV: &str = "AUDIO_NOTES_LOCAL";

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error(
        "iCloud Drive 未开启：找不到 {0}。请在\"系统设置 › Apple 账户 › iCloud\"中打开 iCloud Drive 后重新启动 App。"
    )]
    ICloudUnavailable(PathBuf),
    #[error("资料库版本 {found} 比本 App 支持的版本 {supported} 新，请升级 App。")]
    TooNew { found: u32, supported: u32 },
    #[error("资料库描述文件 {0} 无法解析：{1}")]
    BadLibraryFile(PathBuf, String),
    #[error("无法创建资料库目录 {0}：{1}")]
    Io(PathBuf, std::io::Error),
}

/// `~/Library/Mobile Documents/com~apple~CloudDocs`.
pub fn icloud_drive_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Mobile Documents/com~apple~CloudDocs"))
}

/// The library root to use: `$AUDIO_NOTES_LIBRARY`, else
/// `iCloud Drive/AudioNotes`. Fails when iCloud Drive is off; never falls back
/// to another location.
pub fn default_library_root() -> Result<PathBuf, OpenError> {
    if let Some(p) = std::env::var_os(LIBRARY_ENV) {
        return Ok(PathBuf::from(p));
    }
    let drive = icloud_drive_dir()
        .ok_or_else(|| OpenError::ICloudUnavailable(PathBuf::from("~/Library/Mobile Documents")))?;
    if !drive.is_dir() {
        return Err(OpenError::ICloudUnavailable(drive));
    }
    Ok(drive.join("AudioNotes"))
}

/// `~/Library/Application Support/AudioNotes` (or `$AUDIO_NOTES_LOCAL`):
/// device id, recording journals. Never synced.
pub fn local_data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os(LOCAL_ENV) {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Library/Application Support/AudioNotes")
}

/// Paths inside one library root.
#[derive(Debug, Clone)]
pub struct LibraryPaths {
    pub root: PathBuf,
}

impl LibraryPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        LibraryPaths { root: root.into() }
    }
    pub fn library_file(&self) -> PathBuf {
        self.root.join("library.json")
    }
    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn people(&self) -> PathBuf {
        self.root.join("people.txt")
    }
    pub fn hotwords(&self) -> PathBuf {
        self.root.join("hotwords.txt")
    }
    pub fn recordings(&self) -> PathBuf {
        self.root.join("recordings")
    }
    pub fn recording(&self, id: &str) -> PathBuf {
        self.recordings().join(id)
    }

    /// Creates the root, `recordings/` and `library.json` when missing, and
    /// refuses libraries written by a newer protocol version.
    pub fn ensure(&self) -> Result<(), OpenError> {
        fs::create_dir_all(self.recordings()).map_err(|e| OpenError::Io(self.recordings(), e))?;
        let lf = self.library_file();
        match fs::read(&lf) {
            Ok(bytes) => check_version(&lf, &bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => write_json(
                &lf,
                &LibraryFile {
                    version: LIBRARY_VERSION,
                },
            )
            .map_err(|e| OpenError::Io(lf, e)),
            Err(e) => Err(OpenError::Io(lf, e)),
        }
    }
}

/// Refuses a `library.json` (content `bytes`) of a newer protocol version.
pub(crate) fn check_version(path: &Path, bytes: &[u8]) -> Result<(), OpenError> {
    let found = serde_json::from_slice::<LibraryFile>(bytes)
        .map_err(|e| OpenError::BadLibraryFile(path.to_path_buf(), e.to_string()))?
        .version;
    if found > LIBRARY_VERSION {
        return Err(OpenError::TooNew {
            found,
            supported: LIBRARY_VERSION,
        });
    }
    Ok(())
}

/// Journal directory for in-progress recordings (local only).
pub fn journal_dir(local: &Path) -> PathBuf {
    local.join("journal")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_open_creates_layout() {
        let dir = tempfile::tempdir().unwrap();
        let p = LibraryPaths::new(dir.path().join("AudioNotes"));
        p.ensure().unwrap();
        assert!(p.recordings().is_dir());
        let lf: LibraryFile = serde_json::from_slice(&fs::read(p.library_file()).unwrap()).unwrap();
        assert_eq!(lf.version, 1);
        // Idempotent.
        p.ensure().unwrap();
    }

    #[test]
    fn newer_version_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = LibraryPaths::new(dir.path());
        fs::write(p.library_file(), br#"{"version":2}"#).unwrap();
        match p.ensure() {
            Err(OpenError::TooNew {
                found: 2,
                supported: 1,
            }) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
}
