//! [`AppCore`]: startup, events and shared state.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use an_pipeline::{DeepSeekLlm, DoubaoAsr, Keys, Pipeline, Services, StageEvent};
use an_store::{DeviceInfo, InstanceLock, Library, LibraryEvent, LibraryPaths, Recording};

use crate::keys::{KeyKind, KeyStore};
use crate::notify::{self, StageNotice};
use crate::session::Session;
use crate::{AppError, AppResult};

/// How long an app that is just quitting may take.
const INSTANCE_PATIENCE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NoticeKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum LibraryState {
    Loading,
    Ready,
    Failed { reason: String },
}

/// Something changed; read the new state from [`AppCore`].
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum AppEvent {
    /// Loading finished (see [`AppCore::library_state`]).
    LibraryState,
    /// Recordings, settings or hotwords changed (bursts are coalesced).
    LibraryChanged,
    /// [`AppCore::recorder_state`] or [`AppCore::silent_warning`] changed.
    Recorder,
    /// Bring the main window up (a warning needs attention).
    WantsWindow,
    /// A message for the user.
    Notice { kind: NoticeKind, text: String },
    /// A processing stage ended on this Mac.
    StageEnded { notice: StageNotice },
}

/// Receives [`AppEvent`]s on arbitrary Rust threads.
#[uniffi::export(foreign)]
pub trait AppListener: Send + Sync {
    fn on_event(&self, event: AppEvent);
}

pub(crate) enum LibState {
    Loading,
    Ready(Arc<Library>, Pipeline),
    Failed(String),
}

pub(crate) struct Inner {
    listener: Arc<dyn AppListener>,
    pub(crate) local_dir: PathBuf,
    pub(crate) keys: OnceLock<Arc<KeyStore>>,
    pub(crate) lib: Mutex<LibState>,
    /// Held as long as this app runs.
    instance: Mutex<Option<InstanceLock>>,
    pub(crate) session: Mutex<Session>,
    /// Signalled whenever unsaved audio may have become saved.
    pub(crate) saved: Condvar,
}

/// The app's logic. One instance per process.
#[derive(uniffi::Object)]
pub struct AppCore {
    pub(crate) inner: Arc<Inner>,
}

/// Locks, ignoring poisoning: a panicked background job must not take the
/// recording session down with it.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs a job on its own named thread.
pub(crate) fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(f) {
        log::error!("cannot start thread {name}: {e}");
    }
}

struct CachedKeys(Arc<KeyStore>);

impl Keys for CachedKeys {
    fn asr(&self) -> Option<String> {
        self.0.get(KeyKind::Asr)
    }
    fn llm(&self) -> Option<String> {
        self.0.get(KeyKind::DeepSeek)
    }
}

/// The real ASR / LLM services, unless `AUDIO_NOTES_API_BASE` redirects them.
fn services(keys: Arc<KeyStore>) -> Services {
    let mut services = Services::production(Arc::new(CachedKeys(keys)));
    // Development: point both APIs elsewhere (e.g. an unreachable address to
    // exercise the UI without real, billed calls).
    if let Ok(base) = std::env::var("AUDIO_NOTES_API_BASE") {
        log::warn!("AUDIO_NOTES_API_BASE set: ASR and LLM calls go to {base}");
        services.asr = Arc::new(DoubaoAsr {
            base_url: base.clone(),
        });
        services.llm = Arc::new(DeepSeekLlm { base_url: base });
    }
    services
}

fn version() -> String {
    let version = env!("CARGO_PKG_VERSION");
    match option_env!("AN_COMMIT") {
        Some(commit) if !commit.is_empty() => format!("{version}（{commit}）"),
        _ => version.into(),
    }
}

#[uniffi::export]
impl AppCore {
    /// Sets up logging. Nothing else happens until [`Self::start`].
    #[uniffi::constructor]
    pub fn new(listener: Arc<dyn AppListener>) -> Arc<AppCore> {
        crate::logging::init();
        log::info!("AudioNotes {} starting", version());
        AppCore::build(listener, an_store::paths::local_data_dir())
    }

    /// Reads the API keys and opens the library in the background. The first
    /// time, the keys may wait for a Keychain prompt (see [`crate::keys`]).
    pub fn start(&self) {
        let inner = self.inner.clone();
        spawn("app-start", move || {
            let _ = inner.keys.set(Arc::new(KeyStore::load(&inner.local_dir)));
            let root = an_store::paths::default_library_root().map_err(|e| e.to_string());
            inner.open(root, services);
        });
    }

    pub fn library_state(&self) -> LibraryState {
        match &*lock(&self.inner.lib) {
            LibState::Loading => LibraryState::Loading,
            LibState::Ready(..) => LibraryState::Ready,
            LibState::Failed(reason) => LibraryState::Failed {
                reason: reason.clone(),
            },
        }
    }

    /// Writes a line to the app log (`swift` target).
    pub fn log(&self, warning: bool, message: String) {
        let level = if warning {
            log::Level::Warn
        } else {
            log::Level::Info
        };
        log::log!(target: "swift", level, "{message}");
    }

    /// "0.1.0（83a3f0a）"; "+" after the commit means that it was changed.
    pub fn version(&self) -> String {
        version()
    }

