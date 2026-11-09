//! The main window: recordings list (or search results) on the left; the
//! selected recording, hotwords or settings on the right.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use an_core::search::{Hit, MatchField, SearchDoc};
use an_store::Recording;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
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
use crate::ui::icons::AppIcon;
use crate::ui::settings::SettingsView;
use crate::ui::style;
use crate::ui::util;
use crate::{FocusSearch, SaveHotwords};

const ROW_H: f32 = 58.;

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
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索  ⌘K"));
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
            window.open_alert_dialog(cx, move |a, _, cx| {
                let a = a.bg(cx.theme().popover);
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

    /// The recording on screen, if the recordings page shows one.
    pub fn showing(&self) -> Option<&str> {
        (self.page == Page::Recordings)
            .then_some(self.selected.as_deref())
            .flatten()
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
        let p = style::pal(cx);
        let lib_ok = model(cx).read(cx).library().is_some();

        let import_btn = Button::new("import")
            .small()
            .ghost()
            .icon(IconName::Plus)
            .tooltip("导入音频文件  ⌘O")
            .disabled(!lib_ok)
            .on_click(|_, _, cx| crate::ui::actions::prompt_import(cx));
        // Traffic lights sit at the left of this row.
        let toolbar = h_flex()
            .h(px(style::TOOLBAR_H))
            .flex_none()
            .pl(px(92.))
            .pr_2()
            .child(style::drag_area("sidebar-drag"))
            .child(import_btn);

        let search = div().px_3().pb_2().flex_none().child(
            h_flex().h(px(30.)).px_2().rounded(px(8.)).bg(p.fill).child(
                Input::new(&self.search)
                    .small()
                    .appearance(false)
                    .cleanable(true)
                    .prefix(Icon::new(IconName::Search).small().text_color(p.label2)),
            ),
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

        v_flex()
            .w(px(style::SIDEBAR_W))
            .h_full()
            .flex_none()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.separator)
            .child(toolbar)
            .child(search)
            .child(body)
            .child(self.render_record_bar(cx))
            .into_any_element()
    }

    /// Bottom of the sidebar: hotwords, the record button (with timer and
    /// levels while recording) and settings.
    fn render_record_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = style::pal(cx);
        let m = model(cx).read(cx);
        let recording = m.is_recording();
        let busy = m.rec.is_busy();
        let live = m.live();
        let lib_ok = m.library().is_some();
        let enabled = lib_ok && (!busy || recording);

        let nav = |id: &'static str, icon: Icon, tip: &'static str, page: Page, cur: Page| {
            Button::new(id)
                .ghost()
                .icon(icon)
                .tooltip(tip)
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

        let inner: AnyElement = if recording {
            div()
                .size(px(14.))
                .rounded(px(3.))
                .bg(p.red)
                .into_any_element()
        } else if busy {
            gpui_kit::component::spinner::Spinner::new()
                .small()
                .color(p.label2)
                .into_any_element()
        } else {
            div()
                .size(px(26.))
                .rounded_full()
                .bg(p.red)
                .into_any_element()
        };
        let tip = if recording {
            "停止录音  ⌘⇧R"
        } else {
            "开始录音  ⌘⇧R"
        };
        let button = div()
            .id("record")
            .flex_none()
            .size(px(38.))
            .rounded_full()
            .border_3()
            .border_color(if p.dark { p.label3 } else { p.fill_strong })
            .flex()
            .items_center()
            .justify_center()
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.border_color(p.label2))
                    .on_click(|_, _, cx| model(cx).update(cx, |m, cx| m.toggle_recording(cx)))
            })
            .when(!enabled, |d| d.opacity(0.4))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
            })
            .child(inner);

        let status: Option<AnyElement> = match (recording, live) {
            (true, Some(l)) => {
                let meter = |v: f32| {
                    div()
                        .w(px(34.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(p.fill_strong)
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(if v > 0.02 { p.green } else { p.label3 })
                                .w(px(34. * v.clamp(0., 1.))),
                        )
                };
                Some(
                    v_flex()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.red)
                                .child(util::clock(l.elapsed.as_millis() as u64)),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .text_xs()
                                .text_color(p.label2)
                                .child("麦")
                                .child(meter(l.mic))
                                .child(div().w(px(2.)))
                                .child("系统")
                                .child(meter(l.system)),
                        )
                        .into_any_element(),
                )
            }
            _ if busy => Some(
                div()
                    .text_xs()
                    .text_color(p.label2)
                    .child("请稍候…")
                    .into_any_element(),
            ),
            _ => None,
        };

        h_flex()
            .flex_none()
            .h(px(68.))
            .px_2()
            .border_t_1()
            .border_color(p.separator)
            .child(nav(
                "nav-hot",
                Icon::new(AppIcon::BookText),
                "热词",
                Page::Hotwords,
                self.page,
            ))
            .child(
                h_flex()
                    .flex_1()
                    .justify_center()
                    .gap_3()
                    .child(button)
                    .children(status),
            )
            .child(nav(
                "nav-set",
                Icon::new(IconName::Settings),
                "设置  ⌘,",
                Page::Settings,
                self.page,
            ))
            .into_any_element()
    }

    fn render_tags(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let m = model(cx).read(cx);
        let counts = an_core::tags::tag_counts(m.recordings.iter().map(|r| r.meta.tags.as_slice()));
        if counts.is_empty() {
            return div().into_any_element();
        }
        let p = style::pal(cx);
        let limit = if self.show_all_tags {
            counts.len()
        } else {
            counts.len().min(6)
        };
        let more = counts.len() > 6;
        let chip = |id: SharedString, label: String, active: bool| {
            div()
                .id(id)
                .px(px(9.))
                .py(px(2.))
                .rounded_full()
                .text_xs()
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(p.accent)
                        .text_color(gpui_kit::white())
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!active, |d| {
                    d.bg(p.fill)
                        .text_color(p.label2)
                        .hover(|s| s.bg(p.fill_strong).text_color(p.label))
                })
                .child(label)
        };
        let mut row = h_flex().flex_wrap().gap(px(5.)).px_3().pb_2().child(
            chip("tag-all".into(), "全部".into(), self.tag_filter.is_none()).on_click(cx.listener(
                |this, _, _, cx| {
                    this.tag_filter = None;
                    cx.notify();
                },
            )),
        );
        for (tag, n) in counts.iter().take(limit) {
            let active = self.tag_filter.as_deref() == Some(tag.as_str());
            let t = tag.clone();
            row = row.child(
                chip(
                    SharedString::from(format!("tag-{tag}")),
                    format!("{tag} {n}"),
                    active,
                )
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
                    .px_1()
                    .py(px(2.))
                    .text_xs()
                    .text_color(p.accent)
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
        let p = style::pal(cx);
        if items.is_empty() {
            let msg = match &m.lib {
                LibState::Loading => "正在载入资料库…",
                LibState::Failed(_) => "资料库不可用",
                LibState::Ready(_) if self.tag_filter.is_some() => "没有带这个标签的录音",
                LibState::Ready(_) => {
                    "还没有录音。点下方的红色按钮开始录音，或把音频文件拖进窗口导入。"
                }
            };
            return div()
                .flex_1()
                .px_5()
                .py_6()
                .text_sm()
                .text_center()
                .line_height(rems(1.5))
                .text_color(p.label2)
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
        let p = style::pal(cx);
        let th = cx.theme().clone();
        let mut col = v_flex().gap(px(2.)).px_2().pb_2();
        match &self.results {
            Some(Err(e)) => {
                col = col.child(div().px_2().text_sm().text_color(p.red).child(e.clone()))
            }
            Some(Ok(hits)) if hits.is_empty() => {
                col = col.child(
                    div()
                        .px_2()
                        .py_6()
                        .text_center()
                        .text_sm()
                        .text_color(p.label2)
                        .child("没有找到匹配的录音"),
                )
            }
            Some(Ok(hits)) => {
                col = col.child(
                    div()
                        .px_2()
                        .pb_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.label2)
                        .child(format!("{} 条结果", hits.len())),
                );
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
                    let is_sel = self.selected.as_deref() == Some(hit.id.as_str());
                    let mut card = v_flex()
                        .id(SharedString::from(format!("hit-{}", hit.id)))
                        .gap(px(3.))
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .when(is_sel, |d| d.bg(p.selection))
                        .when(!is_sel, |d| d.hover(|s| s.bg(p.hover)))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(rec.meta.title.clone()),
                        )
                        .child(div().text_xs().text_color(p.label2).child(format!(
                            "{}  ·  命中{}",
                            util::short_when(&rec),
                            fields.join("、")
                        )));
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

    /// Empty toolbar row for pages that have no actions of their own.
    fn plain_toolbar(id: &'static str) -> Div {
        h_flex()
            .h(px(style::TOOLBAR_H))
            .flex_none()
            .child(style::drag_area(id))
    }

    fn render_right(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = style::pal(cx);
        let m = model(cx).read(cx);
        if let LibState::Failed(e) = &m.lib
            && self.page != Page::Settings
        {
            return v_flex()
                .size_full()
                .child(Self::plain_toolbar("err-drag"))
                .child(
                    v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .p_8()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .size(px(40.))
                                .text_color(p.orange),
                        )
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("无法打开资料库"),
                        )
                        .child(
                            div()
                                .max_w(px(480.))
                                .text_sm()
                                .text_center()
                                .line_height(rems(1.5))
                                .text_color(p.label2)
                                .child(e.clone()),
                        ),
                )
                .into_any_element();
        }
        match self.page {
            Page::Hotwords => v_flex()
                .size_full()
                .child(Self::plain_toolbar("hot-drag"))
                .child(div().flex_1().min_h_0().child(self.hotwords.clone()))
                .into_any_element(),
            Page::Settings => v_flex()
                .size_full()
                .child(Self::plain_toolbar("set-drag"))
                .child(div().flex_1().min_h_0().child(self.settings.clone()))
                .into_any_element(),
            Page::Recordings => match &self.detail {
                Some(d) => d.clone().into_any_element(),
                None => v_flex()
                    .size_full()
                    .child(Self::plain_toolbar("empty-drag"))
                    .child(
                        v_flex()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .pb(px(style::TOOLBAR_H))
                            .child(
                                Icon::new(AppIcon::Waveform)
                                    .size(px(44.))
                                    .text_color(p.label3),
                            )
                            .child(
                                div()
                                    .mt_2()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.label2)
                                    .child("选择一条录音"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(p.label3)
                                    .child("也可以把音频文件拖进窗口导入"),
                            ),
                    )
                    .into_any_element(),
            },
        }
    }

    fn render_silent_banner(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let m = model(cx).read(cx);
        let w = m.silent?;
        let chime_missed = m.system_probe == crate::state::SystemProbe::NotHeard;
        let p = style::pal(cx);
        let system_what = if chime_missed {
            "开始录音时播放的提示音没有被录到（右声道）"
        } else {
            "系统声音（右声道）一直是纯静音"
        };
        let (text, url) = match (w.mic, w.system) {
            (true, true) => (
                format!(
                    "麦克风（左声道）一直是纯静音，{system_what}：可能没有授予\"麦克风\"和\"屏幕与系统录音\"权限。"
                ),
                crate::ui::actions::PRIVACY_MIC_URL,
            ),
            (true, false) => (
                "麦克风（左声道）一直是纯静音，可能没有授予\"麦克风\"权限。".to_string(),
                crate::ui::actions::PRIVACY_MIC_URL,
            ),
            _ => (
                format!("{system_what}，可能没有授予\"屏幕与系统录音\"权限。"),
                crate::ui::actions::PRIVACY_AUDIO_URL,
            ),
        };
        let text =
            format!("{text}请在系统设置 › 隐私与安全性中允许 AudioNotes，然后重新开始录音。");
        Some(
            div()
                .mx_6()
                .mb_2()
                .rounded(px(10.))
                .bg(p.content)
                .shadow_lg()
                .child(
                    h_flex()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .rounded(px(10.))
                        .bg(p.orange_soft)
                        .border_1()
                        .border_color(style::alpha(p.orange, 0.35))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .flex_none()
                                .text_color(p.orange),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .line_height(rems(1.45))
                                .child(text),
                        )
                        .child(
                            Button::new("open-privacy")
                                .small()
                                .flex_none()
                                .label("打开系统设置")
                                .on_click(move |_, _, cx| cx.open_url(url)),
                        )
                        .child(
                            Button::new("dismiss-silent")
                                .small()
                                .ghost()
                                .icon(IconName::Close)
                                .on_click(|_, _, cx| {
                                    model(cx).update(cx, |m, cx| {
                                        m.silent = None;
                                        cx.notify();
                                    })
                                }),
                        ),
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
        let p = style::pal(cx);
        let drop_bg = p.accent_soft;
        let banner = self.render_silent_banner(cx);
        let left = self.render_left(window, cx);
        let right = self.render_right(cx);
        h_flex()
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
            .child(left)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(p.content)
                    .relative()
                    .child(div().flex_1().min_h_0().child(right))
                    .children(banner.map(|b| {
                        div()
                            .absolute()
                            .top(px(style::TOOLBAR_H))
                            .left_0()
                            .right_0()
                            .child(b)
                    })),
            )
    }
}

