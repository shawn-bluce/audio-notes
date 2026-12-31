//! The library: an in-memory index of every recording folder, kept fresh by
//! the file watcher, plus serialized read-modify-write operations.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};
use std::time::{Duration, SystemTime};

use an_core::export::ExportNote;
use an_core::search::SearchDoc;
use an_core::{TranscriptView, Utterance};
use chrono::{DateTime, FixedOffset, Local, Utc};
use serde::Deserialize;

use crate::atomic::{cleanup_temp, copy_atomic, is_temp_name, write_atomic, write_json};
use crate::conflict::{FileEntry, list_files, newest_copies, resolve_conflicts};
use crate::device::DeviceInfo;
use crate::download::is_dataless;
use crate::model::*;
use crate::paths::{LibraryPaths, OpenError};
use crate::stage::stage_view;

pub const META: &str = "meta.json";
pub const TRANSCRIPT: &str = "transcript.json";
pub const EDITS: &str = "edits.json";
pub const SUMMARY: &str = "summary.json";
pub const JOB: &str = "job.json";
/// Marker naming the device that is creating a folder; removed once
/// `meta.json` exists. Only that device may clean the folder up.
const OWNER: &str = ".owner";
const RECORDING_FILES: [&str; 5] = [META, TRANSCRIPT, EDITS, SUMMARY, JOB];
const ROOT_FILES: [&str; 3] = ["settings.json", "hotwords.txt", "people.txt"];
/// Folders without meta.json older than this are cleaned up by their owner.
const ORPHAN_AGE: Duration = Duration::from_secs(3600);
const TEMP_AGE: Duration = Duration::from_secs(60);

/// A transcript as held in memory (the raw ASR answer stays on disk).
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct TranscriptData {
    pub run_id: String,
    pub utterances: Vec<Utterance>,
    pub text: String,
}

/// A file that could not be parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct CorruptFile {
    pub path: PathBuf,
    pub error: String,
}

/// Snapshot of one recording folder.
#[derive(Debug, Clone)]
pub struct Recording {
    pub id: String,
    pub dir: PathBuf,
    pub meta: Meta,
    pub job: JobFile,
    pub audio: Option<PathBuf>,
    /// Present only when it belongs to the run that counts (see
    /// [`Stage::result_run`]).
    pub transcript: Option<Arc<TranscriptData>>,
    /// Proofreading for the current run (empty when none or stale).
    pub edits: EditsFile,
    /// Present only when it belongs to the current runs.
    pub summary: Option<Arc<SummaryFile>>,
    pub corrupt: Vec<CorruptFile>,
}

impl Recording {
    pub fn is_corrupt(&self) -> bool {
        !self.corrupt.is_empty()
    }
    pub fn created_local(&self) -> DateTime<Local> {
        self.meta.created_at.with_timezone(&Local)
    }
    /// The transcript as the user sees it, proofreading applied.
    pub fn transcript_view(&self) -> Option<TranscriptView> {
        let t = self.transcript.as_ref()?;
        Some(TranscriptView::with_fixes(
            &t.utterances,
            &self.edits.speakers(),
            &self.edits.overrides,
            &self.edits.fixes,
        ))
    }
    /// What the Markdown export shows, with `transcript` if it is wanted.
    pub fn export_note<'a>(&'a self, transcript: Option<&'a TranscriptView>) -> ExportNote<'a> {
        ExportNote {
            title: &self.meta.title,
            recorded_at: self.created_local().fixed_offset(),
            duration_ms: self.meta.duration_ms as i64,
            source: self.meta.source,
            tags: &self.meta.tags,
            context: &self.meta.summary_context,
            summary: self
                .summary
                .as_ref()
                .map(|s| (&s.summary, s.model.as_str(), s.template())),
            done: self.todos_done(),
            transcript,
        }
    }
    /// What keyword search looks through. `transcript` is the plain text of
    /// [`Self::transcript_view`].
    pub fn search_doc<'a>(&'a self, transcript: &'a str) -> SearchDoc<'a> {
        SearchDoc {
            id: &self.id,
            title: &self.meta.title,
            tags: &self.meta.tags,
            created_at: self.meta.created_at,
            summary: self.summary.as_ref().map(|s| &s.summary),
            transcript,
        }
    }
    /// The to-dos checked off in the current summary.
    pub fn todos_done(&self) -> &BTreeSet<usize> {
        static NONE: BTreeSet<usize> = BTreeSet::new();
        match &self.summary {
            Some(s) if s.run_id == self.edits.todos.summary_run => &self.edits.todos.done,
            _ => &NONE,
        }
    }
    /// Nobody named it yet: the title is only the time it was recorded.
    pub fn is_untitled(&self) -> bool {
        !self.meta.title_manual && self.meta.title == time_title(&self.meta.created_at)
    }
}

