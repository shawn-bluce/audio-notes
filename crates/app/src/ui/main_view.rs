//! The main window: recordings list (or search results) on the left; the
//! selected recording, hotwords or settings on the right.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use an_core::search::{Hit, MatchField, SearchDoc};
use an_store::Recording;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::state::{AppModel, LibState, NoticeKind, model};
use crate::ui::detail::{DetailTab, DetailView};
use crate::ui::hotwords::HotwordsView;
use crate::ui::settings::SettingsView;
use crate::ui::util::{self, Tone};
use crate::{FocusSearch, SaveHotwords};

const ROW_H: f32 = 60.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Recordings,
    Hotwords,
    Settings,
}

pub struct MainView {
    focus: FocusHandle,
    search: Entity<InputState>,
    query: String,
    search_seq: u64,
    /// Model generation the current results were computed from.
    search_gen: u64,
    results: Option<Result<Vec<Hit>, String>>,
    _search_task: Option<Task<()>>,
    tag_filter: Option<String>,
    show_all_tags: bool,
    selected: Option<String>,
    pub page: Page,
    detail: Option<Entity<DetailView>>,
    hotwords: Entity<HotwordsView>,
    settings: Entity<SettingsView>,
    list_scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl MainView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> MainView {
        let focus = cx.focus_handle();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索标题、总结、转写  ⌘K"));
        let hotwords = cx.new(|cx| HotwordsView::new(window, cx));
        let settings = cx.new(|cx| SettingsView::new(window, cx));
        let m = model(cx);
        let mut subs = vec![
            cx.subscribe_in(
                &search,
                window,
                |this, state, ev: &InputEvent, _window, cx| {
                    if let InputEvent::Change = ev {
                        let q = state.read(cx).value().to_string();
                        this.schedule_search(q, cx);
                    }
                },
            ),
            cx.observe_in(&m, window, |this, m, window, cx| {
                this.drain_notices(&m, window, cx);
                this.on_model_changed(cx);
                cx.notify();
            }),
            cx.observe(&crate::ui::player::player(cx), |_, _, cx| cx.notify()),
        ];
        subs.push(cx.subscribe_in(
            &m,
            window,
            |_, _, _ev: &crate::state::ModelEvent, window, _| {
                window.activate_window();
            },
        ));
        let mut this = MainView {
            focus,
            search,
            query: String::new(),
            search_seq: 0,
            search_gen: 0,
            results: None,
            _search_task: None,
            tag_filter: None,
            show_all_tags: false,
            selected: None,
            page: Page::Recordings,
            detail: None,
            hotwords,
            settings,
            list_scroll: UniformListScrollHandle::new(),
            _subs: subs,
        };
        this.drain_notices(&m, window, cx);
        this.focus.focus(window, cx);
        this
    }

    fn drain_notices(&mut self, m: &Entity<AppModel>, window: &mut Window, cx: &mut Context<Self>) {
        let notices = m.update(cx, |m, _| std::mem::take(&mut m.notices));
        for n in notices {
            let t = match n.kind {
                NoticeKind::Info => NotificationType::Info,
                NoticeKind::Success => NotificationType::Success,
                NoticeKind::Error => NotificationType::Error,
            };
            let mut note = Notification::from((t, n.text));
            if n.kind == NoticeKind::Error {
                note = note.autohide(false);
            }
            window.push_notification(note, cx);
        }
    }

    fn on_model_changed(&mut self, cx: &mut Context<Self>) {
        // Drop selection of deleted recordings; refresh search results.
        if let Some(id) = &self.selected
            && model(cx).read(cx).get(id).is_none()
            && model(cx).read(cx).library().is_some()
        {
            self.selected = None;
            self.detail = None;
        }
        let generation = model(cx).read(cx).generation;
        if !self.query.trim().is_empty() && generation != self.search_gen {
            self.search_gen = generation;
            let q = self.query.clone();
            self.run_search(q, Duration::ZERO, cx);
        }
    }

    // ----- navigation -----

