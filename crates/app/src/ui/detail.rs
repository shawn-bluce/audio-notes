//! One recording: title, tags, player, processing stages, summary and
//! transcript tabs.

use std::sync::Arc;

use an_pipeline::StageView;
use an_store::Recording;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::state::{NoticeKind, model};
use crate::ui::actions::{self, lib_write, notice};
use crate::ui::icons::AppIcon;
use crate::ui::ops;
use crate::ui::player::player;
use crate::ui::style;
use crate::ui::util;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DetailTab {
    Summary,
    Transcript,
}

pub struct DetailView {
    pub id: String,
    pub tab: DetailTab,
    tab_chosen: bool,
    editing_title: bool,
    title_input: Entity<InputState>,
    tag_input: Entity<InputState>,
    tag_query: String,
    seek: Entity<SliderState>,
    seeking: bool,
    pub(crate) editing_sentence: Option<usize>,
    pub(crate) sentence_input: Entity<InputState>,
    pub(crate) editing_speaker: Option<String>,
    /// Transcript run the open edit belongs to.
    pub(crate) editing_run: String,
    pub(crate) speaker_input: Entity<InputState>,
    /// Speaker whose sentences are highlighted and stepped through
    /// (resolved id, as in `Sentence::speaker`).
    pub(crate) focus_speaker: Option<String>,
    /// While focusing a speaker, play only their sentences.
    pub(crate) focus_only: bool,
    /// Sentence (utterance index) to scroll into view on the next render.
    pub(crate) scroll_to_sentence: Option<usize>,
    pub(crate) scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}

