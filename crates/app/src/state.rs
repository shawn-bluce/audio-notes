//! App-wide model: the library, the processing pipeline, the recording
//! session and user notices. One instance, stored as a GPUI global entity.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use an_recorder::{RecEvent, Recorder, RecordingHandle, Saved};
use an_store::{DeviceInfo, Library, LibraryEvent, LibraryPaths, Meta, Recording, Source};
use gpui_kit::*;

use crate::keychain::KeyStore;
use crate::menubar::LiveStatus;
use crate::pipeline_glue;

#[derive(Clone)]
pub enum LibState {
    Loading,
    Ready(Arc<Library>),
    Failed(String),
}

pub enum RecState {
    Idle,
    Starting,
    Recording(Arc<Mutex<Option<RecordingHandle>>>),
    Stopping,
}

impl RecState {
    pub fn is_busy(&self) -> bool {
        !matches!(self, RecState::Idle)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct Notice {
    pub kind: NoticeKind,
    pub text: String,
}

/// Which privacy permission seems missing (pure digital silence).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SilentWarning {
    pub mic: bool,
    pub system: bool,
}

/// Outcome of the start-chime check of the system-audio channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemProbe {
    /// Not decided yet (or no recording).
    Pending,
    /// The tap captured audio: the permission works.
    Heard,
    /// The chime played but the tap stayed all-zero: permission missing.
    NotHeard,
    /// The chime could not be played; fall back to the 5 s silence check.
    Unavailable,
}

/// Wait after capture starts before playing the chime.
const PROBE_DELAY: Duration = Duration::from_millis(300);
/// How long after the chime finished its audio may take to reach the tap.
const PROBE_GRACE: Duration = Duration::from_millis(1500);

/// Events for views.
pub enum ModelEvent {
    /// Ask the UI to open the main window (e.g. to show a warning).
    WantsWindow,
}

pub struct AppModel {
    pub lib: LibState,
    pub pipeline: Option<an_pipeline::Pipeline>,
    pub keys: Arc<KeyStore>,
    pub device: Option<DeviceInfo>,
    pub local_dir: PathBuf,
    /// Newest first.
    pub recordings: Vec<Arc<Recording>>,
    pub rec: RecState,
    pub silent: Option<SilentWarning>,
    pub system_probe: SystemProbe,
    pub notices: Vec<Notice>,
    /// Bumped whenever recordings change.
    pub generation: u64,
    pending_ingests: usize,
    quit_when_idle: bool,
    stop_after_start: bool,
    _tasks: Vec<Task<()>>,
}

impl EventEmitter<ModelEvent> for AppModel {}

pub struct GlobalModel(pub Entity<AppModel>);
impl Global for GlobalModel {}

pub fn model(cx: &App) -> Entity<AppModel> {
    cx.global::<GlobalModel>().0.clone()
}

impl AppModel {
    pub fn new(cx: &mut Context<AppModel>) -> AppModel {
        let local_dir = an_store::paths::local_data_dir();
        let keys = Arc::new(KeyStore::load());
        let mut this = AppModel {
            lib: LibState::Loading,
            pipeline: None,
            keys,
            device: None,
            local_dir,
            recordings: Vec::new(),
            rec: RecState::Idle,
            silent: None,
            system_probe: SystemProbe::Pending,
            notices: Vec::new(),
            generation: 0,
            pending_ingests: 0,
            quit_when_idle: false,
            stop_after_start: false,
            _tasks: Vec::new(),
        };
        this.open_library(cx);
        // Stage views depend on time (a heartbeat older than 5 minutes means
        // "interrupted"), so re-render periodically.
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        this._tasks.push(tick);
        this
    }

    pub fn notify_user(
        &mut self,
        kind: NoticeKind,
        text: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        match kind {
            NoticeKind::Error => log::warn!("notice: {text}"),
            _ => log::info!("notice: {text}"),
        }
        self.notices.push(Notice { kind, text });
        cx.notify();
    }

    pub fn library(&self) -> Option<&Arc<Library>> {
        match &self.lib {
            LibState::Ready(l) => Some(l),
            _ => None,
        }
    }

    pub fn journal_dir(&self) -> PathBuf {
        an_store::paths::journal_dir(&self.local_dir)
    }

    pub fn get(&self, id: &str) -> Option<Arc<Recording>> {
        self.recordings.iter().find(|r| r.id == id).cloned()
    }

    // ----- library -----

