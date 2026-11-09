//! Hotwords editor: one per line, live count and validation, ⌘S to save.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::state::{NoticeKind, model};
use crate::ui::actions::notice;
use crate::ui::style;

pub struct HotwordsView {
    input: Entity<TextareaState>,
    /// The saved list the editor was loaded from.
    saved: Vec<String>,
    /// Words being written; library updates are ignored until they land.
    pending: Option<Vec<String>>,
    _subs: Vec<Subscription>,
}

impl HotwordsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> HotwordsView {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(20)
                .placeholder("一行一个热词，例如人名、项目名、专有名词")
        });
        let m = model(cx);
        let subs = vec![
            cx.subscribe_in(&input, window, |_, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    cx.notify();
                }
            }),
            // Pick up changes from other Macs while there are no local edits.
            cx.observe_in(&m, window, |this, m, window, cx| {
                let lib_words = m
                    .read(cx)
                    .library()
                    .map(|l| l.hotwords())
                    .unwrap_or_default();
                if lib_words != this.saved && !this.is_dirty(cx) {
                    this.saved = lib_words.clone();
                    this.input
                        .update(cx, |s, cx| s.set_value(lib_words.join("\n"), window, cx));
                }
            }),
        ];
        let mut this = HotwordsView {
            input,
            saved: Vec::new(),
            pending: None,
            _subs: subs,
        };
        this.reset(window, cx);
        this
    }

    pub fn set_text(&mut self, t: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |s, cx| s.set_value(t.to_string(), window, cx));
        cx.notify();
    }

    fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Unsaved changes compared with the saved list (whitespace-only
    /// differences don't count).
    pub fn is_dirty(&self, cx: &App) -> bool {
        let lines: Vec<String> = self
            .text(cx)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        lines != self.saved
    }

    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saved = model(cx)
            .read(cx)
            .library()
            .map(|l| l.hotwords())
            .unwrap_or_default();
        let text = self.saved.join("\n");
        self.input.update(cx, |s, cx| s.set_value(text, window, cx));
        cx.notify();
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_dirty(cx) {
            return;
        }
        match an_core::validate::hotwords(&self.text(cx)) {
            Ok(words) => {
                self.saved = words.clone();
                self.pending = Some(words.clone());
                self.input
                    .update(cx, |s, cx| s.set_value(words.join("\n"), window, cx));
                let Some(lib) = model(cx).read(cx).library().cloned() else {
                    self.pending = None;
                    notice(cx, NoticeKind::Error, "资料库不可用");
                    return;
                };
                let n = words.len();
                cx.spawn(async move |this, cx| {
                    let r = cx
                        .background_executor()
                        .spawn(async move { lib.set_hotwords(&words) })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        match r {
                            Ok(()) => notice(cx, NoticeKind::Success, format!("已保存 {n} 个热词")),
                            Err(e) => {
                                this.pending = None;
                                notice(cx, NoticeKind::Error, format!("保存热词失败：{e}"));
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
            }
            Err(e) => notice(cx, NoticeKind::Error, format!("热词未保存：{e}")),
        }
    }
}

impl Render for HotwordsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = style::pal(cx);
        let text = self.text(cx);
        let check = an_core::validate::hotwords(&text);
        let count = match &check {
            Ok(w) => w.len(),
            Err(_) => text.lines().filter(|l| !l.trim().is_empty()).count(),
        };
        let dirty = self.is_dirty(cx);
        let status = match &check {
            Err(e) => div().text_sm().text_color(p.red).child(e.to_string()),
            Ok(_) if dirty => div().text_sm().text_color(p.orange).child("有未保存的修改"),
            Ok(_) => div().text_sm().text_color(p.label2).child("已保存"),
        };
        v_flex()
            .size_full()
            .w_full()
            .max_w(px(680.))
            .mx_auto()
            .px_10()
            .pt_1()
            .pb_6()
            .gap_3()
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::BOLD)
                    .child("热词"),
            )
            .child(
                div()
                    .text_sm()
                    .line_height(rems(1.5))
                    .text_color(p.label2)
                    .child("语音识别时会优先识别这些词，例如人名、项目名、专有名词。一行一个，每个最多 50 个字符，最多 5000 个；保存时自动去掉空行和重复项。所有 Mac 共用。"),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p_1()
                    .rounded(px(10.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(style::alpha(p.separator, 0.6))
                    .child(Textarea::new(&self.input).appearance(false).h_full()),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("{count} 个热词")),
                    )
                    .child(status)
                    .child(div().flex_1())
                    .child(
                        Button::new("save-hotwords")
                            .primary()
                            .label("保存  ⌘S")
                            .disabled(!dirty || check.is_err())
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