fn render_row(
    rec: &Arc<Recording>,
    selected: Option<&str>,
    pipeline: Option<&an_pipeline::Pipeline>,
    cx: &mut App,
) -> AnyElement {
    use an_pipeline::StageView as V;
    let p = style::pal(cx);
    let is_sel = selected == Some(rec.id.as_str());
    let (asr, sum) = match pipeline {
        Some(pl) => (
            pl.stage_view(&rec.job.transcription),
            pl.stage_view(&rec.job.summary),
        ),
        None => (V::Idle, V::Idle),
    };
    // One short status, most important first; nothing when all is well.
    let status: Option<(String, Hsla)> = if rec.is_corrupt() {
        Some(("数据损坏".into(), p.red))
    } else {
        let elsewhere = [&asr, &sum].into_iter().find_map(|v| match v {
            V::Running {
                here: false,
                device_name,
            }
            | V::Queued {
                here: false,
                device_name,
            } => Some(format!("在 {device_name} 上进行")),
            V::Interrupted { .. } => Some("已中断".into()),
            _ => None,
        });
        if let Some(t) = elsewhere {
            Some((t, p.orange))
        } else if matches!(asr, V::Running { .. } | V::Queued { .. }) {
            Some(("识别中…".into(), p.accent))
        } else if matches!(sum, V::Running { .. } | V::Queued { .. }) {
            Some(("总结中…".into(), p.accent))
        } else if matches!(asr, V::Failed(_)) {
            Some(("识别失败".into(), p.red))
        } else if matches!(sum, V::Failed(_)) {
            Some(("总结失败".into(), p.red))
        } else if matches!(asr, V::Idle) {
            Some(("未识别".into(), p.label3))
        } else {
            None
        }
    };
    let has_summary = rec.summary.is_some();
    let mut sub = util::short_when(rec);
    if !rec.meta.tags.is_empty() {
        sub = format!(
            "{sub}  {}",
            rec.meta
                .tags
                .iter()
                .map(|t| format!("#{t}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    let id = rec.id.clone();
    let menu_id = rec.id.clone();
    div()
        .id(SharedString::from(rec.id.clone()))
        .h(px(ROW_H))
        .w_full()
        .px_2()
        .py(px(2.))
        .child(
            v_flex()
                .size_full()
                .justify_center()
                .gap(px(3.))
                .px_3()
                .rounded(px(8.))
                .cursor_pointer()
                .when(is_sel, |d| d.bg(p.selection))
                .when(!is_sel, |d| d.hover(|s| s.bg(p.hover)))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.label)
                                .truncate()
                                .child(rec.meta.title.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(p.label2)
                                .child(util::clock(rec.meta.duration_ms)),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(p.label2)
                                .child(sub),
                        )
                        .children(status.map(|(t, c)| div().flex_none().text_color(c).child(t)))
                        .when(has_summary, |d| {
                            d.child(Icon::new(AppIcon::Sparkles).xsmall().text_color(p.label3))
                        }),
                ),
        )
        .on_click(move |_, window, cx| {
            if let Some(v) = crate::main_view(cx) {
                v.update(cx, |v, cx| v.select(&id, None, window, cx));
            }
        })
        .context_menu(move |menu, window, cx| recording_menu(menu, &menu_id, window, cx))
        .into_any_element()
}

/// Right-click menu of a recording in the list.
fn recording_menu(
    menu: PopupMenu,
    id: &str,
    _window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    use an_pipeline::StageView as V;
    let m = model(cx).read(cx);
    let (Some(rec), Some(pl)) = (m.get(id), m.pipeline.clone()) else {
        return menu.label("资料库未就绪");
    };
    let asr = pl.stage_view(&rec.job.transcription);
    let sum = pl.stage_view(&rec.job.summary);
    let busy = |v: &V| matches!(v, V::Running { .. } | V::Queued { .. });
    let asr_label = if busy(&asr) {
        "语音识别进行中…"
    } else if rec.transcript.is_some() || !matches!(asr, V::Idle) {
        "重新识别"
    } else {
        "开始识别"
    };
    let sum_label = if busy(&sum) {
        "AI 总结进行中…"
    } else if rec.summary.is_some() || !matches!(sum, V::Idle) {
        "重新总结"
    } else {
        "生成总结"
    };
    let asr_ok = !busy(&asr) && pl.check_transcription(&rec).is_ok();
    let sum_ok = !busy(&sum) && pl.check_summary(&rec).is_ok();

    // Each action runs after the menu has closed (so focus and dialogs land
    // in the main window, not the dismissed menu).
    let deferred = |id: &str, f: fn(&str, &mut Window, &mut App)| {
        let id = id.to_string();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let id = id.clone();
            window.defer(cx, move |window, cx| f(&id, window, cx));
        }
    };
    menu.item(
        PopupMenuItem::new("重命名")
            .icon(Icon::new(AppIcon::Pencil))
            .on_click(deferred(id, rename)),
    )
    .separator()
    .item(
        PopupMenuItem::new(asr_label)
            .icon(Icon::new(AppIcon::Waveform))
            .disabled(!asr_ok)
            .on_click(deferred(id, crate::ui::ops::run_transcription)),
    )
    .item(
        PopupMenuItem::new(sum_label)
            .icon(Icon::new(AppIcon::Sparkles))
            .disabled(!sum_ok)
            .on_click(deferred(id, crate::ui::ops::open_summary_dialog)),
    )
    .separator()
    .item(
        PopupMenuItem::new("删除…")
            .icon(Icon::new(AppIcon::Trash))
            .on_click(deferred(id, crate::ui::ops::confirm_delete)),
    )
}

/// Selects the recording and puts its title into edit mode.
fn rename(id: &str, window: &mut Window, cx: &mut App) {
    let Some(v) = crate::main_view(cx) else {
        return;
    };
    v.update(cx, |v, cx| {
        v.select(id, None, window, cx);
        if let Some(d) = v.detail() {
            d.update(cx, |d, cx| d.start_title_edit(window, cx));
        }
    });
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