impl DetailView {
    pub fn new(id: String, window: &mut Window, cx: &mut Context<Self>) -> DetailView {
        let title_input = cx.new(|cx| InputState::new(window, cx));
        let tag_input = cx.new(|cx| InputState::new(window, cx).placeholder("添加标签，回车确认"));
        let sentence_input = cx.new(|cx| InputState::new(window, cx));
        let speaker_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("名字（留空恢复默认）"));
        let seek = cx.new(|_| SliderState::new().min(0.).max(1000.).step(1.));
        let subs = vec![
            cx.subscribe_in(
                &title_input,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => this.save_title(window, cx),
                    InputEvent::Blur if this.editing_title => this.save_title(window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &tag_input,
                window,
                |this, state, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => {
                        let v = state.read(cx).value().to_string();
                        this.add_tag(&v, window, cx);
                    }
                    InputEvent::Change => {
                        this.tag_query = state.read(cx).value().to_string();
                        cx.notify();
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &sentence_input,
                window,
                |this, _, ev: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = ev {
                        this.save_sentence(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &speaker_input,
                window,
                |this, _, ev: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = ev {
                        this.save_speaker_name(window, cx);
                    }
                },
            ),
            cx.subscribe_in(&seek, window, |this, _, ev: &SliderEvent, _, cx| match ev {
                SliderEvent::Change(_) => this.seeking = true,
                SliderEvent::Release(v) => {
                    this.seeking = false;
                    this.seek_to_permille(v.start(), cx);
                }
            }),
            cx.observe_in(&player(cx), window, |this, p, window, cx| {
                if this.seeking {
                    return;
                }
                let p = p.read(cx);
                if let (Some(pos), Some(dur)) = (p.position_ms(&this.id), p.duration_ms(&this.id))
                    && dur > 0
                {
                    let v = (pos as f32 / dur as f32 * 1000.).clamp(0., 1000.);
                    this.seek.update(cx, |s, cx| s.set_value(v, window, cx));
                }
                this.follow_focus(cx);
                cx.notify();
            }),
            cx.observe(&model(cx), |_, _, cx| cx.notify()),
        ];
        DetailView {
            id,
            tab: DetailTab::Summary,
            tab_chosen: false,
            editing_title: false,
            title_input,
            tag_input,
            tag_query: String::new(),
            seek,
            seeking: false,
            editing_sentence: None,
            sentence_input,
            editing_speaker: None,
            editing_run: String::new(),
            speaker_input,
            focus_speaker: None,
            focus_only: false,
            scroll_to_sentence: None,
            scroll: ScrollHandle::new(),
            _subs: subs,
        }
    }

    pub fn set_tab(&mut self, tab: DetailTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.tab_chosen = true;
        cx.notify();
    }

    pub fn rec(&self, cx: &App) -> Option<Arc<Recording>> {
        model(cx).read(cx).get(&self.id)
    }

    // ----- title & tags -----

    /// Debug scripting: rename as if typed into the title field.
    pub(crate) fn debug_rename(
        &mut self,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_title_edit(window, cx);
        self.title_input
            .update(cx, |s, cx| s.set_value(title.to_string(), window, cx));
        self.save_title(window, cx);
    }

    pub(crate) fn start_title_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(cx) else { return };
        self.editing_title = true;
        self.title_input.update(cx, |s, cx| {
            s.set_value(rec.meta.title.clone(), window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        cx.notify();
    }

    fn save_title(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.editing_title = false;
        cx.notify();
        let raw = self.title_input.read(cx).value().to_string();
        let Some(rec) = self.rec(cx) else { return };
        if raw.trim() == rec.meta.title {
            return;
        }
        match an_core::validate::title(&raw) {
            Ok(t) => {
                let id = self.id.clone();
                lib_write(cx, "改标题", move |lib| {
                    lib.update_meta(&id, |m| {
                        m.title = t;
                        m.title_manual = true;
                        Ok(())
                    })
                });
            }
            Err(e) => notice(cx, NoticeKind::Error, format!("标题未保存：{e}")),
        }
    }

    pub(crate) fn add_tag(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        if raw.trim().is_empty() {
            return;
        }
        let Some(rec) = self.rec(cx) else { return };
        // Validate now for immediate feedback; apply inside the locked
        // read-modify-write so quick successive edits don't overwrite each other.
        match an_core::tags::add_tag(&rec.meta.tags, raw) {
            Ok(_) => {
                let id = self.id.clone();
                let raw = raw.to_string();
                lib_write(cx, "添加标签", move |lib| {
                    lib.update_meta(&id, |m| {
                        m.tags =
                            an_core::tags::add_tag(&m.tags, &raw).map_err(|e| e.to_string())?;
                        Ok(())
                    })
                });
                self.tag_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.tag_query.clear();
            }
            Err(e) => notice(cx, NoticeKind::Error, format!("标签未添加：{e}")),
        }
        cx.notify();
    }

    fn remove_tag(&mut self, tag: String, cx: &mut Context<Self>) {
        let id = self.id.clone();
        lib_write(cx, "删除标签", move |lib| {
            lib.update_meta(&id, |m| {
                m.tags = an_core::tags::remove_tag(&m.tags, &tag);
                Ok(())
            })
        });
    }

    // ----- player -----

    fn seek_to_permille(&mut self, v: f32, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(cx) else { return };
        let p = player(cx);
        let dur = p
            .read(cx)
            .duration_ms(&self.id)
            .unwrap_or(rec.meta.duration_ms);
        let ms = (v.clamp(0., 1000.) / 1000. * dur as f32) as u64;
        if p.read(cx).is_current(&self.id) {
            p.update(cx, |p, cx| p.seek(&self.id, ms, cx));
        } else {
            let audio = rec.audio.clone();
            p.update(cx, |p, cx| p.play_at(&self.id, audio, ms, cx));
        }
    }

    pub(crate) fn play_from(&mut self, ms: u64, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(cx) else { return };
        let audio = rec.audio.clone();
        let id = self.id.clone();
        player(cx).update(cx, |p, cx| p.play_at(&id, audio, ms, cx));
    }

    // ----- stages -----

    pub(crate) fn run_transcription(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ops::run_transcription(&self.id, window, cx);
    }

    pub(crate) fn open_summary_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ops::open_summary_dialog(&self.id, window, cx);
    }

    pub(crate) fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ops::confirm_delete(&self.id, window, cx);
    }

    // ----- rendering -----

    fn render_toolbar(&mut self, rec: &Recording, cx: &mut Context<Self>) -> AnyElement {
        let rec_arc = self.rec(cx);
        let dir = rec.dir.clone();
        h_flex()
            .h(px(style::TOOLBAR_H))
            .flex_none()
            .px_3()
            .gap_1()
            .child(style::drag_area("detail-drag"))
            .child(
                Button::new("export")
                    .ghost()
                    .icon(Icon::new(AppIcon::Share))
                    .tooltip("导出 Markdown")
                    .on_click(move |_, _, cx| {
                        if let Some(r) = rec_arc.clone() {
                            actions::export_markdown(r, cx);
                        }
                    }),
            )
            .child(
                Button::new("reveal")
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .tooltip("在 Finder 中显示")
                    .on_click(move |_, _, cx| cx.reveal_path(&dir)),
            )
            .child(
                Button::new("delete")
                    .ghost()
                    .icon(Icon::new(AppIcon::Trash))
                    .tooltip("删除录音")
                    .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
            )
            .into_any_element()
    }

    fn render_header(&mut self, rec: &Recording, cx: &mut Context<Self>) -> AnyElement {
        let p = style::pal(cx);
        let title: AnyElement = if self.editing_title {
            div()
                .w_full()
                .child(Input::new(&self.title_input).large())
                .into_any_element()
        } else {
            div()
                .id("title")
                .w_full()
                .text_2xl()
                .font_weight(FontWeight::BOLD)
                .line_height(rems(1.3))
                .text_color(p.label)
                .cursor_text()
                .child(rec.meta.title.clone())
                .on_click(cx.listener(|this, _, window, cx| this.start_title_edit(window, cx)))
                .into_any_element()
        };
        let mut facts = vec![
            util::when(rec),
            util::clock(rec.meta.duration_ms),
            rec.meta.source.label().to_string(),
        ];
        if rec.meta.recovered {
            facts.push("已恢复".into());
        }
        v_flex()
            .gap_1()
            .child(title)
            .child(
                div()
                    .text_sm()
                    .text_color(p.label2)
                    .child(facts.join("  ·  ")),
            )
            .children(rec.corrupt.iter().map(|c| {
                div().text_xs().text_color(p.red).child(format!(
                    "数据损坏：{}（{}）",
                    c.path.display(),
                    c.error
                ))
            }))
            .into_any_element()
    }

    fn render_tags(&mut self, rec: &Recording, cx: &mut Context<Self>) -> AnyElement {
        let p = style::pal(cx);
        let mut row = h_flex().flex_wrap().gap(px(6.)).items_center();
        for t in &rec.meta.tags {
            let tag = t.clone();
            row = row.child(
                h_flex()
                    .gap_1()
                    .pl(px(9.))
                    .pr(px(5.))
                    .py(px(2.))
                    .rounded_full()
                    .bg(p.accent_soft)
                    .text_xs()
                    .text_color(p.accent)
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("#{t}"))
                    .child(
                        div()
                            .id(SharedString::from(format!("rm-{t}")))
                            .cursor_pointer()
                            .rounded_full()
                            .opacity(0.7)
                            .hover(|s| s.opacity(1.))
                            .child(Icon::new(IconName::Close).xsmall())
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.remove_tag(tag.clone(), cx)),
                            ),
                    ),
            );
        }
        row = row.child(
            h_flex()
                .w(px(150.))
                .h(px(22.))
                .pl(px(8.))
                .rounded_full()
                .border_1()
                .border_color(p.separator)
                .child(Icon::new(AppIcon::Tag).xsmall().text_color(p.label3))
                .child(Input::new(&self.tag_input).xsmall().appearance(false)),
        );
        // Suggestions from existing tags.
        let q = self.tag_query.trim().to_lowercase();
        let all = an_core::tags::tag_counts(
            model(cx)
                .read(cx)
                .recordings
                .iter()
                .map(|r| r.meta.tags.as_slice()),
        );
        let sugg: Vec<String> = all
            .into_iter()
            .map(|(t, _)| t)
            .filter(|t| !an_core::tags::has_tag(&rec.meta.tags, t))
            .filter(|t| q.is_empty() || t.to_lowercase().contains(&q))
            .take(8)
            .collect();
        v_flex()
            .gap(px(6.))
            .child(row)
            .when(!sugg.is_empty() && !q.is_empty(), |d| {
                d.child(
                    h_flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(sugg.into_iter().map(|t| {
                            let tag = t.clone();
                            div()
                                .id(SharedString::from(format!("sg-{t}")))
                                .px(px(9.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(p.fill)
                                .text_xs()
                                .text_color(p.label2)
                                .cursor_pointer()
                                .hover(|s| s.bg(p.fill_strong).text_color(p.label))
                                .child(format!("+ {t}"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.add_tag(&tag, window, cx)
                                }))
                        })),
                )
            })
            .into_any_element()
    }

