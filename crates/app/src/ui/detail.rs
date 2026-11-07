//! One recording: title, tags, player, processing stages, summary and
//! transcript tabs.

use std::cell::Cell;
use std::sync::Arc;

use an_pipeline::StageView;
use an_store::Recording;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::state::{NoticeKind, model};
use crate::ui::actions::{self, lib_write, notice};
use crate::ui::player::player;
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

    fn start_title_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let Some(rec) = self.rec(cx) else { return };
        let has_results = rec.transcript.is_some() || rec.summary.is_some();
        let id = self.id.clone();
        let go = move |cx: &mut App| {
            let Some(p) = model(cx).read(cx).pipeline.clone() else {
                return;
            };
            if let Err(e) = p.run_transcription(&id) {
                notice(cx, NoticeKind::Error, e);
            }
        };
        if has_results {
            window.open_alert_dialog(cx, move |a, _, _| {
                let go = go.clone();
                a.title("重跑语音识别？")
                    .description(
                        "会删除现有的转写校对（说话人名字、\"我\"的标记、逐句修改）和 AI 总结。",
                    )
                    .confirm()
                    .ok_text("重跑")
                    .cancel_text("取消")
                    .on_ok(move |_, _, cx| {
                        go(cx);
                        true
                    })
            });
        } else {
            go(cx);
        }
    }

    pub(crate) fn open_summary_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(cx) else { return };
        let ctx_input = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).rows(5);
            s = s.placeholder(
                "例如：产品周会，讨论鲲穹项目的 Q4 预算。参与者：老张（产品）、小李（研发）",
            );
            s
        });
        ctx_input.update(cx, |s, cx| {
            s.set_value(rec.meta.summary_context.clone(), window, cx)
        });
        let id = self.id.clone();
        let submit = {
            let ctx_input = ctx_input.clone();
            let id = id.clone();
            move |window: &mut Window, cx: &mut App| -> bool {
                let text = ctx_input.read(cx).value().to_string();
                let Some(p) = model(cx).read(cx).pipeline.clone() else {
                    return true;
                };
                match p.run_summary(&id, &text) {
                    Ok(()) => true,
                    Err(e) => {
                        window.push_notification(
                            gpui_kit::component::notification::Notification::error(e),
                            cx,
                        );
                        false
                    }
                }
            }
        };
        let sub = {
            let submit = submit.clone();
            cx.subscribe_in(
                &ctx_input,
                window,
                move |_, _, ev: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter {
                        secondary: true, ..
                    } = ev
                        && submit(window, cx)
                    {
                        window.close_dialog(cx);
                    }
                },
            )
        };
        self._subs.push(sub);
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                ctx_input.update(cx, |s, cx| s.focus(window, cx));
            }
            let len = ctx_input.read(cx).value().chars().count();
            let submit = submit.clone();
            dialog
                .title("这个录音是什么内容？")
                .width(px(520.))
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child("可选。说明场合、参与者、项目和术语，帮助 AI 理解语境、纠正人名。不会被当作录音内容复述。"),
                        )
                        .child(Textarea::new(&ctx_input).h(px(130.)))
                        .child(
                            h_flex()
                                .text_xs()
                                .text_color(if len > 1000 { cx.theme().danger } else { cx.theme().muted_foreground })
                                .child(format!("{len} / 1000"))
                                .child(div().flex_1())
                                .child("⌘↩ 开始总结"),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|b| b.label("取消")))
                        .child(DialogAction::new().child(Button::new("go").primary().label("开始总结"))),
                )
                .on_ok(move |_, window, cx| submit(window, cx))
        });
    }

    pub(crate) fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rec) = self.rec(cx) else { return };
        let active = rec.job.transcription.state.is_active() || rec.job.summary.state.is_active();
        let desc = if active {
            "录音文件、转写、总结和校对都会被删除，所有 Mac 上都会消失。这条录音有正在进行的任务，删除后该任务会被放弃。"
        } else {
            "录音文件、转写、总结和校对都会被删除，所有 Mac 上都会消失。"
        };
        let id = self.id.clone();
        let title = rec.meta.title.clone();
        window.open_alert_dialog(cx, move |a, _, _| {
            let id = id.clone();
            a.title(format!("删除\"{title}\"？"))
                .description(desc)
                .confirm()
                .ok_text("删除")
                .ok_variant(gpui_kit::component::button::ButtonVariant::Danger)
                .cancel_text("取消")
                .on_ok(move |_, _, cx| {
                    player(cx).update(cx, |p, cx| p.forget(&id, cx));
                    let id = id.clone();
                    lib_write(cx, "删除", move |lib| lib.delete(&id));
                    true
                })
        });
    }

    // ----- rendering -----

    fn render_header(&mut self, rec: &Recording, cx: &mut Context<Self>) -> AnyElement {
        let th = cx.theme().clone();
        let title: AnyElement = if self.editing_title {
            div()
                .flex_1()
                .child(Input::new(&self.title_input))
                .into_any_element()
        } else {
            div()
                .id("title")
                .flex_1()
                .min_w_0()
                .text_xl()
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_text()
                .child(rec.meta.title.clone())
                .on_click(cx.listener(|this, _, window, cx| this.start_title_edit(window, cx)))
                .into_any_element()
        };
        let rec_arc = self.rec(cx);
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
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(title)
                    .child(
                        Button::new("export")
                            .small()
                            .ghost()
                            .icon(IconName::FileText)
                            .tooltip("导出 Markdown")
                            .on_click(move |_, _, cx| {
                                if let Some(r) = rec_arc.clone() {
                                    actions::export_markdown(r, cx);
                                }
                            }),
                    )
                    .child({
                        let dir = rec.dir.clone();
                        Button::new("reveal")
                            .small()
                            .ghost()
                            .icon(IconName::FolderOpen)
                            .tooltip("在 Finder 中显示")
                            .on_click(move |_, _, cx| cx.reveal_path(&dir))
                    })
                    .child(
                        Button::new("delete")
                            .small()
                            .ghost()
                            .icon(IconName::Delete)
                            .tooltip("删除录音")
                            .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(th.muted_foreground)
                    .child(facts.join("  ·  ")),
            )
            .children(rec.corrupt.iter().map(|c| {
                div().text_xs().text_color(th.danger).child(format!(
                    "数据损坏：{}（{}）",
                    c.path.display(),
                    c.error
                ))
            }))
            .into_any_element()
    }

    fn render_tags(&mut self, rec: &Recording, cx: &mut Context<Self>) -> AnyElement {
        let th = cx.theme().clone();
        let mut row = h_flex().flex_wrap().gap_1().items_center();
        for t in &rec.meta.tags {
            let tag = t.clone();
            row = row.child(
                h_flex()
                    .gap_1()
                    .pl_2()
                    .pr_1()
                    .py(px(1.))
                    .rounded(px(10.))
                    .bg(th.secondary)
                    .text_xs()
                    .child(t.clone())
                    .child(
                        div()
                            .id(SharedString::from(format!("rm-{t}")))
                            .cursor_pointer()
                            .text_color(th.muted_foreground)
                            .child(Icon::new(IconName::Close).xsmall())
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.remove_tag(tag.clone(), cx)),
                            ),
                    ),
            );
        }
        row = row.child(
            div()
                .w(px(180.))
                .child(Input::new(&self.tag_input).xsmall()),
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
            .gap_1()
            .child(row)
            .when(!sugg.is_empty() && !q.is_empty(), |d| {
                d.child(
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .children(sugg.into_iter().map(|t| {
                            let tag = t.clone();
                            div()
                                .id(SharedString::from(format!("sg-{t}")))
                                .px_2()
                                .rounded(px(10.))
                                .border_1()
                                .border_color(th.border)
                                .text_xs()
                                .text_color(th.muted_foreground)
                                .cursor_pointer()
                                .hover(|s| s.bg(th.list_hover))
                                .child(format!("+ {t}"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.add_tag(&tag, window, cx)
                                }))
                        })),
                )
            })
            .into_any_element()
    }

    fn render_player(&mut self, rec: &Recording, cx: &mut Context<Self>) -> AnyElement {
        let th = cx.theme().clone();
        let p = player(cx).read(cx);
        let playing = p.is_playing(&self.id);
        let loading = p.loading.as_deref() == Some(self.id.as_str());
        let err = p
            .error
            .as_ref()
            .filter(|(i, _)| *i == self.id)
            .map(|(_, e)| e.clone());
        let pos = p.position_ms(&self.id).unwrap_or(0);
        let dur = p
            .duration_ms(&self.id)
            .filter(|d| *d > 0)
            .unwrap_or(rec.meta.duration_ms);
        let id = self.id.clone();
        let audio = rec.audio.clone();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("play")
                            .small()
                            .icon(if playing {
                                IconName::Pause
                            } else {
                                IconName::Play
                            })
                            .loading(loading)
                            .tooltip(if loading {
                                "正在从 iCloud 下载…"
                            } else if playing {
                                "暂停"
                            } else {
                                "播放"
                            })
                            .on_click(move |_, _, cx| {
                                let audio = audio.clone();
                                player(cx).update(cx, |p, cx| p.toggle(&id, audio, cx));
                            }),
                    )
                    .child(div().flex_1().child(Slider::new(&self.seek).horizontal()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(th.muted_foreground)
                            .child(format!("{} / {}", util::clock(pos), util::clock(dur))),
                    ),
            )
            .when(loading, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(th.muted_foreground)
                        .child("下载中…"),
                )
            })
            .children(err.map(|e| div().text_xs().text_color(th.danger).child(e)))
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
        let th = cx.theme().clone();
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
        let btn_id = SharedString::from(format!("stage-{name}"));
        let btn = Button::new(btn_id)
            .xsmall()
            .label(label)
            .disabled(!enabled || !show_btn)
            .when(
                matches!(view, StageView::Idle | StageView::Failed(_)),
                |b| b.primary(),
            )
            .on_click(cx.listener(move |this, _, window, cx| match kind {
                an_pipeline::StageKind::Transcription => this.run_transcription(window, cx),
                an_pipeline::StageKind::Summary => this.open_summary_dialog(window, cx),
            }));
        v_flex()
            .gap(px(2.))
            .child(
                h_flex()
                    .gap_2()
                    .child(util::dot(util::tone_of(&view), cx))
                    .child(div().text_sm().w(px(64.)).child(name))
                    .child(
                        div()
                            .text_sm()
                            .text_color(th.muted_foreground)
                            .flex_1()
                            .child(status),
                    )
                    .when(
                        matches!(
                            view,
                            StageView::Running { here: true, .. }
                                | StageView::Queued { here: true, .. }
                        ),
                        |d| d.child(gpui_kit::component::spinner::Spinner::new().xsmall()),
                    )
                    .child(btn),
            )
            .children(err.map(|e| div().pl(px(80.)).text_xs().text_color(th.danger).child(e)))
            .children(reason.map(|r| {
                div()
                    .pl(px(80.))
                    .text_xs()
                    .text_color(th.muted_foreground)
                    .child(r)
            }))
            .into_any_element()
    }
}

