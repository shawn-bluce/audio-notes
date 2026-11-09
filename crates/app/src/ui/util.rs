//! Small formatting helpers and shared UI bits.

use an_pipeline::StageView;
use an_store::Recording;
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

/// Distinct, theme-independent speaker colors.
pub fn speaker_color(ix: usize) -> Hsla {
    const HUES: [f32; 8] = [0.58, 0.08, 0.36, 0.83, 0.15, 0.50, 0.95, 0.70];
    hsla(HUES[ix % HUES.len()], 0.55, 0.48, 1.0)
}