    /// Bottom player bar.
    fn render_player(&mut self, rec: &Recording, cx: &mut Context<Self>) -> AnyElement {
        let p = style::pal(cx);
        let pl = player(cx).read(cx);
        let playing = pl.is_playing(&self.id);
        let loading = pl.loading.as_deref() == Some(self.id.as_str());
        let err = pl
            .error
            .as_ref()
            .filter(|(i, _)| *i == self.id)
            .map(|(_, e)| e.clone());
        let pos = pl.position_ms(&self.id).unwrap_or(0);
        let dur = pl
            .duration_ms(&self.id)
            .filter(|d| *d > 0)
            .unwrap_or(rec.meta.duration_ms);
        let id = self.id.clone();
        let audio = rec.audio.clone();
        let icon: AnyElement = if loading {
            gpui_kit::component::spinner::Spinner::new()
                .small()
                .color(gpui_kit::white())
                .into_any_element()
        } else {
            Icon::new(if playing {
                IconName::Pause
            } else {
                IconName::Play
            })
            .small()
            .text_color(gpui_kit::white())
            .into_any_element()
        };
        let play = div()
            .id("play")
            .flex_none()
            .size(px(32.))
            .rounded_full()
            .bg(p.accent)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
            .tooltip(move |window, cx| {
                let t = if loading {
                    "正在从 iCloud 下载…"
                } else if playing {
                    "暂停"
                } else {
                    "播放"
                };
                gpui_kit::component::tooltip::Tooltip::new(t).build(window, cx)
            })
            .child(icon)
            .on_click(move |_, _, cx| {
                let audio = audio.clone();
                player(cx).update(cx, |p, cx| p.toggle(&id, audio, cx));
            });
        let time = |t: String| {
            div()
                .flex_none()
                .min_w(px(44.))
                .text_xs()
                .text_color(p.label2)
                .child(t)
        };
        let focus_bar = self.render_focus_bar(rec, cx);
        let marks = self.render_focus_marks(rec, dur, cx);
        v_flex()
            .flex_none()
            .border_t_1()
            .border_color(p.separator)
            .bg(p.content)
            .children(err.map(|e| div().px_5().pt_2().text_xs().text_color(p.red).child(e)))
            .children(focus_bar)
            .child(
                h_flex()
                    .h(px(60.))
                    .px_5()
                    .gap_3()
                    .child(play)
                    .child(time(util::clock(pos)))
                    .child(
                        v_flex()
                            .flex_1()
                            .gap(px(6.))
                            .child(Slider::new(&self.seek).horizontal())
                            .children(marks),
                    )
                    .child(time(util::clock(dur)).text_right())
                    .when(loading, |d| {
                        d.child(div().text_xs().text_color(p.label2).child("下载中…"))
                    }),
            )
            .into_any_element()
    }

