//! The recording session: start/stop, permission checks, saving into the
//! library and recovering interrupted recordings. Imports live here too.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use an_recorder::{Levels, RecEvent, Recorder, RecordingHandle, Saved};
use an_store::{Library, Meta, Source};

use crate::AppCore;
use crate::app::{AppEvent, Inner, LibState, NoticeKind, lock, spawn};

const PRIVACY_MIC_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";
const PRIVACY_AUDIO_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture";

/// How long quitting waits for a recorder that is still starting.
const START_PATIENCE: Duration = Duration::from_secs(3);
/// Wait after capture starts before playing the chime.
const PROBE_DELAY: Duration = Duration::from_millis(300);
/// How long after the chime finished its audio may take to reach the tap.
const PROBE_GRACE: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum RecorderState {
    #[default]
    Idle,
    Starting,
    Recording,
    Stopping,
}

/// Elapsed time and input levels while recording.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct LiveStatus {
    pub elapsed_ms: u64,
    /// 0..1
    pub mic: f32,
    /// 0..1
    pub system: f32,
    pub paused: bool,
}

/// A channel stays digitally silent: a privacy permission is probably missing.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SilentWarning {
    pub text: String,
    /// The System Settings pane to open.
    pub settings_url: String,
}

/// Outcome of the start-chime check of the system-audio channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SystemProbe {
    /// Not decided yet (or no recording).
    #[default]
    Pending,
    /// The tap captured audio: the permission works.
    Heard,
    /// The chime played but the tap stayed all-zero: permission missing.
    NotHeard,
    /// The chime could not be played; fall back to the 5 s silence check.
    Unavailable,
}

type SharedHandle = Arc<Mutex<Option<RecordingHandle>>>;

#[derive(Default)]
pub(crate) struct Session {
    pub(crate) state: RecorderState,
    handle: Option<SharedHandle>,
    pub(crate) probe: SystemProbe,
    /// (mic, system) channels that look silent.
    pub(crate) silent: (bool, bool),
    /// Saved recordings still being moved into the library.
    pub(crate) pending_ingests: usize,
    stop_after_start: bool,
    /// The app is quitting: nothing new may start.
    pub(crate) quitting: bool,
}

impl Session {
    /// Quitting now could lose audio.
    pub(crate) fn has_unsaved_audio(&self) -> bool {
        self.state != RecorderState::Idle || self.pending_ingests > 0
    }

    fn is_session(&self, handle: &SharedHandle) -> bool {
        self.state == RecorderState::Recording
            && self.handle.as_ref().is_some_and(|h| Arc::ptr_eq(h, handle))
    }

    pub(crate) fn warning(&self) -> Option<SilentWarning> {
        let system_what = if self.probe == SystemProbe::NotHeard {
            "开始录音时播放的提示音没有被录到（右声道）"
        } else {
            "系统声音（右声道）一直是纯静音"
        };
        let (what, url) = match self.silent {
            (false, false) => return None,
            (true, true) => (
                format!(
                    "麦克风（左声道）一直是纯静音，{system_what}：可能没有授予“麦克风”和“屏幕与系统录音”权限。"
                ),
                PRIVACY_MIC_URL,
            ),
            (true, false) => (
                "麦克风（左声道）一直是纯静音，可能没有授予“麦克风”权限。".to_string(),
                PRIVACY_MIC_URL,
            ),
            (false, true) => (
                format!("{system_what}，可能没有授予“屏幕与系统录音”权限。"),
                PRIVACY_AUDIO_URL,
            ),
        };
        Some(SilentWarning {
            text: format!("{what}请在系统设置 › 隐私与安全性中允许 AudioNotes，然后重新开始录音。"),
            settings_url: url.into(),
        })
    }
}

#[uniffi::export]
impl AppCore {
    pub fn recorder_state(&self) -> RecorderState {
        lock(&self.inner.session).state
    }

    /// Elapsed time and levels while recording. Cheap; poll it.
    pub fn live(&self) -> Option<LiveStatus> {
        let handle = lock(&self.inner.session).handle.clone()?;
        let g = lock(&handle);
        let h = g.as_ref()?;
        Some(LiveStatus {
            elapsed_ms: h.elapsed().as_millis() as u64,
            mic: h.levels.mic(),
            system: h.levels.system(),
            paused: h.is_paused(),
        })
    }

