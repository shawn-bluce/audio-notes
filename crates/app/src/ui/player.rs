//! The app-wide player: at most one recording plays at a time.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::player::AudioPlayer;

pub struct PlayerModel {
    current: Option<(String, AudioPlayer)>,
    /// Recording whose audio is being downloaded from iCloud.
    pub loading: Option<String>,
    pub error: Option<(String, String)>,
    _tick: Option<Task<()>>,
}

pub struct GlobalPlayer(pub Entity<PlayerModel>);
impl Global for GlobalPlayer {}

pub fn player(cx: &App) -> Entity<PlayerModel> {
    cx.global::<GlobalPlayer>().0.clone()
}

impl PlayerModel {
    pub fn new() -> PlayerModel {
        PlayerModel {
            current: None,
            loading: None,
            error: None,
            _tick: None,
        }
    }

    pub fn is_current(&self, id: &str) -> bool {
        self.current.as_ref().is_some_and(|(c, _)| c == id)
    }

    pub fn is_playing(&self, id: &str) -> bool {
        self.current
            .as_ref()
            .is_some_and(|(c, p)| c == id && p.is_playing())
    }

    /// Position in ms if `id` is loaded.
    pub fn position_ms(&self, id: &str) -> Option<u64> {
        self.current
            .as_ref()
            .filter(|(c, _)| c == id)
            .map(|(_, p)| (p.current_time() * 1000.0) as u64)
    }

    pub fn duration_ms(&self, id: &str) -> Option<u64> {
        self.current
            .as_ref()
            .filter(|(c, _)| c == id)
            .map(|(_, p)| (p.duration() * 1000.0) as u64)
    }

    /// Forget a recording (e.g. deleted): stop it and drop any pending load.
    pub fn forget(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.loading.as_deref() == Some(id) {
            self.loading = None;
        }
        if self.is_current(id)
            && let Some((_, p)) = self.current.take()
        {
            p.pause();
        }
        if self.error.as_ref().is_some_and(|(i, _)| i == id) {
            self.error = None;
        }
        cx.notify();
    }

    /// Play/pause toggle for a recording.
    pub fn toggle(&mut self, id: &str, audio: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some((c, p)) = &self.current
            && c == id
        {
            if p.is_playing() {
                p.pause();
            } else {
                p.play();
                self.start_tick(cx);
            }
            cx.notify();
            return;
        }
        self.load_and(id, audio, None, cx);
    }

    /// Seek (ms) and play.
    pub fn play_at(&mut self, id: &str, audio: Option<PathBuf>, ms: u64, cx: &mut Context<Self>) {
        if let Some((c, p)) = &self.current
            && c == id
        {
            p.set_current_time(ms as f64 / 1000.0);
            p.play();
            self.start_tick(cx);
            cx.notify();
            return;
        }
        self.load_and(id, audio, Some(ms), cx);
    }

    /// Pause `id` if it is playing.
    pub fn pause(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some((c, p)) = &self.current
            && c == id
            && p.is_playing()
        {
            p.pause();
            cx.notify();
        }
    }

    /// Seek without changing play state.
    pub fn seek(&mut self, id: &str, ms: u64, cx: &mut Context<Self>) {
        if let Some((c, p)) = &self.current
            && c == id
        {
            p.set_current_time(ms as f64 / 1000.0);
            cx.notify();
        }
    }

    fn load_and(
        &mut self,
        id: &str,
        audio: Option<PathBuf>,
        seek_ms: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, p)) = self.current.take() {
            p.pause();
        }
        let Some(path) = audio else {
            self.error = Some((
                id.to_string(),
                "找不到音频文件（可能还在从 iCloud 同步）".into(),
            ));
            cx.notify();
            return;
        };
        self.error = None;
        self.loading = Some(id.to_string());
        cx.notify();
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let p2 = path.clone();
            let local = cx
                .background_executor()
                .spawn(
                    async move { an_store::download::ensure_local(&p2, Duration::from_secs(600)) },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.loading.as_deref() != Some(id.as_str()) {
                    return; // user moved on
                }
                this.loading = None;
                let opened = local.and_then(|_| AudioPlayer::open(&path));
                match opened {
                    Ok(p) => {
                        if let Some(ms) = seek_ms {
                            p.set_current_time(ms as f64 / 1000.0);
                        }
                        p.play();
                        this.current = Some((id.clone(), p));
                        this.start_tick(cx);
                    }
                    Err(e) => this.error = Some((id.clone(), e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_tick(&mut self, cx: &mut Context<Self>) {
        self._tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        this.current.as_ref().is_some_and(|(_, p)| p.is_playing())
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }
}