impl Render for DetailView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = cx.theme().clone();
        let Some(rec) = self.rec(cx) else {
            return div()
                .size_full()
                .p_6()
                .text_color(th.muted_foreground)
                .child("这条录音已被删除")
                .into_any_element();
        };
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
        let content: AnyElement = match self.tab {
            DetailTab::Summary => self.render_summary(&rec, cx).into_any_element(),
            DetailTab::Transcript => self.render_transcript(&rec, cx).into_any_element(),
        };
        v_flex()
            .size_full()
            .child(
                v_flex()
                    .gap_3()
                    .px_6()
                    .pt_5()
                    .pb_3()
                    .border_b_1()
                    .border_color(th.border)
                    .child(header)
                    .child(tags)
                    .child(player_bar)
                    .child(v_flex().gap_1().child(asr).child(sum)),
            )
            .child(
                h_flex().px_6().pt_2().child(
                    TabBar::new("detail-tabs")
                        .underline()
                        .small()
                        .selected_index(tab_ix)
                        .children(["总结", "转写"])
                        .on_click(cx.listener(|this, ix: &usize, _, cx| {
                            this.set_tab(
                                if *ix == 0 {
                                    DetailTab::Summary
                                } else {
                                    DetailTab::Transcript
                                },
                                cx,
                            )
                        })),
                ),
            )
            .child(
                div()
                    .id("detail-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px_6()
                    .py_4()
                    .child(content),
            )
            .into_any_element()
    }
}