/// The title a new recording gets.
pub fn time_title<Tz: chrono::TimeZone>(at: &DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    format!("录音 {}", at.format("%Y-%m-%d %H:%M"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryEvent {
    /// A recording was added or changed.
    Changed(String),
    Removed(String),
    Settings,
    Hotwords,
    People,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("录音不存在")]
    NotFound,
    #[error("{0}")]
    Invalid(String),
    #[error("结果已过期，已丢弃")]
    Stale,
    #[error("文件读写失败：{0}")]
    Io(#[from] io::Error),
}

pub type StoreResult<T> = Result<T, StoreError>;

pub struct Library {
    paths: LibraryPaths,
    device: DeviceInfo,
    index: RwLock<BTreeMap<String, Arc<Recording>>>,
    hotwords: RwLock<Vec<String>>,
    people: RwLock<Vec<String>>,
    settings: RwLock<Settings>,
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    root_lock: Mutex<()>,
    subscribers: Mutex<Vec<async_channel::Sender<LibraryEvent>>>,
    watcher: Mutex<Option<crate::watch::Watcher>>,
}

impl Library {
    /// Opens (creating if needed) the library at `paths` and loads everything
    /// into memory. Call from a background thread: it reads every folder.
    pub fn open(paths: LibraryPaths, device: DeviceInfo) -> Result<Arc<Library>, OpenError> {
        paths.ensure()?;
        cleanup_temp(&paths.root, TEMP_AGE);
        resolve_conflicts(&paths.root, &ROOT_FILES);
        let lib = Arc::new(Library {
            settings: RwLock::new(read_settings(&paths.settings())),
            hotwords: RwLock::new(read_lines(&paths.hotwords())),
            people: RwLock::new(read_lines(&paths.people())),
            paths,
            device,
            index: RwLock::new(BTreeMap::new()),
            locks: Mutex::new(HashMap::new()),
            root_lock: Mutex::new(()),
            subscribers: Mutex::new(Vec::new()),
            watcher: Mutex::new(None),
        });
        lib.scan();
        Ok(lib)
    }

    /// Starts watching the library folder for changes made by other Macs.
    pub fn start_watching(self: &Arc<Self>) -> notify::Result<()> {
        let w = crate::watch::Watcher::start(Arc::downgrade(self), self.paths.root.clone())?;
        *self.watcher.lock().unwrap() = Some(w);
        Ok(())
    }

    pub fn paths(&self) -> &LibraryPaths {
        &self.paths
    }
    pub fn device(&self) -> &DeviceInfo {
        &self.device
    }

    pub fn subscribe(&self) -> async_channel::Receiver<LibraryEvent> {
        let (tx, rx) = async_channel::unbounded();
        self.subscribers.lock().unwrap().push(tx);
        rx
    }

    fn emit(&self, ev: LibraryEvent) {
        let mut subs = self.subscribers.lock().unwrap();
        subs.retain(|s| s.try_send(ev.clone()).is_ok());
    }

    // ----- reading -----

    /// All recordings, newest first.
    pub fn list(&self) -> Vec<Arc<Recording>> {
        let mut v: Vec<_> = self.index.read().unwrap().values().cloned().collect();
        sort_recordings(&mut v);
        v
    }

    pub fn get(&self, id: &str) -> Option<Arc<Recording>> {
        self.index.read().unwrap().get(id).cloned()
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }

    pub fn hotwords(&self) -> Vec<String> {
        self.hotwords.read().unwrap().clone()
    }

    /// The people added by hand; [`an_core::people`] adds those in recordings.
    pub fn people(&self) -> Vec<String> {
        self.people.read().unwrap().clone()
    }

    /// Full rescan of `recordings/`.
    pub fn scan(&self) {
        let rec_dir = self.paths.recordings();
        let mut found = BTreeMap::new();
        if let Ok(entries) = fs::read_dir(&rec_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(id) = name.to_str() else { continue };
                if id.starts_with('.') || !entry.path().is_dir() {
                    continue;
                }
                if let Some(rec) = self.load_dir(id) {
                    found.insert(id.to_string(), Arc::new(rec));
                }
            }
        }
        let old: Vec<String> = {
            let mut idx = self.index.write().unwrap();
            let old = idx
                .keys()
                .filter(|k| !found.contains_key(*k))
                .cloned()
                .collect();
            *idx = found.clone();
            old
        };
        for id in old {
            self.emit(LibraryEvent::Removed(id));
        }
        for id in found.keys() {
            self.emit(LibraryEvent::Changed(id.clone()));
        }
    }

    /// Re-reads one recording folder and publishes the change.
    pub fn reload(&self, id: &str) {
        let rec = if self.paths.recording(id).is_dir() {
            self.load_dir(id)
        } else {
            None
        };
        let mut idx = self.index.write().unwrap();
        match rec {
            Some(rec) => {
                idx.insert(id.to_string(), Arc::new(rec));
                drop(idx);
                self.emit(LibraryEvent::Changed(id.to_string()));
            }
            None => {
                let existed = idx.remove(id).is_some();
                drop(idx);
                if existed {
                    self.emit(LibraryEvent::Removed(id.to_string()));
                }
            }
        }
    }

    pub fn reload_settings(&self) {
        resolve_conflicts(&self.paths.root, &ROOT_FILES);
        let s = read_settings(&self.paths.settings());
        let changed = {
            let mut cur = self.settings.write().unwrap();
            let changed = *cur != s;
            *cur = s;
            changed
        };
        if changed {
            self.emit(LibraryEvent::Settings);
        }
    }

    pub fn reload_hotwords(&self) {
        self.reload_lines(
            &self.paths.hotwords(),
            &self.hotwords,
            LibraryEvent::Hotwords,
        );
    }

    pub fn reload_people(&self) {
        self.reload_lines(&self.paths.people(), &self.people, LibraryEvent::People);
    }

    fn reload_lines(&self, path: &Path, list: &RwLock<Vec<String>>, event: LibraryEvent) {
        resolve_conflicts(&self.paths.root, &ROOT_FILES);
        let new = read_lines(path);
        let changed = {
            let mut cur = list.write().unwrap();
            let changed = *cur != new;
            *cur = new;
            changed
        };
        if changed {
            self.emit(event);
        }
    }

    /// Tidies up a folder, then loads it; None when it is not (yet) a
    /// recording.
    fn load_dir(&self, id: &str) -> Option<Recording> {
        let dir = self.paths.recording(id);
        cleanup_temp(&dir, TEMP_AGE);
        resolve_conflicts(&dir, &RECORDING_FILES);
        if !dir.join(META).exists() {
            self.maybe_remove_orphan(&dir);
            return None;
        }
        let files = list_files(&dir).ok()?;
        read_recording(id, &dir, &files)
    }

    fn maybe_remove_orphan(&self, dir: &Path) {
        let owner = fs::read_to_string(dir.join(OWNER)).unwrap_or_default();
        if owner.trim() != self.device.id {
            return;
        }
        let newest = newest_mtime(dir).unwrap_or(SystemTime::UNIX_EPOCH);
        if SystemTime::now().duration_since(newest).unwrap_or_default() >= ORPHAN_AGE {
            log::info!("removing orphan folder {}", dir.display());
            let _ = fs::remove_dir_all(dir);
        }
    }

    // ----- writing -----

    fn lock_for(&self, id: &str) -> Arc<Mutex<()>> {
        self.locks
            .lock()
            .unwrap()
            .entry(id.to_string())
            .or_default()
            .clone()
    }

    /// Runs `f` with exclusive access to recording `id` (within this app),
    /// then reloads it. The folder must exist; nothing is ever recreated.
    pub fn transaction<R>(
        &self,
        id: &str,
        f: impl FnOnce(&Txn) -> StoreResult<R>,
    ) -> StoreResult<R> {
        let lock = self.lock_for(id);
        let _g = guard(&lock);
        let dir = self.paths.recording(id);
        if !dir.join(META).is_file() {
            return Err(StoreError::NotFound);
        }
        let indexed_job = self.get(id).map(|r| r.job.clone());
        let txn = Txn {
            dir,
            wrote: std::cell::Cell::new(false),
            indexed_job,
        };
        let result = f(&txn);
        if txn.wrote.get() {
            self.reload(id);
        }
        result
    }

    /// Creates a new recording folder from an audio file. Audio goes in
    /// first, `meta.json` last, so other Macs never see a recording without
    /// audio. `move_src` renames instead of copying when possible.
    pub fn create_recording(
        &self,
        audio_src: &Path,
        ext: &str,
        mut meta: Meta,
        move_src: bool,
    ) -> StoreResult<String> {
        let id = new_recording_id(meta.created_at);
        let dir = self.paths.recording(&id);
        fs::create_dir(&dir)?;
        let result = (|| -> io::Result<()> {
            write_atomic(&dir.join(OWNER), self.device.id.as_bytes())?;
            let dst = dir.join(format!("audio.{}", ext.to_ascii_lowercase()));
            if !(move_src && fs::rename(audio_src, &dst).is_ok()) {
                copy_atomic(audio_src, &dst)?;
                if move_src {
                    let _ = fs::remove_file(audio_src);
                }
            }
            meta.origin_device = self.device.id.clone();
            write_json(&dir.join(JOB), &JobFile::default())?;
            write_json(&dir.join(META), &meta)?;
            let _ = fs::remove_file(dir.join(OWNER));
            Ok(())
        })();
        if let Err(e) = result {
            let _ = fs::remove_dir_all(&dir);
            return Err(e.into());
        }
        self.reload(&id);
        Ok(id)
    }

    /// Moves a recording folder to the Trash.
    pub fn delete(&self, id: &str) -> StoreResult<()> {
        let lock = self.lock_for(id);
        let _g = guard(&lock);
        let dir = self.paths.recording(id);
        if !dir.is_dir() {
            return Err(StoreError::NotFound);
        }
        crate::trash::discard(&dir)?;
        self.reload(id);
        Ok(())
    }

    /// Read-modify-write of meta.json.
    pub fn update_meta(
        &self,
        id: &str,
        f: impl FnOnce(&mut Meta) -> Result<(), String>,
    ) -> StoreResult<()> {
        self.transaction(id, |t| {
            let mut m = t.read_meta()?;
            f(&mut m).map_err(StoreError::Invalid)?;
            t.write_meta(&m)
        })
    }

    /// Read-modify-write of edits.json for the current transcription run.
    pub fn update_edits(
        &self,
        id: &str,
        f: impl FnOnce(&mut EditsFile) -> Result<(), String>,
    ) -> StoreResult<()> {
        self.transaction(id, |t| {
            let job = t.read_job()?;
            let run = job.transcription.result_run().to_string();
            if run.is_empty() {
                return Err(StoreError::Invalid("转写尚未完成，不能校对".into()));
            }
            if stage_view(&job.transcription, &self.device, Utc::now()).is_active() {
                return Err(StoreError::Invalid("正在重新识别，完成后再修改".into()));
            }
            let mut e = t.read_edits()?;
            if e.transcript_run != run {
                e = EditsFile {
                    transcript_run: run,
                    ..Default::default()
                };
            }
            f(&mut e).map_err(StoreError::Invalid)?;
            t.write_edits(&e)
        })
    }

    pub fn set_hotwords(&self, words: &[String]) -> StoreResult<()> {
        self.write_lines(&self.paths.hotwords(), words)?;
        self.reload_hotwords();
        Ok(())
    }

    pub fn set_people(&self, names: &[String]) -> StoreResult<()> {
        self.write_lines(&self.paths.people(), names)?;
        self.reload_people();
        Ok(())
    }

    fn write_lines(&self, path: &Path, lines: &[String]) -> StoreResult<()> {
        let _g = guard(&self.root_lock);
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        write_atomic(path, text.as_bytes())?;
        Ok(())
    }

    /// Read-modify-write of settings.json under the library lock, reading
    /// the file itself (not the cache) so concurrent changes aren't lost.
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) -> StoreResult<()> {
        let g = guard(&self.root_lock);
        let mut s = read_settings(&self.paths.settings());
        f(&mut s);
        write_json(&self.paths.settings(), &s)?;
        drop(g);
        self.reload_settings();
        Ok(())
    }

    /// The full transcript file including the raw ASR answer.
    pub fn read_transcript_file(&self, id: &str) -> StoreResult<Option<TranscriptFile>> {
        read_json::<TranscriptFile>(&self.paths.recording(id).join(TRANSCRIPT))
            .map_err(StoreError::Invalid)
    }
}

/// Locks, also after a panic in another holder: these locks guard files, which
/// are always replaced whole.
fn guard(m: &Mutex<()>) -> MutexGuard<'_, ()> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// File access inside a [`Library::transaction`]. Every read goes to disk
/// (not the index) so the latest synced state is used.
pub struct Txn {
    dir: PathBuf,
    /// Set by writes, or when disk state differs from the index: either way
    /// the index entry is refreshed after the transaction.
    wrote: std::cell::Cell<bool>,
    indexed_job: Option<JobFile>,
}

impl Txn {
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    pub fn read_meta(&self) -> StoreResult<Meta> {
        read_json::<Meta>(&self.dir.join(META))
            .map_err(StoreError::Invalid)?
            .ok_or(StoreError::NotFound)
    }
    pub fn write_meta(&self, m: &Meta) -> StoreResult<()> {
        self.wrote.set(true);
        Ok(write_json(&self.dir.join(META), m)?)
    }
    /// A corrupt job.json reads as the default (idle) job.
    pub fn read_job(&self) -> StoreResult<JobFile> {
        let job = read_json::<JobFile>(&self.dir.join(JOB))
            .ok()
            .flatten()
            .unwrap_or_default();
        if self.indexed_job.as_ref() != Some(&job) {
            self.wrote.set(true);
        }
        Ok(job)
    }
    pub fn write_job(&self, j: &JobFile) -> StoreResult<()> {
        self.wrote.set(true);
        Ok(write_json(&self.dir.join(JOB), j)?)
    }
    pub fn read_edits(&self) -> StoreResult<EditsFile> {
        Ok(read_json::<EditsFile>(&self.dir.join(EDITS))
            .ok()
            .flatten()
            .unwrap_or_default())
    }
    pub fn write_edits(&self, e: &EditsFile) -> StoreResult<()> {
        self.wrote.set(true);
        Ok(write_json(&self.dir.join(EDITS), e)?)
    }
    pub fn read_transcript(&self) -> StoreResult<Option<TranscriptData>> {
        Ok(read_json::<TranscriptData>(&self.dir.join(TRANSCRIPT))
            .ok()
            .flatten())
    }
    pub fn write_transcript(&self, t: &TranscriptFile) -> StoreResult<()> {
        self.wrote.set(true);
        Ok(write_json(&self.dir.join(TRANSCRIPT), t)?)
    }
    pub fn write_summary(&self, s: &SummaryFile) -> StoreResult<()> {
        self.wrote.set(true);
        Ok(write_json(&self.dir.join(SUMMARY), s)?)
    }
    pub fn remove_summary(&self) -> StoreResult<()> {
        self.wrote.set(true);
        match fs::remove_file(self.dir.join(SUMMARY)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn audio(&self) -> Option<PathBuf> {
        find_audio(&self.dir)
    }
}

/// Parses a recording folder without changing anything in it. Of conflict
/// copies not resolved yet, the one [`resolve_conflicts`] would keep is read.
/// None when the folder is not (yet) a recording.
pub(crate) fn read_recording(id: &str, dir: &Path, files: &[FileEntry]) -> Option<Recording> {
    let current = newest_copies(files, &RECORDING_FILES);
    let path_of = |name: &str| {
        current
            .get(name)
            .map_or_else(|| dir.join(name), |f| f.path.clone())
    };
    let mut corrupt = Vec::new();
    let mut meta = match read_json::<Meta>(current.get(META)?.path.as_path()) {
        Ok(Some(m)) => m,
        Ok(None) => return None,
        Err(error) => {
            corrupt.push(CorruptFile {
                path: path_of(META),
                error,
            });
            unknown_meta(id)
        }
    };
    let job: JobFile = read_or_note(path_of(JOB), &mut corrupt).unwrap_or_default();
    // Files of another run do not belong to this transcript.
    let run = job.transcription.result_run();
    let current_run = |of: &str| !run.is_empty() && of == run;
    let transcript = read_or_note(path_of(TRANSCRIPT), &mut corrupt)
        .filter(|t: &TranscriptData| current_run(&t.run_id))
        .map(Arc::new);
    let edits = read_or_note(path_of(EDITS), &mut corrupt)
        .filter(|e: &EditsFile| current_run(&e.transcript_run))
        .unwrap_or_default();
    let mut summary = read_or_note(path_of(SUMMARY), &mut corrupt).filter(|s: &SummaryFile| {
        current_run(&s.transcript_run) && s.run_id == job.summary.result_run()
    });
    if !edits.fixes.is_empty() {
        let fixed = |text: &str| an_core::fix::apply(text, &edits.fixes);
        if !meta.title_manual {
            meta.title = fixed(&meta.title);
        }
        if let Some(s) = &mut summary {
            s.summary.map_text(fixed);
        }
    }
    Some(Recording {
        id: id.to_string(),
        audio: find_audio(dir),
        dir: dir.to_path_buf(),
        meta,
        job,
        transcript,
        edits,
        summary: summary.map(Arc::new),
        corrupt,
    })
}

/// Reads a file of a recording; one that exists but can't be read is noted.
fn read_or_note<T: for<'de> Deserialize<'de>>(
    path: PathBuf,
    corrupt: &mut Vec<CorruptFile>,
) -> Option<T> {
    read_json(&path).unwrap_or_else(|error| {
        corrupt.push(CorruptFile { path, error });
        None
    })
}

/// What is known about a recording whose `meta.json` cannot be read.
pub(crate) fn unknown_meta(id: &str) -> Meta {
    Meta {
        title: id.to_string(),
        created_at: created_from_id(id),
        ..Default::default()
    }
}

/// Newest first.
pub(crate) fn sort_recordings(v: &mut [Arc<Recording>]) {
    v.sort_by(|a, b| {
        b.meta
            .created_at
            .cmp(&a.meta.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
}

/// `Ok(None)` when the file does not exist; `Err(message)` when unreadable
/// or not valid JSON for `T`.
fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) if is_dataless(path) => Err(format!("文件还在 iCloud 上，下载失败：{e}")),
        Err(e) => Err(format!("无法读取：{e}")),
    }
}

fn read_settings(path: &Path) -> Settings {
    fs::read(path)
        .map(|b| Settings::from_json(&b))
        .unwrap_or_default()
}

fn read_lines(path: &Path) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter(|l| seen.insert(l.to_string()))
        .map(String::from)
        .collect()
}

fn find_audio(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    entries.flatten().map(|e| e.path()).find(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("audio.") && !is_temp_name(n))
    })
}