    fn open_library(&mut self, cx: &mut Context<Self>) {
        let local = self.local_dir.clone();
        let keys = self.keys.clone();
        let task = cx.spawn(async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(async move {
                    let device = DeviceInfo::load_or_create(&local)
                        .map_err(|e| format!("无法创建本机数据目录：{e}"))?;
                    let root =
                        an_store::paths::default_library_root().map_err(|e| e.to_string())?;
                    let lib = Library::open(LibraryPaths::new(root), device.clone())
                        .map_err(|e| e.to_string())?;
                    if let Err(e) = lib.start_watching() {
                        log::warn!("cannot watch library: {e}");
                    }
                    let pipeline = pipeline_glue::start(lib.clone(), keys);
                    // Subscribe before anything can finish (resumed stages).
                    let stage_events = pipeline.subscribe();
                    Ok::<_, String>((lib, device, pipeline, stage_events))
                })
                .await;
            let _ = this.update(cx, |this, cx| match opened {
                Ok((lib, device, pipeline, stage_events)) => {
                    log::info!(
                        "library opened at {} ({} recordings)",
                        lib.paths().root.display(),
                        lib.list().len()
                    );
                    let events = lib.subscribe();
                    let s = lib.settings();
                    this.recordings = lib.list();
                    this.generation += 1;
                    this.device = Some(device);
                    this.lib = LibState::Ready(lib);
                    this.pipeline = Some(pipeline);
                    this.listen_library(events, cx);
                    this.listen_stages(stage_events, cx);
                    if s.auto_transcribe || s.auto_summarize {
                        cx.global::<crate::notify::Notifier>().ensure_authorized();
                    }
                    this.recover_orphans(cx);
                    cx.notify();
                }
                Err(e) => {
                    log::error!("library open failed: {e}");
                    this.lib = LibState::Failed(e);
                    cx.notify();
                }
            });
        });
        self._tasks.push(task);
    }

    /// Stage runs that ended on this Mac become system notifications.
    fn listen_stages(
        &mut self,
        rx: async_channel::Receiver<an_pipeline::StageEvent>,
        cx: &mut Context<Self>,
    ) {
        let task = cx.spawn(async move |_, cx| {
            while let Ok(ev) = rx.recv().await {
                cx.update(|cx| crate::notify_stage_end(&ev, cx));
            }
        });
        self._tasks.push(task);
    }

    fn listen_library(
        &mut self,
        rx: async_channel::Receiver<LibraryEvent>,
        cx: &mut Context<Self>,
    ) {
        let task = cx.spawn(async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                // Coalesce bursts (a scan emits one event per recording).
                let mut _n = 1;
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                while rx.try_recv().is_ok() {
                    _n += 1;
                }
                let _ = first;
                let alive = this.update(cx, |this, cx| {
                    if let Some(lib) = this.library() {
                        this.recordings = lib.list();
                        this.generation += 1;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    return;
                }
            }
        });
        self._tasks.push(task);
    }

    // ----- recording -----

    /// Menu bar / button toggle. While starting, a toggle stops the
    /// recording as soon as it has started.
    pub fn toggle_recording(&mut self, cx: &mut Context<Self>) {
        match self.rec {
            RecState::Idle => self.start_recording(cx),
            RecState::Recording(_) => self.stop_recording(cx),
            RecState::Starting => {
                self.stop_after_start = true;
                cx.notify();
            }
            RecState::Stopping => {}
        }
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.rec, RecState::Recording(_))
    }

    /// Recording, starting/stopping, or a saved recording still being moved
    /// into the library: quitting now could lose audio.
    pub fn has_unsaved_audio(&self) -> bool {
        self.rec.is_busy() || self.pending_ingests > 0
    }

    /// Quit as soon as nothing is in flight (stops a recording first).
    pub fn quit_when_saved(&mut self, cx: &mut Context<Self>) {
        self.quit_when_idle = true;
        match self.rec {
            RecState::Recording(_) => self.stop_recording(cx),
            RecState::Starting => self.stop_after_start = true,
            _ => {}
        }
        self.maybe_quit(cx);
    }

    fn maybe_quit(&mut self, cx: &mut Context<Self>) {
        if self.quit_when_idle && !self.has_unsaved_audio() {
            log::info!("everything saved; quitting");
            cx.quit();
        }
    }

    /// Elapsed time and 0..1 levels while recording.
    pub fn live(&self) -> Option<LiveStatus> {
        match &self.rec {
            RecState::Recording(h) => live_of(h),
            _ => None,
        }
    }

    pub fn start_recording(&mut self, cx: &mut Context<Self>) {
        if self.rec.is_busy() || self.quit_when_idle {
            return;
        }
        if self.library().is_none() {
            let msg = match &self.lib {
                LibState::Failed(e) => format!("无法录音：{e}"),
                _ => "资料库还在载入，请稍后再试".to_string(),
            };
            self.notify_user(NoticeKind::Error, msg, cx);
            return;
        }
        self.rec = RecState::Starting;
        self.stop_after_start = false;
        self.silent = None;
        self.system_probe = SystemProbe::Pending;
        // The menu bar shows the recording state right away (00:00).
        crate::set_menubar_live(Some(Box::new(LiveStatus::default)), cx);
        cx.notify();
        let journal = self.journal_dir();
        let task = cx.spawn(async move |this, cx| {
            let started = cx
                .background_executor()
                .spawn(async move { Recorder::start(&journal) })
                .await;
            let _ = this.update(cx, |this, cx| match started {
                Ok(handle) => {
                    let events = handle.events.clone();
                    let levels = handle.levels.clone();
                    let shared = Arc::new(Mutex::new(Some(handle)));
                    let session = shared.clone();
                    this.rec = RecState::Recording(shared.clone());
                    crate::set_menubar_live(
                        Some(Box::new(move || live_of(&shared).unwrap_or_default())),
                        cx,
                    );
                    this.listen_recorder(events, cx);
                    this.tick_while_recording(cx);
                    this.probe_system_audio(levels, session, cx);
                    if this.stop_after_start {
                        this.stop_recording(cx);
                    }
                    cx.notify();
                }
                Err(e) => {
                    this.rec = RecState::Idle;
                    crate::set_menubar_live(None, cx);
                    this.notify_user(NoticeKind::Error, format!("无法开始录音：{e:#}"), cx);
                    this.maybe_quit(cx);
                }
            });
        });
        self._tasks.push(task);
    }

    /// Plays the start chime and checks that the system-audio tap hears it
    /// (see `probe`). Skipped when the tap already delivered audio.
    fn probe_system_audio(
        &mut self,
        levels: Arc<an_recorder::Levels>,
        session: Arc<Mutex<Option<RecordingHandle>>>,
        cx: &mut Context<Self>,
    ) {
        let local_dir = self.local_dir.clone();
        let task = cx.spawn(async move |this, cx| {
            let still_recording = |this: &AppModel| {
                matches!(&this.rec, RecState::Recording(h) if Arc::ptr_eq(h, &session))
            };
            cx.background_executor().timer(PROBE_DELAY).await;
            let heard_already = levels.system_signal_frames() > 0;
            let played = if heard_already {
                Ok(())
            } else {
                cx.background_executor()
                    .spawn(async move { crate::probe::play_chime(&local_dir) })
                    .await
            };
            let mut heard = heard_already || levels.system_signal_frames() > 0;
            if played.is_ok() && !heard {
                let deadline = std::time::Instant::now() + PROBE_GRACE;
                while !heard && std::time::Instant::now() < deadline {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    heard = levels.system_signal_frames() > 0;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if !still_recording(this) {
                    return;
                }
                this.system_probe = match (&played, heard) {
                    (_, true) => SystemProbe::Heard,
                    (Ok(()), false) => SystemProbe::NotHeard,
                    (Err(e), false) => {
                        log::warn!("start chime not played: {e}");
                        SystemProbe::Unavailable
                    }
                };
                log::info!("system audio probe: {:?}", this.system_probe);
                if this.system_probe == SystemProbe::NotHeard {
                    this.warn_silent(false, true, cx);
                }
            });
        });
        self._tasks.push(task);
    }

    /// Adds channels to the "pure silence, check permissions" warning.
    fn warn_silent(&mut self, mic: bool, system: bool, cx: &mut Context<Self>) {
        let old = self.silent.unwrap_or(SilentWarning {
            mic: false,
            system: false,
        });
        let new = SilentWarning {
            mic: old.mic || mic,
            system: old.system || system,
        };
        if (new.mic || new.system) && Some(new) != self.silent {
            self.silent = Some(new);
            cx.emit(ModelEvent::WantsWindow);
            cx.notify();
        }
    }

    /// Re-render twice a second while recording (elapsed time in the UI).
    fn tick_while_recording(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let go = this.update(cx, |this, cx| {
                    let rec = this.is_recording();
                    if rec {
                        cx.notify();
                    }
                    rec
                });
                if !go.unwrap_or(false) {
                    return;
                }
            }
        });
        self._tasks.push(task);
    }

    fn listen_recorder(&mut self, rx: async_channel::Receiver<RecEvent>, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                let r = this.update(cx, |this, cx| this.on_rec_event(ev, cx));
                if r.is_err() {
                    return;
                }
            }
        });
        self._tasks.push(task);
    }

    fn on_rec_event(&mut self, ev: RecEvent, cx: &mut Context<Self>) {
        log::info!("recorder event: {ev:?}");
        match ev {
            RecEvent::Silent { mic, system } => {
                // A microphone always has some noise, so all-zero means no
                // permission. A silent system channel is normal (nothing
                // playing); the start chime decides that one, unless it could
                // not be played.
                let system = system && self.system_probe == SystemProbe::Unavailable;
                self.warn_silent(mic, system, cx);
            }
            RecEvent::PowerStop(reason) => {
                self.notify_user(NoticeKind::Info, format!("录音已自动停止（{reason}）"), cx);
                self.stop_recording(cx);
            }
            RecEvent::Error(msg) => {
                self.notify_user(NoticeKind::Error, format!("录音出错：{msg}"), cx);
                self.stop_recording(cx);
            }
            RecEvent::DeviceSwitched { .. }
            | RecEvent::Reconnecting { .. }
            | RecEvent::Started { .. } => {}
        }
    }

    /// Stops and saves into the library.
    pub fn stop_recording(&mut self, cx: &mut Context<Self>) {
        let RecState::Recording(shared) = std::mem::replace(&mut self.rec, RecState::Stopping)
        else {
            // Not recording (Starting is handled by stop_after_start).
            if matches!(self.rec, RecState::Stopping) {
                return;
            }
            return;
        };
        crate::set_menubar_live(None, cx);
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let handle = shared.lock().unwrap().take();
                    match handle {
                        Some(h) => h.stop(),
                        None => Ok(None),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.silent = None;
                match result {
                    Ok(Some(saved)) => this.ingest_saved(saved, cx),
                    Ok(None) => this.notify_user(NoticeKind::Error, "没有录到音频，未创建录音", cx),
                    Err(e) => this.notify_user(
                        NoticeKind::Error,
                        format!("保存录音失败：{e:#}。原始数据保留在本机，下次启动时会尝试恢复。"),
                        cx,
                    ),
                }
                // Idle only after the ingest is counted, so a quit request in
                // between still waits for it.
                this.rec = RecState::Idle;
                cx.notify();
                this.maybe_quit(cx);
            });
        });
        self._tasks.push(task);
    }

    /// Moves a finished M4A into the library as a new recording.
    fn ingest_saved(&mut self, saved: Saved, cx: &mut Context<Self>) {
        let Some(lib) = self.library().cloned() else {
            self.notify_user(
                NoticeKind::Error,
                format!(
                    "资料库不可用，录音保留在 {}，下次启动时会再放进资料库",
                    saved.m4a_path.display()
                ),
                cx,
            );
            return;
        };
        let title = meta_for_saved(&saved).title;
        let recovered = saved.recovered;
        self.pending_ingests += 1;
        let task = cx.spawn(async move |this, cx| {
            let lib2 = lib.clone();
            let path = saved.m4a_path.clone();
            let r = cx
                .background_executor()
                .spawn(async move { ingest_blocking(&lib2, &saved) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pending_ingests -= 1;
                match r {
                    Ok(id) => {
                        let what = if recovered {
                            "已恢复上次中断的录音"
                        } else {
                            "录音已保存"
                        };
                        this.notify_user(NoticeKind::Success, format!("{what}：{title}"), cx);
                        if let Some(p) = &this.pipeline {
                            p.on_recording_added(&id);
                        }
                    }
                    Err(e) => this.notify_user(
                        NoticeKind::Error,
                        format!(
                            "无法把录音放进资料库：{e}。文件保留在 {}，下次启动时会重试",
                            path.display()
                        ),
                        cx,
                    ),
                }
                this.maybe_quit(cx);
            });
        });
        self._tasks.push(task);
    }

    /// Converts leftover journals and picks up M4As that never made it into
    /// the library (e.g. the app was quit mid-ingest).
    fn recover_orphans(&mut self, cx: &mut Context<Self>) {
        let journal = self.journal_dir();
        let task = cx.spawn(async move |this, cx| {
            let (results, stranded) = cx
                .background_executor()
                .spawn(async move {
                    let results = Recorder::recover_orphans(&journal);
                    let fresh: Vec<PathBuf> = results
                        .iter()
                        .filter_map(|r| r.as_ref().ok().map(|s| s.m4a_path.clone()))
                        .collect();
                    let stranded = stranded_m4as(&journal, &fresh);
                    (results, stranded)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                for saved in stranded {
                    this.ingest_saved(saved, cx);
                }
                for r in results {
                    match r {
                        Ok(saved) => this.ingest_saved(saved, cx),
                        Err(e) => this.notify_user(
                            NoticeKind::Error,
                            format!(
                                "无法恢复中断的录音（{}）：{}。原始文件已保留。",
                                e.journal.display(),
                                e.message
                            ),
                            cx,
                        ),
                    }
                }
            });
        });
        self._tasks.push(task);
    }

    // ----- import -----

    pub fn import_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(lib) = self.library().cloned() else {
            self.notify_user(NoticeKind::Error, "资料库不可用，无法导入", cx);
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            for path in paths {
                let lib2 = lib.clone();
                let p2 = path.clone();
                let r = cx
                    .background_executor()
                    .spawn(async move { import_one(&lib2, &p2) })
                    .await;
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let _ = this.update(cx, |this, cx| match r {
                    Ok(id) => {
                        this.notify_user(NoticeKind::Success, format!("已导入 {name}"), cx);
                        if let Some(p) = &this.pipeline {
                            p.on_recording_added(&id);
                        }
                    }
                    Err(e) => {
                        this.notify_user(NoticeKind::Error, format!("{name} 导入失败：{e}"), cx)
                    }
                });
            }
        });
        self._tasks.push(task);
    }
}

