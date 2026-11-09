//! Transcript tab: speakers bar (names, "我"), sentences with click-to-play,
//! current-sentence highlight and inline editing.

use an_core::{Speakers, TranscriptView};
use an_pipeline::StageView;
use an_store::Recording;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::state::{NoticeKind, model};
use crate::ui::actions::{lib_write, notice};
use crate::ui::detail::{DetailTab, DetailView};
use crate::ui::icons::AppIcon;
use crate::ui::player::player;
use crate::ui::style;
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

    pub(crate) fn save_speaker_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(speaker) = self.editing_speaker.take() else {
            return;
        };
        cx.notify();
        let raw = self.speaker_input.read(cx).value().to_string();
        let run = self.editing_run.clone();
        match an_core::validate::speaker_name(&raw) {
            Ok(Some(name)) => {
                if let Some((other, other_label)) = self.same_name_speaker(&speaker, &name, cx) {
                    self.confirm_merge(speaker, other, other_label, name, run, window, cx);
                } else {
                    write_speakers(cx, &self.id, run, "命名说话人", move |s| {
                        s.set_name(&speaker, Some(name))
                    });
                }
            }
            Ok(None) => write_speakers(cx, &self.id, run, "命名说话人", move |s| {
                s.set_name(&speaker, None)
            }),
            Err(e) => notice(cx, NoticeKind::Error, format!("未保存：{e}")),
        }
    }

    /// Another speaker already shown as `name` (by name or by label, e.g.
    /// "我" or "说话人 2"): its id and label.
    fn same_name_speaker(&self, speaker: &str, name: &str, cx: &App) -> Option<(String, String)> {
        let rec = self.rec(cx)?;
        let view = Self::transcript_view(&rec)?;
        let me = view.speakers().resolve(speaker).to_owned();
        view.speaker_ids()
            .iter()
            .filter(|other| **other != me)
            .find(|other| {
                view.speakers().name(other) == Some(name)
                    || view.label(other).as_deref() == Some(name)
            })
            .map(|other| (other.clone(), view.label(other).unwrap_or_default()))
    }

    /// Naming `speaker` like an existing speaker: merge the two, keep them
    /// apart under the same name, or cancel.
    #[allow(clippy::too_many_arguments)]
    fn confirm_merge(
        &mut self,
        speaker: String,
        other: String,
        other_label: String,
        name: String,
        run: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this_label = self
            .rec(cx)
            .and_then(|r| Self::transcript_view(&r))
            .and_then(|v| v.label(&speaker))
            .unwrap_or_default();
        let rec_id = self.id.clone();
        let view = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (rec_id, speaker, other, name, run, view) = (
                rec_id.clone(),
                speaker.clone(),
                other.clone(),
                name.clone(),
                run.clone(),
                view.clone(),
            );
            let keep = {
                let (rec_id, speaker, name, run) =
                    (rec_id.clone(), speaker.clone(), name.clone(), run.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let (speaker, name) = (speaker.clone(), name.clone());
                    write_speakers(cx, &rec_id, run.clone(), "命名说话人", move |s| {
                        s.set_name(&speaker, Some(name))
                    });
                    window.close_dialog(cx);
                }
            };
            dialog
                .bg(cx.theme().popover)
                .title(format!("已经有一位「{other_label}」"))
                .width(px(440.))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "要把「{this_label}」合并到「{other_label}」吗？合并后两边的话都算作同一个人，转写、复制、导出和之后的总结都会跟着变。以后可以在说话人上点「还原」拆开。"
                        )),
                )
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|b| b.label("取消")))
                        .child(Button::new("merge-keep").label("不合并，都叫这个名字").on_click(keep))
                        .child(DialogAction::new().child(Button::new("merge-ok").primary().label("合并"))),
                )
                .on_ok(move |_, _, cx| {
                    let (speaker2, other2) = (speaker.clone(), other.clone());
                    write_speakers(cx, &rec_id, run.clone(), "合并说话人", move |s| {
                        s.merge(&speaker2, &other2);
                    });
                    let (speaker, other) = (speaker.clone(), other.clone());
                    view.update(cx, |this, cx| {
                        if this.focus_speaker.as_deref() == Some(speaker.as_str()) {
                            this.focus_speaker = Some(other);
                            cx.notify();
                        }
                    })
                    .ok();
                    true
                })
        });
    }

    fn reset_speaker(&mut self, speaker: String, cx: &mut Context<Self>) {
        let run = self.current_run(cx);
        write_speakers(cx, &self.id, run, "还原说话人", move |s| {
            s.reset(&speaker)
        });
    }

    fn confirm_reset_speakers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let run = self.current_run(cx);
        window.open_alert_dialog(cx, move |a, _, cx| {
            let (id, run) = (id.clone(), run.clone());
            a.bg(cx.theme().popover)
                .title("把说话人还原成识别结果？")
                .description(
                    "清除所有名字、\"我\"的标记和合并，说话人恢复成语音识别返回的样子。句子的文字修改会保留。",
                )
                .confirm()
                .ok_text("全部还原")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .on_ok(move |_, _, cx| {
                    write_speakers(cx, &id, run.clone(), "还原说话人", Speakers::reset_all);
                    true
                })
        });
    }

    /// Debug scripting (`AN_SCRIPT`): `speaker:N` focuses the N-th speaker
    /// (1-based, in chip order), `speakername:N|NAME` names them as if typed,
    /// `speakerstep:next|prev`, `speakeronly:on|off`, `speakerreset:N|all`.
    pub(crate) fn debug_speaker(
        &mut self,
        cmd: &str,
        arg: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let nth = |n: &str, this: &Self, cx: &App| -> Option<String> {
            let view = this.rec(cx).and_then(|r| Self::transcript_view(&r))?;
            let i: usize = n.trim().parse().ok()?;
            view.speaker_ids().get(i.checked_sub(1)?).cloned()
        };
        match cmd {
            "speaker" => {
                if let Some(sp) = nth(arg, self, cx) {
                    self.toggle_focus(sp, cx);
                }
            }
            "speakername" => {
                let (n, name) = arg.split_once('|').unwrap_or((arg, ""));
                if let Some(sp) = nth(n, self, cx) {
                    self.start_speaker_edit(sp, name.to_string(), window, cx);
                    self.save_speaker_name(window, cx);
                }
            }
            "speakerstep" => self.focus_step(arg != "prev", cx),
            "speakeronly" => {
                self.focus_only = arg != "off";
                cx.notify();
            }
            "speakerreset" if arg == "all" => self.confirm_reset_speakers(window, cx),
            "speakerreset" => {
                if let Some(sp) = nth(arg, self, cx) {
                    self.reset_speaker(sp, cx);
                }
            }
            _ => {}
        }
    }

    // ----- focusing one speaker -----

    /// Playhead (ms) if this recording is loaded in the player.
    fn playhead(&self, cx: &App) -> Option<i64> {
        let pl = player(cx).read(cx);
        pl.position_ms(&self.id)
            .filter(|_| pl.is_current(&self.id))
            .map(|ms| ms as i64)
    }

    pub(crate) fn toggle_focus(&mut self, speaker: String, cx: &mut Context<Self>) {
        self.focus_speaker = if self.focus_speaker.as_deref() == Some(speaker.as_str()) {
            None
        } else {
            Some(speaker)
        };
        cx.notify();
    }

    /// Plays the focused speaker's next (or previous) sentence.
    pub(crate) fn focus_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(sp) = self.focus_speaker.clone() else {
            return;
        };
        let Some(view) = self.rec(cx).and_then(|r| Self::transcript_view(&r)) else {
            return;
        };
        let at = self.playhead(cx);
        let target = if forward {
            view.next_of(&sp, at)
        } else {
            at.and_then(|ms| view.prev_of(&sp, ms))
        };
        if let Some(pos) = target {
            self.jump_to(&view, pos, cx);
        }
    }

    fn jump_to(&mut self, view: &TranscriptView, pos: usize, cx: &mut Context<Self>) {
        let s = &view.sentences()[pos];
        if self.tab == DetailTab::Transcript {
            self.scroll_to_sentence = Some(s.index);
        }
        self.play_from(s.start_ms.max(0) as u64, cx);
    }

    /// "只播放 TA 的话": when playback leaves the focused speaker's
    /// sentences, jump to their next one, or pause after their last.
    pub(crate) fn follow_focus(&mut self, cx: &mut Context<Self>) {
        if !self.focus_only || !player(cx).read(cx).is_playing(&self.id) {
            return;
        }
        let Some(sp) = self.focus_speaker.clone() else {
            return;
        };
        let Some(ms) = self.playhead(cx) else { return };
        let Some(view) = self.rec(cx).and_then(|r| Self::transcript_view(&r)) else {
            return;
        };
        // A little lead so a seek that lands just before the start counts.
        if view.in_turn_of(&sp, ms, 300) {
            return;
        }
        match view.next_of(&sp, Some(ms)) {
            Some(pos) => self.jump_to(&view, pos, cx),
            None => {
                let id = self.id.clone();
                player(cx).update(cx, |p, cx| p.pause(&id, cx));
            }
        }
    }

    /// Drops the focus when its speaker is gone (merged away, new run).
    pub(crate) fn check_focus(&mut self, rec: &Recording) {
        if let Some(sp) = &self.focus_speaker {
            let alive = Self::transcript_view(rec)
                .is_some_and(|v| v.speaker_ids().iter().any(|id| id == sp));
            if !alive {
                self.focus_speaker = None;
            }
        }
    }

    /// The bar above the player while a speaker is focused.
    pub(crate) fn render_focus_bar(
        &mut self,
        rec: &Recording,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sp = self.focus_speaker.clone()?;
        let view = Self::transcript_view(rec)?;
        let p = style::pal(cx);
        let label = view.label(&sp)?;
        let color = util::speaker_color(view.color_index(&sp).unwrap_or(0));
        let at = self.playhead(cx);
        let (k, n) = view.progress_of(&sp, at);
        let has_prev = at.is_some_and(|ms| view.prev_of(&sp, ms).is_some());
        let has_next = view.next_of(&sp, at).is_some();
        let progress = if k == 0 {
            format!("共 {n} 句")
        } else {
            format!("第 {k} / {n} 句")
        };
        Some(
            h_flex()
                .px_5()
                .pt_2()
                .gap_2()
                .items_center()
                .child(div().flex_none().size(px(8.)).rounded_full().bg(color))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.label)
                        .child(format!("{label} 的话")),
                )
                .child(div().text_xs().text_color(p.label2).child(progress))
                .child(
                    Button::new("focus-prev")
                        .xsmall()
                        .ghost()
                        .icon(gpui_kit::component::IconName::ChevronLeft)
                        .label("上一句")
                        .disabled(!has_prev)
                        .on_click(cx.listener(|this, _, _, cx| this.focus_step(false, cx))),
                )
                .child(
                    Button::new("focus-next")
                        .xsmall()
                        .ghost()
                        .icon(gpui_kit::component::IconName::ChevronRight)
                        .label("下一句")
                        .disabled(!has_next)
                        .on_click(cx.listener(|this, _, _, cx| this.focus_step(true, cx))),
                )
                .child(
                    gpui_kit::component::switch::Switch::new("focus-only")
                        .xsmall()
                        .checked(self.focus_only)
                        .label("只播放 TA 的话")
                        .on_change(cx.listener(|this, v: &bool, _, cx| {
                            this.focus_only = *v;
                            this.follow_focus(cx);
                            cx.notify();
                        })),
                )
                .child(div().flex_1())
                .child(
                    Button::new("focus-close")
                        .xsmall()
                        .ghost()
                        .icon(gpui_kit::component::IconName::Close)
                        .tooltip("退出（不再突出这个人）")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.focus_speaker = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    /// The focused speaker's sentences as marks on a strip under the seek
    /// slider (same width, so they line up with the track).
    pub(crate) fn render_focus_marks(
        &mut self,
        rec: &Recording,
        dur_ms: u64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sp = self.focus_speaker.clone()?;
        if dur_ms == 0 {
            return None;
        }
        let view = Self::transcript_view(rec)?;
        let p = style::pal(cx);
        let color = util::speaker_color(view.color_index(&sp).unwrap_or(0));
        let dur = dur_ms as f32;
        let mut strip = div()
            .relative()
            .w_full()
            .h(px(6.))
            .rounded(px(3.))
            .bg(p.fill);
        for pos in view.positions_of(&sp) {
            let s = &view.sentences()[pos];
            let start = (s.start_ms.max(0) as f32 / dur).clamp(0., 1.);
            let width = ((s.end_ms - s.start_ms).max(0) as f32 / dur).clamp(0., 1. - start);
            let at = s.start_ms.max(0) as u64;
            let index = s.index;
            strip = strip.child(
                div()
                    .id(SharedString::from(format!("mark-{index}")))
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(start))
                    .w(relative(width))
                    .min_w(px(3.))
                    .rounded(px(2.))
                    .bg(color)
                    .cursor_pointer()
                    .hover(|st| st.opacity(0.7))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.tab == DetailTab::Transcript {
                            this.scroll_to_sentence = Some(index);
                        }
                        this.play_from(at, cx);
                    })),
            );
        }
        Some(strip.into_any_element())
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

    fn placeholder(text: &str, p: &style::Palette) -> AnyElement {
        div()
            .py_8()
            .text_sm()
            .text_center()
            .text_color(p.label2)
            .child(text.to_string())
            .into_any_element()
    }

    pub(crate) fn render_transcript(
        &mut self,
        rec: &Recording,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = style::pal(cx);
        let pipeline = model(cx).read(cx).pipeline.clone();
        let view_state = pipeline
            .as_ref()
            .map(|p| p.stage_view(&rec.job.transcription))
            .unwrap_or(StageView::Idle);
        let Some(view) = Self::transcript_view(rec) else {
            let msg = match view_state {
                StageView::Idle => "还没有转写。点上方的\"开始识别\"。",
                StageView::Queued { .. } | StageView::Running { .. } => "语音识别进行中…",
                StageView::Done => "正在等待 iCloud 同步转写结果…",
                StageView::Interrupted { .. } => "语音识别已中断，可以重跑。",
                StageView::Failed(_) => "语音识别失败。",
            };
            return Self::placeholder(msg, &p);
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
            return Self::placeholder("没有识别到语音", &p);
        }

        // Speakers. Clicking one focuses them (see the bar above the player).
        let focus = self.focus_speaker.clone();
        let mut speakers = h_flex().flex_wrap().gap_2().items_center();
        for sp in view.speaker_ids() {
            let label = view.label(sp).unwrap_or_default();
            let color = util::speaker_color(view.color_index(sp).unwrap_or(0));
            let is_me = view.speakers().is_me(sp);
            let marked = view.speakers().is_marked(sp);
            let merged = view.speakers().merged_into(sp).len();
            let focused = focus.as_deref() == Some(sp.as_str());
            let name = view.speakers().name(sp).unwrap_or("").to_string();
            let editing = self.editing_speaker.as_deref() == Some(sp.as_str());
            let (sp1, sp2, sp3, sp4) = (sp.clone(), sp.clone(), sp.clone(), sp.clone());
            let chip = if editing {
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .w(px(160.))
                            .child(Input::new(&self.speaker_input).small()),
                    )
                    .child(
                        Button::new(SharedString::from(format!("sp-ok-{sp}")))
                            .small()
                            .primary()
                            .label("保存")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_speaker_name(window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("sp-no-{sp}")))
                            .small()
                            .ghost()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editing_speaker = None;
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            } else {
                let link = |id: String, text: &'static str| {
                    div()
                        .id(SharedString::from(id))
                        .px_1()
                        .text_xs()
                        .text_color(p.accent)
                        .cursor_pointer()
                        .rounded(px(4.))
                        .hover(|s| s.bg(p.accent_soft))
                        .child(text)
                };
                h_flex()
                    .gap_1()
                    .pr_1()
                    .rounded_full()
                    .border_1()
                    .border_color(if focused {
                        color
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .bg(if focused { p.accent_soft } else { p.fill })
                    .child(
                        h_flex()
                            .id(SharedString::from(format!("sp-focus-{sp}")))
                            .gap_1()
                            .pl_2()
                            .py(px(3.))
                            .cursor_pointer()
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(if focused {
                                    "取消突出"
                                } else {
                                    "突出 TA 的话，可以一句一句地听"
                                })
                                .build(window, cx)
                            })
                            .child(div().size(px(8.)).rounded_full().bg(color))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .pr_1()
                                    .child(label),
                            )
                            .when(merged > 0, |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .text_color(p.label3)
                                        .pr_1()
                                        .child(format!("已合并 {merged} 位")),
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_focus(sp3.clone(), cx)
                            })),
                    )
                    .when(can_edit, |d| {
                        d.child(link(format!("sp-name-{sp}"), "命名").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.start_speaker_edit(sp1.clone(), name.clone(), window, cx)
                            },
                        )))
                        .child(
                            link(
                                format!("sp-me-{sp}"),
                                if is_me { "取消\"我\"" } else { "是我" },
                            )
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.toggle_me(sp2.clone(), cx)),
                            ),
                        )
                        .when(marked, |d| {
                            d.child(
                                link(format!("sp-reset-{sp}"), "还原")
                                    .tooltip(|window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            "清除名字、\"我\"和合并，恢复成识别结果",
                                        )
                                        .build(window, cx)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reset_speaker(sp4.clone(), cx)
                                    })),
                            )
                        })
                    })
                    .into_any_element()
            };
            speakers = speakers.child(chip);
        }
        if can_edit && !view.speakers().is_default() {
            speakers = speakers.child(
                div()
                    .id("sp-reset-all")
                    .px_1()
                    .text_xs()
                    .text_color(p.label2)
                    .cursor_pointer()
                    .rounded(px(4.))
                    .hover(|s| s.bg(p.hover).text_color(p.accent))
                    .child("全部还原")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.confirm_reset_speakers(window, cx)),
                    ),
            );
        }

        // Current sentence while playing this recording.
        let pl = player(cx).read(cx);
        let active = pl
            .position_ms(&self.id)
            .filter(|_| pl.is_current(&self.id))
            .and_then(|ms| view.active_sentence(ms as i64));

        let scroll_target = self.scroll_to_sentence.take();
        let mut list = v_flex().gap(px(2.));
        for (pos, s) in view.sentences().iter().enumerate() {
            let dimmed = focus.as_deref().is_some_and(|f| f != s.speaker);
            let label = view.label(&s.speaker).unwrap_or_default();
            let color = util::speaker_color(view.color_index(&s.speaker).unwrap_or(0));
            let is_active = active == Some(pos);
            let editing = self.editing_sentence == Some(s.index);
            let start = s.start_ms.max(0) as u64;
            let index = s.index;
            let text = s.text.clone();
            let group = SharedString::from(format!("sent-{index}"));
            let body: AnyElement = if editing {
                h_flex()
                    .gap_1()
                    .child(div().flex_1().child(Input::new(&self.sentence_input)))
                    .child(
                        Button::new(SharedString::from(format!("s-ok-{index}")))
                            .small()
                            .primary()
                            .label("保存")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_sentence(window, cx)),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("s-no-{index}")))
                            .small()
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
                            .text_base()
                            .line_height(rems(1.6))
                            .text_color(p.label)
                            .cursor_pointer()
                            .child(text.clone())
                            .when(s.edited, |d| d.italic())
                            .on_click(cx.listener(move |this, _, _, cx| this.play_from(start, cx))),
                    )
                    .when(can_edit, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("s-edit-{index}")))
                                .mt(px(4.))
                                .cursor_pointer()
                                .opacity(0.)
                                .group_hover(group.clone(), |st| st.opacity(1.))
                                .text_color(p.label3)
                                .hover(|st| st.text_color(p.accent))
                                .child(Icon::new(AppIcon::Pencil).xsmall())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_sentence_edit(index, text.clone(), window, cx)
                                })),
                        )
                    })
                    .into_any_element()
            };
            let speaker = s.speaker.clone();
            let scroll = self.scroll.clone();
            list = list.child(
                v_flex()
                    .when(s.turn_start && pos > 0, |d| d.mt_3())
                    .when(dimmed, |d| d.opacity(0.35))
                    .when(s.turn_start && !label.is_empty(), |d| {
                        d.child(
                            h_flex().pl(px(12. + 52. + 12.)).pt_1().child(
                                div()
                                    .id(SharedString::from(format!("turn-{index}")))
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color)
                                    .cursor_pointer()
                                    .hover(|st| st.underline())
                                    .child(label.clone())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_focus(speaker.clone(), cx)
                                    })),
                            ),
                        )
                    })
                    .child(
                        h_flex()
                            .relative()
                            .when(scroll_target == Some(index), |d| {
                                d.child(scroll_into_view(scroll))
                            })
                            .group(group)
                            .items_start()
                            .gap_3()
                            .px_3()
                            .py(px(4.))
                            .rounded(px(8.))
                            .when(is_active, |d| d.bg(p.accent_soft))
                            .when(!is_active, |d| d.hover(|st| st.bg(p.hover)))
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(52.))
                                    .pt(px(4.))
                                    .text_xs()
                                    .text_color(if is_active { p.accent } else { p.label3 })
                                    .child(util::clock(start)),
                            )
                            .child(div().flex_1().min_w_0().child(body)),
                    ),
            );
        }
        v_flex()
            .gap_3()
            .child(speakers)
            .child(div().text_xs().text_color(p.label3).child(if can_edit {
                "点说话人可以只看 TA 的话、一句句听；点句子从该处播放；悬停后点笔修改（清空即删除）。给两位说话人起同一个名字可以合并。"
            } else {
                "点说话人可以只看 TA 的话、一句句听；点句子从该处播放。"
            }))
            .child(list.mx(px(-12.)))
            .into_any_element()
    }

    pub(crate) fn render_summary(&mut self, rec: &Recording, cx: &mut Context<Self>) -> AnyElement {
        let p = style::pal(cx);
        let pipeline = model(cx).read(cx).pipeline.clone();
        let view_state = pipeline
            .as_ref()
            .map(|p| p.stage_view(&rec.job.summary))
            .unwrap_or(StageView::Idle);
        let Some(sf) = rec.summary.clone() else {
            let msg = match view_state {
                StageView::Idle => "还没有总结。语音识别完成后点上方的\"生成总结\"。",
                StageView::Queued { .. } | StageView::Running { .. } => "AI 总结进行中…",
                StageView::Done => "正在等待 iCloud 同步总结…",
                StageView::Interrupted { .. } => "AI 总结已中断，可以重跑。",
                StageView::Failed(_) => "AI 总结失败。",
            };
            return Self::placeholder(msg, &p);
        };
        let s = &sf.summary;
        let section = |title: &str| {
            div()
                .mt_4()
                .mb_1()
                .text_lg()
                .font_weight(FontWeight::BOLD)
                .text_color(p.label)
                .child(title.to_string())
        };
        let bullet = |text: String| {
            h_flex()
                .gap_3()
                .items_start()
                .text_base()
                .line_height(rems(1.6))
                .child(
                    div()
                        .flex_none()
                        .mt(px(10.))
                        .size(px(5.))
                        .rounded_full()
                        .bg(p.label3),
                )
                .child(div().flex_1().min_w_0().text_color(p.label).child(text))
        };
        // Section names follow the template the summary was written with.
        let template = sf.template();
        let labels = template.labels();
        let mut col = v_flex().gap_2();
        // The summary title usually equals the recording title shown above;
        // show it only when they differ (a manual title).
        if s.title.trim() != rec.meta.title.trim() && !s.title.trim().is_empty() {
            col = col.child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.label)
                    .child(s.title.clone()),
            );
        }
        for para in s.paragraphs() {
            col = col.child(
                div()
                    .text_base()
                    .line_height(rems(1.7))
                    .text_color(p.label)
                    .child(para.to_string()),
            );
        }
        if !s.attention.is_empty() {
            let mut box_ = v_flex()
                .gap_1()
                .mt_3()
                .px_4()
                .py_3()
                .rounded(px(12.))
                .bg(p.orange_soft)
                .child(
                    h_flex()
                        .gap_2()
                        .mb_1()
                        .child(Icon::new(AppIcon::Lightbulb).small().text_color(p.orange))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.orange)
                                .child(labels.attention),
                        ),
                );
            for a in &s.attention {
                box_ = box_.child(bullet(a.clone()));
            }
            col = col.child(box_);
        }
        if !s.conclusions.is_empty() {
            col = col.child(section(labels.conclusions));
            for c in &s.conclusions {
                col = col.child(bullet(c.clone()));
            }
        }
        if !s.action_items.is_empty() {
            col = col.child(section(labels.actions));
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
                        .gap_3()
                        .items_start()
                        .px_3()
                        .py_2()
                        .mx(px(-12.))
                        .rounded(px(10.))
                        .when(a.mine, |d| d.bg(p.accent_soft))
                        .child(
                            div()
                                .flex_none()
                                .mt(px(4.))
                                .size(px(16.))
                                .rounded(px(5.))
                                .border_2()
                                .border_color(if a.mine { p.accent } else { p.label3 }),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_start()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_base()
                                                .line_height(rems(1.5))
                                                .text_color(p.label)
                                                .child(a.task.clone()),
                                        )
                                        .when(a.mine, |d| {
                                            d.child(
                                                style::capsule("我的", gpui_kit::white(), p.accent)
                                                    .mt(px(3.)),
                                            )
                                        }),
                                )
                                .when(!meta.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_xs()
                                            .text_color(p.label2)
                                            .child(meta.join("  ·  ")),
                                    )
                                }),
                        ),
                );
            }
        }
        if !s.key_points.is_empty() {
            col = col.child(section(labels.key_points));
            for k in &s.key_points {
                col = col.child(bullet(k.clone()));
            }
        }
        col = col.child(
            h_flex()
                .mt_6()
                .gap_1()
                .text_xs()
                .text_color(p.label3)
                .child(Icon::new(AppIcon::Sparkles).xsmall())
                .child(if sf.model.trim().is_empty() {
                    format!("按「{}」模板生成", template.name())
                } else {
                    format!("由 {} 按「{}」模板生成", sf.model, template.name())
                }),
        );
        col.into_any_element()
    }
}

