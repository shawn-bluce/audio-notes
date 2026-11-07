//! Small formatting helpers and shared UI bits.

use an_pipeline::StageView;
use an_store::Recording;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::*;

/// `12:34` / `1:02:03` for milliseconds.
pub fn clock(ms: u64) -> String {
    an_core::textfmt::clock(ms as i64)
}

/// `2026-11-06 14:30（星期五）` in local time.
pub fn when(rec: &Recording) -> String {
    an_core::textfmt::date_time_with_weekday(&rec.created_local())
}

/// Short date for list rows: `11-06 14:30` this year, else `2025-11-06`.
pub fn short_when(rec: &Recording) -> String {
    let t = rec.created_local();
    let now = chrono::Local::now();
    if t.format("%Y").to_string() == now.format("%Y").to_string() {
        t.format("%m-%d %H:%M").to_string()
    } else {
        t.format("%Y-%m-%d").to_string()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Muted,
    Active,
    Ok,
    Bad,
    Warn,
}

pub fn tone_of(v: &StageView) -> Tone {
    match v {
        StageView::Idle => Tone::Muted,
        StageView::Queued { .. } | StageView::Running { .. } => Tone::Active,
        StageView::Interrupted { .. } => Tone::Warn,
        StageView::Done => Tone::Ok,
        StageView::Failed(_) => Tone::Bad,
    }
}

pub fn tone_color(t: Tone, cx: &App) -> Hsla {
    let th = cx.theme();
    match t {
        Tone::Muted => th.muted_foreground.opacity(0.45),
        Tone::Active => th.info,
        Tone::Ok => th.success,
        Tone::Bad => th.danger,
        Tone::Warn => th.warning,
    }
}

/// A small colored dot.
pub fn dot(t: Tone, cx: &App) -> Div {
    div().size(px(7.)).rounded_full().bg(tone_color(t, cx))
}

trait Opacity {
    fn opacity(self, a: f32) -> Hsla;
}
impl Opacity for Hsla {
    fn opacity(self, a: f32) -> Hsla {
        Hsla {
            a: self.a * a,
            ..self
        }
    }
}

/// Distinct, theme-independent speaker colors.
pub fn speaker_color(ix: usize) -> Hsla {
    const HUES: [f32; 8] = [0.58, 0.08, 0.36, 0.83, 0.15, 0.50, 0.95, 0.70];
    hsla(HUES[ix % HUES.len()], 0.55, 0.48, 1.0)
}