fn import_one(lib: &Library, path: &Path) -> Result<String, String> {
    let info = an_store::import::inspect_import(path)?;
    let meta = Meta {
        title: info.title,
        created_at: chrono::Local::now().fixed_offset(),
        duration_ms: info.duration_ms,
        source: Source::Imported,
        mime: info.mime,
        ..Default::default()
    };
    lib.create_recording(path, &info.ext, meta, false)
        .map_err(|e| e.to_string())
}

fn live_of(h: &Arc<Mutex<Option<RecordingHandle>>>) -> Option<LiveStatus> {
    let g = h.lock().ok()?;
    let h = g.as_ref()?;
    Some(LiveStatus {
        elapsed: h.elapsed(),
        mic: h.levels.mic(),
        system: h.levels.system(),
    })
}

/// Library metadata for a finished recording.
pub fn meta_for_saved(saved: &Saved) -> Meta {
    Meta {
        title: format!("录音 {}", saved.started_at.format("%Y-%m-%d %H:%M")),
        created_at: saved.started_at.fixed_offset(),
        duration_ms: saved.duration_ms,
        source: Source::Recorded,
        mime: "audio/mp4".into(),
        recovered: saved.recovered,
        ..Default::default()
    }
}

/// Moves a saved M4A into the library (blocking).
pub fn ingest_blocking(lib: &Library, saved: &Saved) -> Result<String, String> {
    lib.create_recording(&saved.m4a_path, "m4a", meta_for_saved(saved), true)
        .map_err(|e| e.to_string())
}

/// `<start>_<end>.m4a` files in the journal dir that are not in `skip`.
fn stranded_m4as(journal: &Path, skip: &[PathBuf]) -> Vec<Saved> {
    let Ok(entries) = std::fs::read_dir(journal) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("m4a") || skip.contains(&p) {
            continue;
        }
        let stem = p.file_stem().and_then(|x| x.to_str()).unwrap_or_default();
        let started =
            chrono::NaiveDateTime::parse_from_str(stem.get(..14).unwrap_or(""), "%Y%m%d%H%M%S")
                .ok()
                .and_then(|n| n.and_local_timezone(chrono::Local).single())
                .or_else(|| {
                    e.metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .map(chrono::DateTime::<chrono::Local>::from)
                });
        let Some(started_at) = started else { continue };
        log::info!("found stranded recording {}", p.display());
        out.push(Saved {
            duration_ms: an_store::import::audio_duration_ms(&p).unwrap_or(0),
            m4a_path: p,
            started_at,
            frames: 0,
            recovered: true,
        });
    }
    out
}