fn newest_mtime(dir: &Path) -> Option<SystemTime> {
    // Files only: the directory's own mtime changes whenever we look inside
    // (cleanup), which would keep an orphan alive forever.
    let mut newest = None;
    for e in fs::read_dir(dir).ok()?.flatten() {
        if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
            newest = Some(newest.map_or(t, |n: SystemTime| n.max(t)));
        }
    }
    newest.or_else(|| fs::metadata(dir).and_then(|m| m.modified()).ok())
}

/// `20261106-143012-a1b2c3` from the creation time (local) plus randomness.
pub fn new_recording_id(created: DateTime<FixedOffset>) -> String {
    use rand::Rng;
    let local = created.with_timezone(&Local);
    let r: u32 = rand::thread_rng().gen_range(0..0x100_0000);
    format!("{}-{r:06x}", local.format("%Y%m%d-%H%M%S"))
}

fn created_from_id(id: &str) -> DateTime<FixedOffset> {
    chrono::NaiveDateTime::parse_from_str(id.get(..15).unwrap_or(""), "%Y%m%d-%H%M%S")
        .ok()
        .and_then(|n| n.and_local_timezone(Local).single())
        .map(|d| d.fixed_offset())
        .unwrap_or_default()
}

/// Keeps a weak reference usable from the watcher thread.
pub(crate) type WeakLibrary = Weak<Library>;
