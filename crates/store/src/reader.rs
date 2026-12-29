//! Reading the library without changing it, for programs that only look at it
//! (the MCP server). [`crate::Library`] tidies up as it reads: it creates
//! folders, merges conflict copies and removes temp files and orphans. This
//! reader never does; both parse a folder with the same code.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::conflict::{FileEntry, list_files};
use crate::library::{
    CorruptFile, Recording, TranscriptData, read_recording, sort_recordings, unknown_meta,
};
use crate::model::{EditsFile, JobFile, LIBRARY_VERSION, LibraryFile};
use crate::paths::{LibraryPaths, OpenError};

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("找不到资料库 {0}。请先在这台 Mac 上打开一次 AudioNotes，或等 iCloud 同步完成。")]
    Missing(PathBuf),
    #[error("没有权限读取 {0}")]
    Denied(PathBuf),
    #[error(transparent)]
    Open(#[from] OpenError),
    #[error("无法读取 {0}：{1}")]
    Io(PathBuf, io::Error),
}

impl ReadError {
    fn new(path: &Path, e: io::Error) -> ReadError {
        match e.kind() {
            io::ErrorKind::NotFound => ReadError::Missing(path.to_path_buf()),
            io::ErrorKind::PermissionDenied => ReadError::Denied(path.to_path_buf()),
            _ => ReadError::Io(path.to_path_buf(), e),
        }
    }
}

/// Reads recordings from disk. Every call looks at the disk again; a folder
/// is parsed again only when a file in it changed.
pub struct LibraryReader {
    paths: LibraryPaths,
    cache: Mutex<HashMap<String, Cached>>,
}

#[derive(Clone)]
struct Cached {
    /// The folder listing the recording was parsed from.
    files: Vec<FileEntry>,
    rec: Arc<Recording>,
}

impl LibraryReader {
    /// Touches nothing: a missing library is reported by the reading calls.
    pub fn new(paths: LibraryPaths) -> LibraryReader {
        LibraryReader {
            paths,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// All recordings, newest first. Blocking, like [`Self::get`]; reading a
    /// file evicted by iCloud downloads it.
    pub fn list(&self) -> Result<Vec<Arc<Recording>>, ReadError> {
        self.check()?;
        let dir = self.paths.recordings();
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            // Not synced yet, like library.json below.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ReadError::new(&dir, e)),
        };
        let old = self.cache.lock().unwrap().clone();
        let mut new = HashMap::new();
        for entry in entries {
            let entry = entry.map_err(|e| ReadError::new(&dir, e))?;
            let Ok(id) = entry.file_name().into_string() else {
                continue;
            };
            if id.starts_with('.') || !entry.path().is_dir() {
                continue;
            }
            if let Some(c) = self.load(&id, old.get(&id)) {
                new.insert(id, c);
            }
        }
        let mut recs: Vec<_> = new.values().map(|c| c.rec.clone()).collect();
        sort_recordings(&mut recs);
        *self.cache.lock().unwrap() = new;
        Ok(recs)
    }

    /// One recording; `None` when there is none with this id. `id` may come
    /// from anywhere: anything but a plain folder name finds nothing.
    pub fn get(&self, id: &str) -> Result<Option<Arc<Recording>>, ReadError> {
        self.check()?;
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if id.is_empty() || !id.chars().all(plain) || !self.paths.recording(id).is_dir() {
            return Ok(None);
        }
        let old = self.cache.lock().unwrap().get(id).cloned();
        let found = self.load(id, old.as_ref());
        let mut cache = self.cache.lock().unwrap();
        match &found {
            Some(c) => cache.insert(id.to_string(), c.clone()),
            None => cache.remove(id),
        };
        Ok(found.map(|c| c.rec))
    }

    /// Refuses a library that is missing or written by a newer version.
    fn check(&self) -> Result<(), ReadError> {
        let root = &self.paths.root;
        fs::read_dir(root).map_err(|e| ReadError::new(root, e))?;
        let lf = self.paths.library_file();
        let bytes = match fs::read(&lf) {
            Ok(bytes) => bytes,
            // Not synced yet.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(ReadError::new(&lf, e)),
        };
        let found = serde_json::from_slice::<LibraryFile>(&bytes)
            .map_err(|e| OpenError::BadLibraryFile(lf, e.to_string()))?
            .version;
        if found > LIBRARY_VERSION {
            return Err(OpenError::TooNew {
                found,
                supported: LIBRARY_VERSION,
            }
            .into());
        }
        Ok(())
    }

    /// None when the folder is not (yet) a recording, or just went away.
    fn load(&self, id: &str, old: Option<&Cached>) -> Option<Cached> {
        let dir = self.paths.recording(id);
        let files = match list_files(&dir) {
            Ok(files) => files,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
            Err(e) => {
                return Some(Cached {
                    files: Vec::new(),
                    rec: Arc::new(unreadable(id, dir, e)),
                });
            }
        };
        // A file that failed to read may succeed next time without looking
        // any different (an iCloud download): never reuse that result.
        if let Some(c) = old.filter(|c| c.files == files && !c.rec.is_corrupt()) {
            return Some(c.clone());
        }
        let rec = Arc::new(read_recording(id, &dir, &files)?);
        Some(Cached { files, rec })
    }
}

/// A recording whose folder cannot be listed.
fn unreadable(id: &str, dir: PathBuf, e: io::Error) -> Recording {
    Recording {
        id: id.to_string(),
        meta: unknown_meta(id),
        job: JobFile::default(),
        audio: None,
        transcript: None::<Arc<TranscriptData>>,
        edits: EditsFile::default(),
        summary: None,
        corrupt: vec![CorruptFile {
            path: dir.clone(),
            error: format!("无法读取：{e}"),
        }],
        dir,
    }
}