    pub fn silent_warning(&self) -> Option<SilentWarning> {
        lock(&self.inner.session).warning()
    }

    pub fn dismiss_silent_warning(&self) {
        lock(&self.inner.session).silent = (false, false);
        self.inner.emit(AppEvent::Recorder);
    }

    /// Starts or stops recording. While starting, stops as soon as the
    /// recording has started. Returns at once.
    pub fn toggle_recording(&self) {
        let state = lock(&self.inner.session).state;
        match state {
            RecorderState::Idle => self.inner.start_recording(),
            RecorderState::Starting => lock(&self.inner.session).stop_after_start = true,
            RecorderState::Recording => self.inner.stop_recording(),
            RecorderState::Stopping => {}
        }
    }

    /// Pauses the recording, or continues it. Nothing happens unless one is
    /// running. Returns at once.
    pub fn toggle_pause(&self) {
        let Some(handle) = lock(&self.inner.session).handle.clone() else {
            return;
        };
        if let Some(h) = lock(&handle).as_ref() {
            h.set_paused(!h.is_paused());
        }
        self.inner.emit(AppEvent::Recorder);
    }

    /// Recording, or a recording is still being saved.
    pub fn has_unsaved_audio(&self) -> bool {
        lock(&self.inner.session).has_unsaved_audio()
    }

    /// Stops an ongoing recording and waits until everything is saved.
    /// Nothing can be recorded afterwards; call it right before quitting.
    /// Blocking.
    pub fn finish_for_quit(&self) {
        let state = {
            let mut s = lock(&self.inner.session);
            s.quitting = true;
            if s.state == RecorderState::Starting {
                s.stop_after_start = true;
            }
            s.state
        };
        if state == RecorderState::Recording {
            log::info!("quitting while recording: stopping and saving");
            self.inner.stop_recording();
        }
        // Starting can hang for as long as macOS shows a permission prompt;
        // there is no audio to lose yet, so don't wait for that forever.
        let deadline = Instant::now() + START_PATIENCE;
        let mut s = lock(&self.inner.session);
        while s.has_unsaved_audio() {
            let starting = s.state == RecorderState::Starting && s.pending_ingests == 0;
            if starting && Instant::now() >= deadline {
                log::warn!("quitting although the recorder is still starting");
                return;
            }
            let wait = self.inner.saved.wait_timeout(s, Duration::from_millis(200));
            s = wait.unwrap_or_else(|e| e.into_inner()).0;
        }
        log::info!("everything saved; quitting");
    }

    /// Imports audio files one after another in the background; each result
    /// becomes a notice.
    pub fn import_files(&self, paths: Vec<String>) {
        let inner = self.inner.clone();
        spawn("import", move || {
            let (lib, pipeline) = match inner.ready() {
                Ok(r) => r,
                Err(e) => return inner.notice(NoticeKind::Error, format!("无法导入：{e}")),
            };
            for path in paths.iter().map(Path::new) {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                match import_one(&lib, path) {
                    Ok(id) => {
                        inner.notice(NoticeKind::Success, format!("已导入 {name}"));
                        pipeline.on_recording_added(&id);
                    }
                    Err(e) => inner.notice(NoticeKind::Error, format!("{name} 导入失败：{e}")),
                }
            }
        });
    }
}

impl Inner {
    fn start_recording(self: &Arc<Self>) {
        let refused = match &*lock(&self.lib) {
            LibState::Ready(..) => None,
            LibState::Loading => Some("资料库还在载入，请稍后再试".to_string()),
            LibState::Failed(e) => Some(format!("无法录音：{e}")),
        };
        if let Some(msg) = refused {
            return self.notice(NoticeKind::Error, msg);
        }
        {
            let mut s = lock(&self.session);
            if s.state != RecorderState::Idle || s.quitting {
                return;
            }
            s.state = RecorderState::Starting;
            s.stop_after_start = false;
            s.silent = (false, false);
            s.probe = SystemProbe::Pending;
        }
        self.emit(AppEvent::Recorder);
        let this = self.clone();
        spawn("recording-start", move || {
            let journal = an_store::paths::journal_dir(&this.local_dir);
            match Recorder::start(&journal) {
                Ok(handle) => this.started(handle),
                Err(e) => {
                    lock(&this.session).state = RecorderState::Idle;
                    this.saved.notify_all();
                    this.emit(AppEvent::Recorder);
                    this.notice(NoticeKind::Error, format!("无法开始录音：{e:#}"));
                }
            }
        });
    }