    pub fn show_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == page {
            return;
        }
        if self.page == Page::Hotwords && self.hotwords.read(cx).is_dirty(cx) {
            let view = cx.entity().downgrade();
            window.open_alert_dialog(cx, move |a, _, _| {
                let view = view.clone();
                a.title("热词有未保存的修改")
                    .description("离开后修改会丢失。")
                    .confirm()
                    .ok_text("放弃修改并离开")
                    .cancel_text("留在这里")
                    .on_ok(move |_, window, cx| {
                        view.update(cx, |this, cx| {
                            this.hotwords.update(cx, |h, cx| h.reset(window, cx));
                            this.page = page;
                            cx.notify();
                        })
                        .ok();
                        true
                    })
            });
            return;
        }
        self.page = page;
        if page == Page::Settings {
            self.settings.update(cx, |s, cx| s.refresh(window, cx));
        }
        cx.notify();
    }

    pub fn select(
        &mut self,
        id: &str,
        tab: Option<DetailTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Recordings {
            self.show_page(Page::Recordings, window, cx);
            if self.page != Page::Recordings {
                return;
            }
        }
        if self.selected.as_deref() != Some(id) || self.detail.is_none() {
            self.selected = Some(id.to_string());
            let id = id.to_string();
            self.detail = Some(cx.new(|cx| DetailView::new(id, window, cx)));
        }
        if let (Some(tab), Some(d)) = (tab, &self.detail) {
            d.update(cx, |d, cx| d.set_tab(tab, cx));
        }
        cx.notify();
    }

    /// Debug scripting: select the n-th visible recording.
    pub fn select_index(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = self.visible(cx).get(n).cloned() {
            self.select(&r.id, None, window, cx);
        }
    }

    /// Debug scripting: type into the search box.
    pub fn set_search(&mut self, q: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |s, cx| s.set_value(q.to_string(), window, cx));
        self.query = q.to_string();
        self.run_search(q.to_string(), Duration::ZERO, cx);
    }

    pub fn hotwords(&self) -> Entity<HotwordsView> {
        self.hotwords.clone()
    }

    pub fn detail(&self) -> Option<Entity<DetailView>> {
        self.detail.clone()
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_page(Page::Recordings, window, cx);
        self.search.update(cx, |s, cx| s.focus(window, cx));
    }

    // ----- search -----

    fn schedule_search(&mut self, q: String, cx: &mut Context<Self>) {
        self.query = q.clone();
        self.run_search(q, Duration::from_millis(250), cx);
    }

    fn run_search(&mut self, q: String, delay: Duration, cx: &mut Context<Self>) {
        self.search_seq += 1;
        let seq = self.search_seq;
        if q.trim().is_empty() {
            self.results = None;
            self._search_task = None;
            cx.notify();
            return;
        }
        let recs: Vec<Arc<Recording>> = model(cx).read(cx).recordings.clone();
        self._search_task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let res = cx
                .background_executor()
                .spawn(async move { search_all(&q, &recs) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.search_seq == seq {
                    this.results = Some(res);
                    cx.notify();
                }
            });
        }));
    }

    // ----- rendering -----

    fn visible(&self, cx: &App) -> Vec<Arc<Recording>> {
        let m = model(cx).read(cx);
        match &self.tag_filter {
            None => m.recordings.clone(),
            Some(t) => m
                .recordings
                .iter()
                .filter(|r| an_core::tags::has_tag(&r.meta.tags, t))
                .cloned()
                .collect(),
        }
    }

    fn render_left(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let m = model(cx).read(cx);
        let recording = m.is_recording();
        let busy = m.rec.is_busy();
        let live = m.live();
        let lib_ok = m.library().is_some();
        let th = cx.theme().clone();

        let record_btn = {
            let label = match (recording, live) {
                (true, Some(l)) => format!("停止  {}", util::clock(l.elapsed.as_millis() as u64)),
                (true, None) => "停止".into(),
                _ if busy => "请稍候…".into(),
                _ => "录音".into(),
            };
            let b = Button::new("record")
                .small()
                .label(label)
                .icon(IconName::Mic)
                .disabled(!lib_ok || (busy && !recording));
            let b = if recording { b.danger() } else { b.primary() };
            b.on_click(|_, _, cx| model(cx).update(cx, |m, cx| m.toggle_recording(cx)))
        };
        let import_btn = Button::new("import")
            .small()
            .ghost()
            .icon(IconName::Plus)
            .tooltip("导入音频文件")
            .disabled(!lib_ok)
            .on_click(|_, _, cx| crate::ui::actions::prompt_import(cx));

        let header = v_flex()
            .gap_2()
            .p_2()
            .child(
                h_flex().gap_1().child(
                    div().flex_1().child(
                        Input::new(&self.search)
                            .small()
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).small()),
                    ),
                ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(record_btn)
                    .child(div().flex_1())
                    .child(import_btn),
            );

        let body: AnyElement = if self.results.is_some() {
            self.render_results(cx).into_any_element()
        } else {
            v_flex()
                .flex_1()
                .min_h_0()
                .child(self.render_tags(cx))
                .child(self.render_list(window, cx))
                .into_any_element()
        };

        let nav_btn =
            |id: &'static str, icon: IconName, label: &'static str, page: Page, cur: Page| {
                Button::new(id)
                    .small()
                    .ghost()
                    .icon(icon)
                    .label(label)
                    .selected(cur == page)
                    .on_click(move |_, window, cx| {
                        if let Some(v) = crate::main_view(cx) {
                            v.update(cx, |v, cx| {
                                let next = if v.page == page {
                                    Page::Recordings
                                } else {
                                    page
                                };
                                v.show_page(next, window, cx)
                            });
                        }
                    })
            };
        let footer = h_flex()
            .p_1()
            .gap_1()
            .border_t_1()
            .border_color(th.border)
            .child(nav_btn(
                "nav-hot",
                IconName::BookOpen,
                "热词",
                Page::Hotwords,
                self.page,
            ))
            .child(nav_btn(
                "nav-set",
                IconName::Settings,
                "设置",
                Page::Settings,
                self.page,
            ));

        v_flex()
            .w(px(320.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(th.border)
            .bg(th.sidebar)
            .child(header)
            .child(body)
            .child(footer)
            .into_any_element()
    }

    fn render_tags(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let m = model(cx).read(cx);
        let counts = an_core::tags::tag_counts(m.recordings.iter().map(|r| r.meta.tags.as_slice()));
        if counts.is_empty() {
            return div().into_any_element();
        }
        let th = cx.theme();
        let limit = if self.show_all_tags {
            counts.len()
        } else {
            counts.len().min(8)
        };
        let more = counts.len() > 8;
        let mut row = h_flex().flex_wrap().gap_1().px_2().pb_2();
        for (tag, n) in counts.iter().take(limit) {
            let active = self.tag_filter.as_deref() == Some(tag.as_str());
            let t = tag.clone();
            row = row.child(
                div()
                    .id(SharedString::from(format!("tag-{tag}")))
                    .px_2()
                    .py(px(1.))
                    .rounded(px(10.))
                    .text_xs()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if active { th.primary } else { th.border })
                    .when(active, |d| {
                        d.bg(th.primary).text_color(th.primary_foreground)
                    })
                    .when(!active, |d| {
                        d.text_color(th.muted_foreground)
                            .hover(|s| s.bg(th.list_hover))
                    })
                    .child(format!("{tag} {n}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tag_filter = if this.tag_filter.as_deref() == Some(t.as_str()) {
                            None
                        } else {
                            Some(t.clone())
                        };
                        cx.notify();
                    })),
            );
        }
        if more {
            let label = if self.show_all_tags {
                "收起"
            } else {
                "更多…"
            };
            row = row.child(
                div()
                    .id("tags-more")
                    .px_2()
                    .text_xs()
                    .text_color(th.link)
                    .cursor_pointer()
                    .child(label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_all_tags = !this.show_all_tags;
                        cx.notify();
                    })),
            );
        }
        row.into_any_element()
    }

    fn render_list(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let items = self.visible(cx);
        let m = model(cx).read(cx);
        if items.is_empty() {
            let msg = match &m.lib {
                LibState::Loading => "正在载入资料库…",
                LibState::Failed(_) => "资料库不可用",
                LibState::Ready(_) if self.tag_filter.is_some() => "没有带这个标签的录音",
                LibState::Ready(_) => "还没有录音。点\"录音\"开始，或把音频文件拖进窗口导入。",
            };
            return div()
                .flex_1()
                .p_4()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(msg)
                .into_any_element();
        }
        let pipeline = m.pipeline.clone();
        let selected = self.selected.clone();
        div()
            .flex_1()
            .min_h_0()
            .child(
                uniform_list("recordings", items.len(), {
                    let items = items.clone();
                    cx.processor(move |_this, range: Range<usize>, _w, cx| {
                        range
                            .map(|ix| {
                                render_row(&items[ix], selected.as_deref(), pipeline.as_ref(), cx)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .track_scroll(&self.list_scroll)
                .size_full(),
            )
            .vertical_scrollbar(&self.list_scroll)
            .into_any_element()
    }

    fn render_results(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let th = cx.theme().clone();
        let mut col = v_flex().gap_1().p_2();
        match &self.results {
            Some(Err(e)) => col = col.child(div().text_sm().text_color(th.danger).child(e.clone())),
            Some(Ok(hits)) if hits.is_empty() => {
                col = col.child(
                    div()
                        .text_sm()
                        .text_color(th.muted_foreground)
                        .child("没有找到匹配的录音"),
                )
            }
            Some(Ok(hits)) => {
                let m = model(cx).read(cx);
                for hit in hits {
                    let Some(rec) = m.get(&hit.id) else { continue };
                    let fields: Vec<&str> = hit.fields.iter().map(|f| f.label()).collect();
                    let only_transcript = hit.fields == vec![MatchField::Transcript];
                    let tab = if only_transcript {
                        DetailTab::Transcript
                    } else if rec.summary.is_some() {
                        DetailTab::Summary
                    } else {
                        DetailTab::Transcript
                    };
                    let id = hit.id.clone();
                    let mut card = v_flex()
                        .id(SharedString::from(format!("hit-{}", hit.id)))
                        .gap_1()
                        .p_2()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(th.list_hover))
                        .when(self.selected.as_deref() == Some(hit.id.as_str()), |d| {
                            d.bg(th.list_active)
                        })
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(rec.meta.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(th.muted_foreground)
                                .child(format!(
                                    "{} · 命中：{}",
                                    util::short_when(&rec),
                                    fields.join("、")
                                )),
                        );
                    for snip in [&hit.summary_snippet, &hit.transcript_snippet]
                        .into_iter()
                        .flatten()
                    {
                        card = card.child(highlighted(&snip.text, &snip.highlights, &th));
                    }
                    col = col.child(card.on_click(cx.listener(move |this, _, window, cx| {
                        this.select(&id, Some(tab), window, cx)
                    })));
                }
            }
            None => {}
        }
        div()
            .flex_1()
            .min_h_0()
            .child(col.overflow_y_scrollbar())
            .into_any_element()
    }

    fn render_right(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let th = cx.theme().clone();
        let m = model(cx).read(cx);
        if let LibState::Failed(e) = &m.lib
            && self.page != Page::Settings
        {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .p_8()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .large()
                        .text_color(th.warning),
                )
                .child(div().text_lg().child("无法打开资料库"))
                .child(
                    div()
                        .max_w(px(520.))
                        .text_sm()
                        .text_color(th.muted_foreground)
                        .child(e.clone()),
                )
                .into_any_element();
        }
        match self.page {
            Page::Hotwords => self.hotwords.clone().into_any_element(),
            Page::Settings => self.settings.clone().into_any_element(),
            Page::Recordings => match &self.detail {
                Some(d) => d.clone().into_any_element(),
                None => v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_color(th.muted_foreground)
                    .child(Icon::new(IconName::Inbox).large())
                    .child(div().text_sm().child("选择左侧的一条录音"))
                    .child(div().text_xs().child("也可以把音频文件拖进窗口导入"))
                    .into_any_element(),
            },
        }
    }

    fn render_silent_banner(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let w = model(cx).read(cx).silent?;
        let th = cx.theme();
        let (what, url) = match (w.mic, w.system) {
            (true, true) => ("麦克风和系统声音都", crate::ui::actions::PRIVACY_MIC_URL),
            (true, false) => ("麦克风（左声道）", crate::ui::actions::PRIVACY_MIC_URL),
            _ => ("系统声音（右声道）", crate::ui::actions::PRIVACY_AUDIO_URL),
        };
        let which = if w.mic && !w.system {
            "麦克风"
        } else {
            "屏幕与系统录音"
        };
        Some(
            h_flex()
                .gap_2()
                .px_3()
                .py_2()
                .bg(th.warning.opacity(0.15))
                .border_b_1()
                .border_color(th.warning)
                .child(Icon::new(IconName::TriangleAlert).small().text_color(th.warning))
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .child(format!("{what}一直是纯静音，可能没有授予\"{which}\"权限。请在系统设置 › 隐私与安全性中允许 AudioNotes，然后重新开始录音。")),
                )
                .child(Button::new("open-privacy").small().label("打开系统设置").on_click(move |_, _, cx| cx.open_url(url)))
                .child(
                    Button::new("dismiss-silent")
                        .small()
                        .ghost()
                        .icon(IconName::Close)
                        .on_click(|_, _, cx| model(cx).update(cx, |m, cx| {
                            m.silent = None;
                            cx.notify();
                        })),
                ),
        )
    }
}

impl Focusable for MainView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drop_bg = cx.theme().drop_target;
        let banner = self.render_silent_banner(cx);
        let left = self.render_left(window, cx);
        let right = self.render_right(cx);
        v_flex()
            .id("main")
            .size_full()
            .key_context("Main")
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &FocusSearch, window, cx| this.focus_search(window, cx)),
            )
            .on_action(cx.listener(|this, _: &SaveHotwords, window, cx| {
                if this.page == Page::Hotwords {
                    this.hotwords.update(cx, |h, cx| h.save(window, cx));
                }
            }))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(drop_bg))
            .on_drop(cx.listener(|_, paths: &ExternalPaths, _, cx| {
                let paths = paths.paths().to_vec();
                model(cx).update(cx, |m, cx| m.import_files(paths, cx));
            }))
            .children(banner)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(left)
                    .child(div().flex_1().min_w_0().h_full().child(right)),
            )
    }
}

