//! Transcript tab: speakers bar (names, "我"), sentences with click-to-play,
//! current-sentence highlight and inline editing.

use an_core::TranscriptView;
use an_pipeline::StageView;
use an_store::Recording;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::state::{NoticeKind, model};
use crate::ui::actions::{self, lib_write, notice};
use crate::ui::detail::DetailView;
use crate::ui::player::player;
use crate::ui::util;

impl DetailView {
    fn current_run(&self, cx: &App) -> String {
        self.rec(cx)
            .and_then(|r| r.transcript.as_ref().map(|t| t.run_id.clone()))
            .unwrap_or_default()
    }

    pub(crate) fn transcript_view(rec: &Recording) -> Option<TranscriptView> {
        let t = rec.transcript.as_ref()?;
        Some(TranscriptView::new(
            &t.utterances,
            &rec.edits.speakers(),
            &rec.edits.overrides,
        ))
    }

    fn start_sentence_edit(
        &mut self,
        index: usize,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_sentence = Some(index);
        self.editing_run = self.current_run(cx);
        self.sentence_input.update(cx, |s, cx| {
            s.set_value(text, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn save_sentence(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.editing_sentence.take() else {
            return;
        };
        cx.notify();
        let raw = self.sentence_input.read(cx).value().to_string();
        let Some(rec) = self.rec(cx) else { return };
        let original = rec
            .transcript
            .as_ref()
            .and_then(|t| t.utterances.get(index))
            .map(|u| u.text.trim().to_string());
        match an_core::validate::utterance_text(&raw) {
            Ok(text) => {
                let id = self.id.clone();
                let run = self.editing_run.clone();
                lib_write(cx, "修改句子", move |lib| {
                    lib.update_edits(&id, |e| {
                        if e.transcript_run != run {
                            return Err("转写已经更新，请重新修改".into());
                        }
                        if original.as_deref() == Some(text.as_str()) {
                            e.overrides.remove(&index);
                        } else {
                            e.overrides.insert(index, text);
                        }
                        Ok(())
                    })
                });
            }
            Err(e) => notice(cx, NoticeKind::Error, format!("未保存：{e}")),
        }
    }

    fn start_speaker_edit(
        &mut self,
        speaker: String,
        current: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_speaker = Some(speaker);
        self.editing_run = self.current_run(cx);
        self.speaker_input.update(cx, |s, cx| {
            s.set_value(current, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn save_speaker_name(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(speaker) = self.editing_speaker.take() else {
            return;
        };
        cx.notify();
        let raw = self.speaker_input.read(cx).value().to_string();
        match an_core::validate::speaker_name(&raw) {
            Ok(name) => {
                let id = self.id.clone();
                let run = self.editing_run.clone();
                lib_write(cx, "命名说话人", move |lib| {
                    lib.update_edits(&id, |e| {
                        if e.transcript_run != run {
                            return Err("转写已经更新，请重新命名".into());
                        }
                        match name {
                            Some(n) => {
                                e.speaker_names.insert(speaker, n);
                            }
                            None => {
                                e.speaker_names.remove(&speaker);
                            }
                        }
                        Ok(())
                    })
                });
            }
            Err(e) => notice(cx, NoticeKind::Error, format!("未保存：{e}")),
        }
    }

    fn toggle_me(&mut self, speaker: String, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let run = self.current_run(cx);
        lib_write(cx, "标记\"我\"", move |lib| {
            lib.update_edits(&id, |e| {
                if e.transcript_run != run {
                    return Err("转写已经更新，请重试".into());
                }
                e.me = if e.me == speaker {
                    String::new()
                } else {
                    speaker
                };
                Ok(())
            })
        });
    }

    pub(crate) fn render_transcript(
        &mut self,
        rec: &Recording,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = cx.theme().clone();
        let pipeline = model(cx).read(cx).pipeline.clone();
        let view_state = pipeline
            .as_ref()
            .map(|p| p.stage_view(&rec.job.transcription))
            .unwrap_or(StageView::Idle);
        let Some(view) = Self::transcript_view(rec) else {
            let msg = match view_state {
                StageView::Idle => "还没有转写。点上方\"开始识别\"。",
                StageView::Queued { .. } | StageView::Running { .. } => "语音识别进行中…",
                StageView::Done => "正在等待 iCloud 同步转写结果…",
                StageView::Interrupted { .. } => "语音识别已中断，可以重跑。",
                StageView::Failed(_) => "语音识别失败。",
            };
            return div()
                .text_sm()
                .text_color(th.muted_foreground)
                .child(msg)
                .into_any_element();
        };
        // Proofreading only on a finished transcription; drop edits that
        // belong to an older run.
        let can_edit = rec.job.transcription.state == an_store::StageState::Done;
        let run = rec
            .transcript
            .as_ref()
            .map(|t| t.run_id.clone())
            .unwrap_or_default();
        if (self.editing_sentence.is_some() || self.editing_speaker.is_some())
            && (self.editing_run != run || !can_edit)
        {
            self.editing_sentence = None;
            self.editing_speaker = None;
        }
        if view.is_empty() {
            return div()
                .text_sm()
                .text_color(th.muted_foreground)
                .child("没有识别到语音")
                .into_any_element();
        }

        // Speakers bar.
        let mut speakers = h_flex().flex_wrap().gap_2().items_center();
        for sp in view.speaker_ids() {
            let label = view.label(sp).unwrap_or_default();
            let color = util::speaker_color(view.color_index(sp).unwrap_or(0));
            let is_me = view.speakers().is_me(sp);
            let name = view.speakers().name(sp).unwrap_or("").to_string();
            let editing = self.editing_speaker.as_deref() == Some(sp.as_str());
            let sp1 = sp.clone();
            let sp2 = sp.clone();
            let chip = if editing {
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .w(px(160.))
                            .child(Input::new(&self.speaker_input).xsmall()),
                    )
                    .child(
                        Button::new(SharedString::from(format!("sp-ok-{sp}")))
                            .xsmall()
                            .primary()
                            .label("保存")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_speaker_name(window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("sp-no-{sp}")))
                            .xsmall()
                            .ghost()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editing_speaker = None;
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            } else {
                h_flex()
                    .gap_1()
                    .pl_2()
                    .pr_1()
                    .py(px(2.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(th.border)
                    .child(div().size(px(8.)).rounded_full().bg(color))
                    .child(div().text_sm().child(label))
                    .when(can_edit, |d| {
                        d.child(
                            Button::new(SharedString::from(format!("sp-name-{sp}")))
                                .xsmall()
                                .ghost()
                                .label("命名")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_speaker_edit(sp1.clone(), name.clone(), window, cx)
                                })),
                        )
                    })
                    .when(can_edit, |d| {
                        d.child(
                            Button::new(SharedString::from(format!("sp-me-{sp}")))
                                .xsmall()
                                .ghost()
                                .label(if is_me { "取消\"我\"" } else { "是我" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_me(sp2.clone(), cx)
                                })),
                        )
                    })
                    .into_any_element()
            };
            speakers = speakers.child(chip);
        }
        let full = view.full_text();
        let toolbar = h_flex()
            .gap_2()
            .child(div().flex_1().child(speakers))
            .child(
                Button::new("copy-transcript")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Copy)
                    .label("复制全文")
                    .on_click(move |_, _, cx| actions::copy_text(cx, full.clone(), "转写全文")),
            );

        // Current sentence while playing this recording.
        let p = player(cx).read(cx);
        let active = p
            .position_ms(&self.id)
            .filter(|_| p.is_current(&self.id))
            .and_then(|ms| view.active_sentence(ms as i64));

        let mut list = v_flex().gap_1();
        for (pos, s) in view.sentences().iter().enumerate() {
            let label = view.label(&s.speaker).unwrap_or_default();
            let color = util::speaker_color(view.color_index(&s.speaker).unwrap_or(0));
            let is_active = active == Some(pos);
            let editing = self.editing_sentence == Some(s.index);
            let start = s.start_ms.max(0) as u64;
            let index = s.index;
            let text = s.text.clone();
            let head = h_flex()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .text_color(th.muted_foreground)
                        .child(format!("[{}]", util::clock(start))),
                )
                .when(s.turn_start, |d| {
                    d.child(
                        div()
                            .text_color(color)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label.clone()),
                    )
                });
            let body: AnyElement = if editing {
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.sentence_input).small()),
                    )
                    .child(
                        Button::new(SharedString::from(format!("s-ok-{index}")))
                            .xsmall()
                            .primary()
                            .label("保存")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_sentence(window, cx)),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("s-no-{index}")))
                            .xsmall()
                            .ghost()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editing_sentence = None;
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            } else {
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(
                        div()
                            .id(SharedString::from(format!("s-{index}")))
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .cursor_pointer()
                            .child(text.clone())
                            .when(s.edited, |d| d.italic())
                            .on_click(cx.listener(move |this, _, _, cx| this.play_from(start, cx))),
                    )
                    .when(can_edit, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("s-edit-{index}")))
                                .cursor_pointer()
                                .text_color(th.muted_foreground.opacity(0.6))
                                .hover(|st| st.text_color(th.foreground))
                                .child(Icon::new(IconName::Replace).xsmall())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_sentence_edit(index, text.clone(), window, cx)
                                })),
                        )
                    })
                    .into_any_element()
            };
            list = list.child(
                v_flex()
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .when(s.turn_start && pos > 0, |d| d.mt_2())
                    .when(is_active, |d| d.bg(th.accent))
                    .child(head)
                    .child(body),
            );
        }
        v_flex()
            .gap_3()
            .child(toolbar)
            .child(
                div()
                    .text_xs()
                    .text_color(th.muted_foreground)
                    .child("点句子从该处播放；点右侧图标修改（清空表示删除这句）。"),
            )
            .child(list)
            .into_any_element()
    }

    pub(crate) fn render_summary(&mut self, rec: &Recording, cx: &mut Context<Self>) -> AnyElement {
        let th = cx.theme().clone();
        let pipeline = model(cx).read(cx).pipeline.clone();
        let view_state = pipeline
            .as_ref()
            .map(|p| p.stage_view(&rec.job.summary))
            .unwrap_or(StageView::Idle);
        let Some(sf) = rec.summary.clone() else {
            let msg = match view_state {
                StageView::Idle => "还没有总结。语音识别完成后点上方\"生成总结\"。",
                StageView::Queued { .. } | StageView::Running { .. } => "AI 总结进行中…",
                StageView::Done => "正在等待 iCloud 同步总结…",
                StageView::Interrupted { .. } => "AI 总结已中断，可以重跑。",
                StageView::Failed(_) => "AI 总结失败。",
            };
            return div()
                .text_sm()
                .text_color(th.muted_foreground)
                .child(msg)
                .into_any_element();
        };
        let s = &sf.summary;
        let section = |title: &str, color: Hsla| {
            div()
                .mt_3()
                .mb_1()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(title.to_string())
        };
        let bullet = |text: String| {
            h_flex()
                .gap_2()
                .items_start()
                .text_sm()
                .child(div().text_color(th.muted_foreground).child("•"))
                .child(div().flex_1().min_w_0().child(text))
        };
        let mut col = v_flex().gap_1().max_w(px(760.));
        let copy = actions::summary_text(rec).unwrap_or_default();
        col = col.child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(s.title.clone()),
                )
                .child(
                    Button::new("copy-summary")
                        .xsmall()
                        .ghost()
                        .icon(IconName::Copy)
                        .label("复制全文")
                        .on_click(move |_, _, cx| actions::copy_text(cx, copy.clone(), "总结")),
                ),
        );
        for p in s.paragraphs() {
            col = col.child(
                div()
                    .text_sm()
                    .line_height(rems(1.6))
                    .mb_2()
                    .child(p.to_string()),
            );
        }
        if !s.attention.is_empty() {
            let mut box_ = v_flex()
                .gap_1()
                .mt_2()
                .p_3()
                .rounded(px(8.))
                .bg(th.warning.opacity(0.12))
                .border_1()
                .border_color(th.warning.opacity(0.5))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("值得你关注"),
                );
            for a in &s.attention {
                box_ = box_.child(bullet(a.clone()));
            }
            col = col.child(box_);
        }
        if !s.conclusions.is_empty() {
            col = col.child(section("重要结论", th.foreground));
            for c in &s.conclusions {
                col = col.child(bullet(c.clone()));
            }
        }
        if !s.action_items.is_empty() {
            col = col.child(section("待办", th.foreground));
            for a in s.action_items_mine_first() {
                let mut meta = Vec::new();
                if let Some(o) = a.display_owner() {
                    meta.push(format!("负责人：{o}"));
                }
                if let Some(d) = a.display_due() {
                    meta.push(format!("截止：{d}"));
                }
                col = col.child(
                    h_flex()
                        .gap_2()
                        .items_start()
                        .px_2()
                        .py_1()
                        .rounded(px(6.))
                        .when(a.mine, |d| d.bg(th.primary.opacity(0.10)))
                        .child(div().text_sm().child(if a.mine { "☐" } else { "○" }))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .when(a.mine, |d| d.font_weight(FontWeight::MEDIUM))
                                        .child(if a.mine {
                                            format!("{}（我的）", a.task)
                                        } else {
                                            a.task.clone()
                                        }),
                                )
                                .when(!meta.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_xs()
                                            .text_color(th.muted_foreground)
                                            .child(meta.join("  ·  ")),
                                    )
                                }),
                        ),
                );
            }
        }
        if !s.key_points.is_empty() {
            col = col.child(section("要点", th.foreground));
            for k in &s.key_points {
                col = col.child(bullet(k.clone()));
            }
        }
        col = col.child(
            div()
                .mt_4()
                .text_xs()
                .text_color(th.muted_foreground)
                .child(format!("由 {} 生成", sf.model)),
        );
        col.into_any_element()
    }
}

trait HslaExt {
    fn opacity(self, a: f32) -> Hsla;
}
impl HslaExt for Hsla {
    fn opacity(self, a: f32) -> Hsla {
        Hsla {
            a: self.a * a,
            ..self
        }
    }
}
