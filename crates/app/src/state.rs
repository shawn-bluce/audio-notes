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
    pub notices: Vec<Notice>,
    /// Bumped whenever recordings change.
    pub generation: u64,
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
            notices: Vec::new(),
            generation: 0,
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
                    Ok::<_, String>((lib, device, pipeline))
                })
                .await;
            let _ = this.update(cx, |this, cx| match opened {
                Ok((lib, device, pipeline)) => {
                    log::info!(
                        "library opened at {} ({} recordings)",
                        lib.paths().root.display(),
                        lib.list().len()
                    );
                    let events = lib.subscribe();
                    this.recordings = lib.list();
                    this.generation += 1;
                    this.device = Some(device);
                    this.lib = LibState::Ready(lib);
                    this.pipeline = Some(pipeline);
                    this.listen_library(events, cx);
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

    pub fn toggle_recording(&mut self, cx: &mut Context<Self>) {
        match self.rec {
            RecState::Idle => self.start_recording(cx),
            RecState::Recording(_) => self.stop_recording(cx),
            _ => {}
        }
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.rec, RecState::Recording(_))
    }

    /// Elapsed time and 0..1 levels while recording.
    pub fn live(&self) -> Option<LiveStatus> {
        match &self.rec {
            RecState::Recording(h) => live_of(h),
            _ => None,
        }
    }

    pub fn start_recording(&mut self, cx: &mut Context<Self>) {
        if self.rec.is_busy() {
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
        self.silent = None;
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
                    let shared = Arc::new(Mutex::new(Some(handle)));
                    this.rec = RecState::Recording(shared.clone());
                    crate::set_menubar_live(
                        Some(Box::new(move || live_of(&shared).unwrap_or_default())),
                        cx,
                    );
                    this.listen_recorder(events, cx);
                    this.tick_while_recording(cx);
                    cx.notify();
                }
                Err(e) => {
                    this.rec = RecState::Idle;
                    this.notify_user(NoticeKind::Error, format!("无法开始录音：{e:#}"), cx);
                }
            });
        });
        self._tasks.push(task);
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
                self.silent = Some(SilentWarning { mic, system });
                cx.emit(ModelEvent::WantsWindow);
                cx.notify();
            }
            RecEvent::PowerStop(reason) => {
                self.notify_user(
                    NoticeKind::Info,
                    format!("{reason}，录音已自动停止并保存"),
                    cx,
                );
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

    /// Stops and saves. `then` runs after the recording is in the library
    /// (used by quit).
    pub fn stop_recording(&mut self, cx: &mut Context<Self>) {
        self.stop_recording_then(cx, |_, _| {});
    }

    pub fn stop_recording_then(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut AppModel, &mut Context<AppModel>) + 'static,
    ) {
        let RecState::Recording(shared) = std::mem::replace(&mut self.rec, RecState::Stopping)
        else {
            then(self, cx);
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
                this.rec = RecState::Idle;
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
                cx.notify();
                then(this, cx);
            });
        });
        self._tasks.push(task);
    }

    /// Moves a finished M4A into the library as a new recording.
    fn ingest_saved(&mut self, saved: Saved, cx: &mut Context<Self>) {
        let Some(lib) = self.library().cloned() else {
            self.notify_user(
                NoticeKind::Error,
                format!("资料库不可用，录音保留在 {}", saved.m4a_path.display()),
                cx,
            );
            return;
        };
        let title = format!("录音 {}", saved.started_at.format("%Y-%m-%d %H:%M"));
        let meta = Meta {
            title: title.clone(),
            created_at: saved.started_at.fixed_offset(),
            duration_ms: saved.duration_ms,
            source: Source::Recorded,
            mime: "audio/mp4".into(),
            recovered: saved.recovered,
            ..Default::default()
        };
        let path = saved.m4a_path.clone();
        let recovered = saved.recovered;
        let task = cx.spawn(async move |this, cx| {
            let lib2 = lib.clone();
            let r = cx
                .background_executor()
                .spawn(async move { lib2.create_recording(&path, "m4a", meta, true) })
                .await;
            let _ = this.update(cx, |this, cx| match r {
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
                        "无法把录音放进资料库：{e}。文件保留在 {}",
                        saved.m4a_path.display()
                    ),
                    cx,
                ),
            });
        });
        self._tasks.push(task);
    }

    fn recover_orphans(&mut self, cx: &mut Context<Self>) {
        let journal = self.journal_dir();
        let task = cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move { Recorder::recover_orphans(&journal) })
                .await;
            let _ = this.update(cx, |this, cx| {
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