/// Changes the speakers of recording `id` on disk, unless its transcript was
/// redone since `run` (the edit would apply to different speakers).
fn write_speakers(
    cx: &mut App,
    id: &str,
    run: String,
    what: &'static str,
    f: impl FnOnce(&mut Speakers) + Send + 'static,
) {
    let id = id.to_string();
    lib_write(cx, what, move |lib| {
        lib.update_edits(&id, |e| {
            if e.transcript_run != run {
                return Err("转写已经更新，请重试".into());
            }
            let mut speakers = e.speakers();
            f(&mut speakers);
            e.set_speakers(speakers);
            Ok(())
        })
    });
}

/// An invisible overlay that scrolls the detail body so its parent (a
/// sentence row) is in view, about a third from the top, if it is not.
fn scroll_into_view(scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        move |row, window, _| {
            let viewport = scroll.bounds();
            let margin = px(24.);
            if row.top() >= viewport.top() + margin && row.bottom() <= viewport.bottom() - margin {
                return;
            }
            let offset = scroll.offset();
            let max = scroll.max_offset();
            let wanted = viewport.top() + viewport.size.height / 3.;
            let y = (offset.y - (row.top() - wanted)).clamp(-max.y, px(0.));
            scroll.set_offset(point(offset.x, y));
            window.refresh();
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}