    fn render_stage(
        &mut self,
        name: &'static str,
        view: StageView,
        check: Result<(), String>,
        kind: an_pipeline::StageKind,
        rec: &Recording,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = style::pal(cx);
        let mut status = view.label();
        let waiting_sync = matches!(view, StageView::Done)
            && match kind {
                an_pipeline::StageKind::Transcription => rec.transcript.is_none(),
                an_pipeline::StageKind::Summary => rec.summary.is_none(),
            };
        if waiting_sync {
            status = "成功（等待 iCloud 同步结果…）".into();
        }
        let (label, show_btn) = match &view {
            StageView::Idle => (
                if kind == an_pipeline::StageKind::Summary {
                    "生成总结"
                } else {
                    "开始识别"
                },
                true,
            ),
            StageView::Queued { .. } | StageView::Running { .. } => ("进行中…", false),
            StageView::Interrupted { .. } => ("重跑", true),
            StageView::Done => (
                if kind == an_pipeline::StageKind::Summary {
                    "重新总结"
                } else {
                    "重跑"
                },
                true,
            ),
            StageView::Failed(_) => ("重试", true),
        };
        let enabled = check.is_ok();
        let reason = match (&view, &check) {
            (StageView::Queued { .. } | StageView::Running { .. }, _) => None,
            (_, Err(e)) => Some(e.clone()),
            _ => None,
        };
        let err = match &view {
            StageView::Failed(e) => Some(e.clone()),
            _ => None,
        };
        let tone = util::tone_of(&view);
        let running_here = matches!(
            view,
            StageView::Running { here: true, .. } | StageView::Queued { here: true, .. }
        );
        let badge: AnyElement = if running_here {
            gpui_kit::component::spinner::Spinner::new()
                .xsmall()
                .color(p.accent)
                .into_any_element()
        } else {
            match tone {
                util::Tone::Ok => Icon::new(IconName::CircleCheck)
                    .xsmall()
                    .text_color(p.green)
                    .into_any_element(),
                util::Tone::Bad => Icon::new(IconName::CircleAlert)
                    .xsmall()
                    .text_color(p.red)
                    .into_any_element(),
                util::Tone::Warn | util::Tone::Active => Icon::new(IconName::TriangleAlert)
                    .xsmall()
                    .text_color(if tone == util::Tone::Warn {
                        p.orange
                    } else {
                        p.accent
                    })
                    .into_any_element(),
                util::Tone::Muted => div()
                    .size(px(10.))
                    .m(px(1.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.label3)
                    .into_any_element(),
            }
        };
        let btn_id = SharedString::from(format!("stage-{name}"));
        let primary = matches!(view, StageView::Idle | StageView::Failed(_));
        let btn = Button::new(btn_id)
            .small()
            .label(label)
            .disabled(!enabled || !show_btn)
            .when(primary, |b| b.primary())
            .on_click(cx.listener(move |this, _, window, cx| match kind {
                an_pipeline::StageKind::Transcription => this.run_transcription(window, cx),
                an_pipeline::StageKind::Summary => this.open_summary_dialog(window, cx),
            }));
        let icon = match kind {
            an_pipeline::StageKind::Transcription => AppIcon::Waveform,
            an_pipeline::StageKind::Summary => AppIcon::Sparkles,
        };
        let note: Option<(String, Hsla)> = err
            .map(|e| (e, p.red))
            .or_else(|| reason.map(|r| (r, p.label2)));
        h_flex()
            .min_h(px(48.))
            .px_3()
            .py_2()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .size(px(28.))
                    .rounded(px(7.))
                    .bg(p.fill)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(icon).small().text_color(p.label2)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.label)
                                    .child(name),
                            )
                            .child(badge)
                            .child(div().text_sm().text_color(p.label2).child(status)),
                    )
                    .children(note.map(|(t, c)| div().text_xs().text_color(c).child(t))),
            )
            .child(btn)
            .into_any_element()
    }
}