fn render_row(
    rec: &Arc<Recording>,
    selected: Option<&str>,
    pipeline: Option<&an_pipeline::Pipeline>,
    cx: &mut App,
) -> AnyElement {
    let th = cx.theme().clone();
    let is_sel = selected == Some(rec.id.as_str());
    let (asr, sum) = match pipeline {
        Some(p) => (
            p.stage_view(&rec.job.transcription),
            p.stage_view(&rec.job.summary),
        ),
        None => (an_pipeline::StageView::Idle, an_pipeline::StageView::Idle),
    };
    let elsewhere = [&asr, &sum].into_iter().find_map(|v| match v {
        an_pipeline::StageView::Running {
            here: false,
            device_name,
        }
        | an_pipeline::StageView::Queued {
            here: false,
            device_name,
        } => Some(format!("正在 {device_name} 上进行")),
        an_pipeline::StageView::Interrupted { device_name } => {
            Some(format!("已中断（{device_name}）"))
        }
        _ => None,
    });
    let mut sub = vec![util::short_when(rec), util::clock(rec.meta.duration_ms)];
    if elsewhere.is_none() && !rec.meta.tags.is_empty() {
        sub.push(rec.meta.tags.join(" · "));
    }
    let id = rec.id.clone();
    let title = if rec.is_corrupt() {
        format!("⚠︎ {}", rec.meta.title)
    } else {
        rec.meta.title.clone()
    };
    h_flex()
        .id(SharedString::from(rec.id.clone()))
        .h(px(ROW_H))
        .px_3()
        .gap_2()
        .w_full()
        .cursor_pointer()
        .border_b_1()
        .border_color(th.border.opacity(0.5))
        .when(is_sel, |d| d.bg(th.list_active))
        .when(!is_sel, |d| d.hover(|s| s.bg(th.list_hover)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(title),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .child(
                            div()
                                .text_color(th.muted_foreground)
                                .flex_none()
                                .child(sub.join("  ·  ")),
                        )
                        .children(
                            elsewhere.map(|t| {
                                div().min_w_0().truncate().text_color(th.warning).child(t)
                            }),
                        ),
                ),
        )
        .child(
            h_flex()
                .gap(px(3.))
                .child(util::dot(Tone::Ok, cx))
                .child(util::dot(util::tone_of(&asr), cx))
                .child(util::dot(util::tone_of(&sum), cx)),
        )
        .on_click(move |_, window, cx| {
            if let Some(v) = crate::main_view(cx) {
                v.update(cx, |v, cx| v.select(&id, None, window, cx));
            }
        })
        .into_any_element()
}