    fn started(self: &Arc<Self>, handle: RecordingHandle) {
        let events = handle.events.clone();
        let levels = handle.levels.clone();
        let shared: SharedHandle = Arc::new(Mutex::new(Some(handle)));
        let stop_now = {
            let mut s = lock(&self.session);
            s.state = RecorderState::Recording;
            s.handle = Some(shared.clone());
            s.stop_after_start
        };
        self.emit(AppEvent::Recorder);
        let this = self.clone();
        let session = shared.clone();
        spawn("recorder-events", move || {
            while let Ok(ev) = events.recv_blocking() {
                this.on_rec_event(ev, &session);
            }
        });
        if stop_now {
            return self.stop_recording();
        }
        let this = self.clone();
        spawn("system-audio-probe", move || {
            this.probe_system_audio(&levels, &shared)
        });
    }

    /// Plays the start chime and checks that the system-audio tap hears it
    /// (see `probe`). Skipped when the tap already delivered audio.
    fn probe_system_audio(&self, levels: &Levels, session: &SharedHandle) {
        std::thread::sleep(PROBE_DELAY);
        let heard = || levels.system_signal_frames() > 0;
        // While paused the tap hears nothing, which says nothing.
        let paused = || lock(session).as_ref().is_none_or(|h| h.is_paused());
        let mut result = SystemProbe::Heard;
        if !heard() {
            if !lock(&self.session).is_session(session) {
                return; // stopped already: no chime
            }
            match crate::probe::play_chime(&self.local_dir) {
                Ok(()) => {
                    let deadline = Instant::now() + PROBE_GRACE;
                    while !heard() && !paused() && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    if !heard() {
                        result = if paused() {
                            SystemProbe::Unavailable
                        } else {
                            SystemProbe::NotHeard
                        };
                    }
                }
                Err(e) => {
                    log::warn!("start chime not played: {e}");
                    if !heard() {
                        result = SystemProbe::Unavailable;
                    }
                }
            }
        }
        {
            let mut s = lock(&self.session);
            if !s.is_session(session) {
                return;
            }
            s.probe = result;
        }
        log::info!("system audio probe: {result:?}");
        if result == SystemProbe::NotHeard {
            self.warn_silent(false, true);
        }
    }

    /// Adds channels to the "pure silence, check permissions" warning.
    pub(crate) fn warn_silent(&self, mic: bool, system: bool) {
        {
            let mut s = lock(&self.session);
            let new = (s.silent.0 || mic, s.silent.1 || system);
            if new == s.silent {
                return;
            }
            s.silent = new;
        }
        self.emit(AppEvent::Recorder);
        self.emit(AppEvent::WantsWindow);
    }

    fn on_rec_event(self: &Arc<Self>, ev: RecEvent, session: &SharedHandle) {
        log::info!("recorder event: {ev:?}");
        let reason = match ev {
            RecEvent::Silent { mic, system } => {
                // A microphone always has some noise, so all-zero means no
                // permission. A silent system channel is normal (nothing
                // playing); the start chime decides that one, unless it could
                // not be played.
                let probe = lock(&self.session).probe;
                return self.warn_silent(mic, system && probe == SystemProbe::Unavailable);
            }
            RecEvent::PowerStop(reason) => {
                (NoticeKind::Info, format!("录音已自动停止（{reason}）"))
            }
            RecEvent::Error(msg) => (NoticeKind::Error, format!("录音出错：{msg}")),
            RecEvent::DeviceSwitched { .. }
            | RecEvent::Reconnecting { .. }
            | RecEvent::Started { .. } => return,
        };
        // Only while this recording runs: it may have been stopped by hand.
        if lock(&self.session).is_session(session) {
            self.notice(reason.0, reason.1);
            self.stop_recording();
        }
    }