    pub fn log_path(&self) -> String {
        crate::logging::log_dir()
            .join("app.log")
            .display()
            .to_string()
    }

    pub fn library_path(&self) -> Option<String> {
        let (lib, _) = self.inner.ready().ok()?;
        Some(lib.paths().root.display().to_string())
    }

    /// This Mac's name as other Macs see it.
    pub fn device_name(&self) -> Option<String> {
        let (lib, _) = self.inner.ready().ok()?;
        Some(lib.device().name.clone())
    }
}

impl AppCore {
    pub(crate) fn build(listener: Arc<dyn AppListener>, local_dir: PathBuf) -> Arc<AppCore> {
        Arc::new(AppCore {
            inner: Arc::new(Inner {
                listener,
                local_dir,
                keys: OnceLock::new(),
                lib: Mutex::new(LibState::Loading),
                instance: Mutex::new(None),
                session: Mutex::new(Session::default()),
                saved: Condvar::new(),
            }),
        })
    }

    pub(crate) fn rec(&self, id: &str) -> Option<Arc<Recording>> {
        self.inner.ready().ok()?.0.get(id)
    }
}

impl Inner {
    pub(crate) fn emit(&self, event: AppEvent) {
        self.listener.on_event(event);
    }

    pub(crate) fn notice(&self, kind: NoticeKind, text: impl Into<String>) {
        let text = text.into();
        match kind {
            NoticeKind::Error => log::warn!("notice: {text}"),
            _ => log::info!("notice: {text}"),
        }
        self.emit(AppEvent::Notice { kind, text });
    }

    /// The open library and its pipeline.
    pub(crate) fn ready(&self) -> AppResult<(Arc<Library>, Pipeline)> {
        match &*lock(&self.lib) {
            LibState::Ready(l, p) => Ok((l.clone(), p.clone())),
            LibState::Loading => Err(AppError::new("资料库还在载入，请稍后再试")),
            LibState::Failed(_) => Err(AppError::new("资料库不可用")),
        }
    }

    /// Opens the library at `root`, starts the pipeline and the event
    /// threads, then recovers interrupted recordings. Blocking.
    pub(crate) fn open(
        self: &Arc<Self>,
        root: Result<PathBuf, String>,
        services: impl FnOnce(Arc<KeyStore>) -> Services,
    ) {
        let opened = (|| {
            let locked = InstanceLock::acquire(&self.local_dir, INSTANCE_PATIENCE)
                .map_err(|e| format!("无法创建本机数据目录：{e}"))?
                .ok_or("另一个 AudioNotes 正在运行。请用已经打开的那个，并退出这一个。")?;
            *lock(&self.instance) = Some(locked);
            let device = DeviceInfo::load_or_create(&self.local_dir)
                .map_err(|e| format!("无法创建本机数据目录：{e}"))?;
            Library::open(LibraryPaths::new(root?), device).map_err(|e| e.to_string())
        })();
        let lib = match opened {
            Ok(lib) => lib,
            Err(e) => {
                log::error!("library open failed: {e}");
                *lock(&self.lib) = LibState::Failed(e);
                self.emit(AppEvent::LibraryState);
                return;
            }
        };
        if let Err(e) = lib.start_watching() {
            log::warn!("cannot watch library: {e}");
        }
        let keys = self
            .keys
            .get_or_init(|| Arc::new(KeyStore::default()))
            .clone();
        let pipeline = Pipeline::start(lib.clone(), services(keys));
        // Subscribe before anything can finish (resumed stages).
        let stages = pipeline.subscribe();
        let events = lib.subscribe();
        log::info!(
            "library opened at {} ({} recordings)",
            lib.paths().root.display(),
            lib.list().len()
        );
        *lock(&self.lib) = LibState::Ready(lib, pipeline);
        self.listen_library(events);
        self.listen_stages(stages);
        self.emit(AppEvent::LibraryState);
        self.recover_orphans();
    }

    fn listen_library(self: &Arc<Self>, rx: async_channel::Receiver<LibraryEvent>) {
        let this = Arc::downgrade(self);
        spawn("library-events", move || {
            while rx.recv_blocking().is_ok() {
                // Coalesce bursts (a scan emits one event per recording).
                std::thread::sleep(Duration::from_millis(50));
                while rx.try_recv().is_ok() {}
                let Some(this) = this.upgrade() else { return };
                this.emit(AppEvent::LibraryChanged);
            }
        });
    }

    fn listen_stages(self: &Arc<Self>, rx: async_channel::Receiver<StageEvent>) {
        let this = Arc::downgrade(self);
        spawn("stage-events", move || {
            while let Ok(ev) = rx.recv_blocking() {
                let Some(this) = this.upgrade() else { return };
                this.stage_ended(&ev);
            }
        });
    }

    pub(crate) fn stage_ended(&self, ev: &StageEvent) {
        // Committed before the event was sent, so this is the new title.
        let title = self
            .ready()
            .ok()
            .and_then(|(lib, _)| lib.get(&ev.id))
            .map(|r| crate::views::full_title(&r));
        if let Some(title) = title {
            self.emit(AppEvent::StageEnded {
                notice: notify::content(ev, title),
            });
        }
    }
}