/// Text with highlighted byte ranges.
pub fn highlighted(
    text: &str,
    ranges: &[Range<usize>],
    th: &gpui_kit::component::Theme,
) -> impl IntoElement + use<> {
    let style = HighlightStyle {
        color: Some(th.foreground),
        font_weight: Some(FontWeight::SEMIBOLD),
        background_color: Some(th.warning.opacity(0.35)),
        ..Default::default()
    };
    let hl: Vec<_> = ranges
        .iter()
        .filter(|r| r.end <= text.len())
        .map(|r| (r.clone(), style))
        .collect();
    div()
        .text_xs()
        .text_color(th.muted_foreground)
        .line_clamp(3)
        .child(StyledText::new(text.to_string()).with_highlights(hl))
}

fn search_all(q: &str, recs: &[Arc<Recording>]) -> Result<Vec<Hit>, String> {
    let texts: Vec<String> = recs
        .iter()
        .map(|r| match &r.transcript {
            Some(t) => {
                an_core::TranscriptView::new(&t.utterances, &r.edits.speakers(), &r.edits.overrides)
                    .plain_text()
            }
            None => String::new(),
        })
        .collect();
    let docs = recs.iter().zip(texts.iter()).map(|(r, t)| SearchDoc {
        id: &r.id,
        title: &r.meta.title,
        tags: &r.meta.tags,
        created_at: r.meta.created_at,
        summary: r.summary.as_ref().map(|s| &s.summary),
        transcript: t,
    });
    an_core::search::search(q, docs).map_err(|e| e.to_string())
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