    /// Stops and saves into the library, in the background.
    fn stop_recording(self: &Arc<Self>) {
        let handle = {
            let mut s = lock(&self.session);
            if s.state != RecorderState::Recording {
                return;
            }
            s.state = RecorderState::Stopping;
            s.handle.take()
        };
        self.emit(AppEvent::Recorder);
        let this = self.clone();
        spawn("recording-stop", move || {
            let handle = handle.and_then(|h| lock(&h).take());
            let result = match handle {
                Some(h) => h.stop(),
                None => Ok(None),
            };
            let saved = match result {
                Ok(Some(saved)) => Some(saved),
                Ok(None) => {
                    this.notice(NoticeKind::Error, "没有录到音频，未创建录音");
                    None
                }
                Err(e) => {
                    this.notice(
                        NoticeKind::Error,
                        format!("保存录音失败：{e:#}。原始数据保留在本机，下次启动时会尝试恢复。"),
                    );
                    None
                }
            };
            {
                // Idle only together with counting the ingest, so a quit
                // request in between still waits for it.
                let mut s = lock(&this.session);
                s.state = RecorderState::Idle;
                s.silent = (false, false);
                if saved.is_some() {
                    s.pending_ingests += 1;
                }
            }
            this.saved.notify_all();
            this.emit(AppEvent::Recorder);
            if let Some(saved) = saved {
                this.ingest(saved);
            }
        });
    }

    /// Moves a finished M4A into the library as a new recording. The caller
    /// has already counted it in `pending_ingests`.
    pub(crate) fn ingest(&self, saved: Saved) {
        let path = saved.m4a_path.display().to_string();
        match self.ready() {
            Ok((lib, pipeline)) => {
                let meta = meta_for_saved(&saved);
                match lib.create_recording(&saved.m4a_path, "m4a", meta, true) {
                    Ok(id) => {
                        let what = if saved.recovered {
                            "已恢复上次中断的录音"
                        } else {
                            "录音已保存到列表"
                        };
                        self.notice(NoticeKind::Success, what);
                        pipeline.on_recording_added(&id);
                    }
                    Err(e) => self.notice(
                        NoticeKind::Error,
                        format!("无法把录音放进资料库：{e}。文件保留在 {path}，下次启动时会重试"),
                    ),
                }
            }
            Err(_) => self.notice(
                NoticeKind::Error,
                format!("资料库不可用，录音保留在 {path}，下次启动时会再放进资料库"),
            ),
        }
        lock(&self.session).pending_ingests -= 1;
        self.saved.notify_all();
    }

    /// Converts leftover journals and picks up M4As that never made it into
    /// the library (e.g. the app was quit mid-ingest). Blocking.
    pub(crate) fn recover_orphans(&self) {
        let journal = an_store::paths::journal_dir(&self.local_dir);
        // Found before a new recording can put its own M4A there: files in
        // use belong to a session, which is only possible after this returns
        // or is excluded by the check below.
        let results = Recorder::recover_orphans(&journal);
        let fresh: Vec<PathBuf> = results
            .iter()
            .filter_map(|r| r.as_ref().ok().map(|s| s.m4a_path.clone()))
            .collect();
        let mut found = {
            let s = lock(&self.session);
            if s.has_unsaved_audio() {
                // The user already recorded something; its M4A may be in the
                // folder right now. Stranded files wait for the next launch.
                Vec::new()
            } else {
                stranded_m4as(&journal, &fresh)
            }
        };
        for r in results {
            match r {
                Ok(saved) => found.push(saved),
                Err(e) => self.notice(
                    NoticeKind::Error,
                    format!(
                        "无法恢复中断的录音（{}）：{}。原始文件已保留。",
                        e.journal.display(),
                        e.message
                    ),
                ),
            }
        }
        lock(&self.session).pending_ingests += found.len();
        for saved in found {
            self.ingest(saved);
        }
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

/// Library metadata for a finished recording.
fn meta_for_saved(saved: &Saved) -> Meta {
    Meta {
        title: an_store::time_title(&saved.started_at),
        created_at: saved.started_at.fixed_offset(),
        duration_ms: saved.duration_ms,
        source: Source::Recorded,
        mime: "audio/mp4".into(),
        recovered: saved.recovered,
        ..Default::default()
    }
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