impl Render for DetailView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = style::pal(cx);
        let Some(rec) = self.rec(cx) else {
            return v_flex()
                .size_full()
                .child(
                    h_flex()
                        .h(px(style::TOOLBAR_H))
                        .child(style::drag_area("gone-drag")),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(p.label2)
                        .child("这条录音已被删除"),
                )
                .into_any_element();
        };
        self.check_focus(&rec);
        if !self.tab_chosen {
            self.tab = if rec.summary.is_none() && rec.transcript.is_some() {
                DetailTab::Transcript
            } else {
                DetailTab::Summary
            };
        }
        let m = model(cx).read(cx);
        let pipeline = m.pipeline.clone();
        let (asr_view, sum_view, asr_check, sum_check) = match &pipeline {
            Some(p) => (
                p.stage_view(&rec.job.transcription),
                p.stage_view(&rec.job.summary),
                p.check_transcription(&rec),
                p.check_summary(&rec),
            ),
            None => (
                StageView::Idle,
                StageView::Idle,
                Err("资料库未就绪".into()),
                Err("资料库未就绪".into()),
            ),
        };
        let toolbar = self.render_toolbar(&rec, cx);
        let header = self.render_header(&rec, cx);
        let tags = self.render_tags(&rec, cx);
        let player_bar = self.render_player(&rec, cx);
        let asr = self.render_stage(
            "语音识别",
            asr_view,
            asr_check,
            an_pipeline::StageKind::Transcription,
            &rec,
            cx,
        );
        let sum = self.render_stage(
            "AI 总结",
            sum_view,
            sum_check,
            an_pipeline::StageKind::Summary,
            &rec,
            cx,
        );
        let tab_ix = match self.tab {
            DetailTab::Summary => 0,
            DetailTab::Transcript => 1,
        };
        let copy: Option<(String, &'static str)> = match self.tab {
            DetailTab::Summary => actions::summary_text(&rec).map(|t| (t, "总结")),
            DetailTab::Transcript => {
                Self::transcript_view(&rec).map(|v| (v.full_text(), "转写全文"))
            }
        };
        let content: AnyElement = match self.tab {
            DetailTab::Summary => self.render_summary(&rec, cx).into_any_element(),
            DetailTab::Transcript => self.render_transcript(&rec, cx).into_any_element(),
        };
        let view = cx.entity().downgrade();
        let tabs = h_flex()
            .mt_2()
            .gap_2()
            .child(style::segmented(
                "detail-tabs",
                &["总结", "转写"],
                tab_ix,
                &p,
                move |ix, _, cx| {
                    let tab = if ix == 0 {
                        DetailTab::Summary
                    } else {
                        DetailTab::Transcript
                    };
                    view.update(cx, |this, cx| this.set_tab(tab, cx)).ok();
                },
            ))
            .child(div().flex_1())
            .children(copy.map(|(text, what)| {
                Button::new("copy-all")
                    .small()
                    .ghost()
                    .icon(IconName::Copy)
                    .label("复制全文")
                    .on_click(move |_, _, cx| actions::copy_text(cx, text.clone(), what))
            }));
        v_flex()
            .size_full()
            .child(toolbar)
            .child(
                div()
                    .id("detail-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(820.))
                            .mx_auto()
                            .px_10()
                            .pt_1()
                            .pb_10()
                            .gap_4()
                            .child(header)
                            .child(tags)
                            .child(style::card(&p, vec![asr, sum]))
                            .child(tabs)
                            .child(content),
                    ),
            )
            .child(player_bar)
            .into_any_element()
    }
}
