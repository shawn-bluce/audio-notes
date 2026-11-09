//! The macOS look: a system-like palette for light and dark, the gpui-component
//! theme derived from it, and small building blocks (grouped cards, segmented
//! control, window-drag areas) shared by the views.
//!
//! The theme background is transparent so the blurred window background shows
//! through the sidebar; every opaque surface (content pane, cards, dialogs)
//! paints its own color from [`Palette`].

use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

/// Height of the unified title bar / toolbar row (traffic lights centered in it).
pub const TOOLBAR_H: f32 = 52.;
/// Traffic light origin inside the toolbar row.
pub const TRAFFIC_LIGHTS: (f32, f32) = (20., 19.);
pub const SIDEBAR_W: f32 = 288.;

fn c(hex: u32) -> Hsla {
    rgba(hex).into()
}

/// System-like colors (Apple HIG values) for one appearance.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// Opaque content pane.
    pub content: Hsla,
    /// Translucent sidebar over the blurred window background.
    pub sidebar: Hsla,
    /// Grouped card / raised surface (dialogs, cards).
    pub surface: Hsla,
    /// Selected segment / raised control on a fill.
    pub raised: Hsla,
    /// Quiet control fill (search field, segmented track, chips).
    pub fill: Hsla,
    pub fill_strong: Hsla,
    pub hover: Hsla,
    pub selection: Hsla,
    pub separator: Hsla,
    pub label: Hsla,
    pub label2: Hsla,
    pub label3: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub red: Hsla,
    pub orange: Hsla,
    pub green: Hsla,
    pub orange_soft: Hsla,
}

impl Palette {
    pub fn new(dark: bool) -> Palette {
        if dark {
            Palette {
                dark,
                content: c(0x1E1E1EFF),
                sidebar: c(0x2A2A2CB8),
                surface: c(0x2C2C2EFF),
                raised: c(0x5A5A5EFF),
                fill: c(0xFFFFFF14),
                fill_strong: c(0xFFFFFF24),
                hover: c(0xFFFFFF0F),
                selection: c(0xFFFFFF1F),
                separator: c(0xFFFFFF1A),
                label: c(0xF5F5F7FF),
                label2: c(0xFFFFFF99),
                label3: c(0xFFFFFF5C),
                accent: c(0x0A84FFFF),
                accent_soft: c(0x0A84FF2E),
                red: c(0xFF453AFF),
                orange: c(0xFF9F0AFF),
                green: c(0x30D158FF),
                orange_soft: c(0xFF9F0A24),
            }
        } else {
            Palette {
                dark,
                content: c(0xFFFFFFFF),
                sidebar: c(0xF0F0F2C7),
                surface: c(0xF5F5F7FF),
                raised: c(0xFFFFFFFF),
                fill: c(0x0000000D),
                fill_strong: c(0x00000017),
                hover: c(0x0000000A),
                selection: c(0x00000017),
                separator: c(0x0000001A),
                label: c(0x1D1D1FFF),
                label2: c(0x3C3C4399),
                label3: c(0x3C3C434D),
                accent: c(0x007AFFFF),
                accent_soft: c(0x007AFF1F),
                red: c(0xFF3B30FF),
                orange: c(0xFF9500FF),
                green: c(0x34C759FF),
                orange_soft: c(0xFF950021),
            }
        }
    }
}

/// The palette for the current appearance.
pub fn pal(cx: &App) -> Palette {
    Palette::new(cx.theme().is_dark())
}

/// Follows the system appearance and maps the palette onto the component
/// theme. Call again whenever the appearance changes.
pub fn apply_theme(window: Option<&mut Window>, cx: &mut App) {
    // Development: AN_APPEARANCE=light|dark overrides the system appearance.
    match std::env::var("AN_APPEARANCE").as_deref() {
        Ok("light") => Theme::change(gpui_kit::component::ThemeMode::Light, window, cx),
        Ok("dark") => Theme::change(gpui_kit::component::ThemeMode::Dark, window, cx),
        _ => Theme::sync_system_appearance(window, cx),
    }
    let p = Palette::new(Theme::global(cx).is_dark());
    let mix = |a: Hsla, b: Hsla| -> Hsla {
        // Composite translucent `b` over opaque `a`.
        let (a, b) = (Rgba::from(a), Rgba::from(b));
        let t = b.a;
        Rgba {
            r: a.r * (1. - t) + b.r * t,
            g: a.g * (1. - t) + b.g * t,
            b: a.b * (1. - t) + b.b * t,
            a: 1.,
        }
        .into()
    };
    Theme::update(cx, |t| {
        t.font_size = px(15.);
        t.radius = px(6.);
        t.radius_lg = px(10.);
        t.shadow = true;
        let k = &mut t.colors;
        let clear = c(0x00000000);
        k.background = clear;
        k.foreground = p.label;
        k.border = p.separator;
        k.input = if p.dark { c(0xFFFFFF26) } else { c(0x00000021) };
        k.ring = p.accent.opacity(0.5);
        k.caret = p.accent;
        k.selection = p.accent.opacity(0.3);
        k.muted = p.fill;
        k.muted_foreground = p.label2;
        k.accent = p.hover;
        k.accent_foreground = p.label;
        k.popover = if p.dark { c(0x323234FF) } else { c(0xFFFFFFFF) };
        k.popover_foreground = p.label;
        k.overlay = c(0x00000040);
        k.window_border = p.separator;
        k.drop_target = p.accent_soft;
        k.drag_border = p.accent;

        k.primary = p.accent;
        k.primary_hover = mix(p.accent, c(0xFFFFFF1F));
        k.primary_active = mix(p.accent, c(0x0000001F));
        k.primary_foreground = c(0xFFFFFFFF);
        k.secondary = if p.dark { c(0xFFFFFF1A) } else { c(0x0000000F) };
        k.secondary_hover = if p.dark { c(0xFFFFFF26) } else { c(0x00000017) };
        k.secondary_active = if p.dark { c(0xFFFFFF33) } else { c(0x00000021) };
        k.secondary_foreground = p.label;
        k.button = k.secondary;
        k.button_hover = k.secondary_hover;
        k.button_active = k.secondary_active;
        k.button_foreground = p.label;
        k.button_primary = p.accent;
        k.button_primary_hover = k.primary_hover;
        k.button_primary_active = k.primary_active;
        k.button_primary_foreground = c(0xFFFFFFFF);
        k.button_danger = p.red;
        k.button_danger_hover = mix(p.red, c(0xFFFFFF1F));
        k.button_danger_active = mix(p.red, c(0x0000001F));
        k.button_danger_foreground = c(0xFFFFFFFF);

        k.danger = p.red;
        k.danger_hover = k.button_danger_hover;
        k.danger_active = k.button_danger_active;
        k.danger_foreground = c(0xFFFFFFFF);
        k.warning = p.orange;
        k.warning_foreground = c(0xFFFFFFFF);
        k.success = p.green;
        k.success_foreground = c(0xFFFFFFFF);
        k.info = p.accent;
        k.info_foreground = c(0xFFFFFFFF);
        k.link = p.accent;
        k.link_hover = p.accent.opacity(0.8);
        k.link_active = p.accent;

        k.sidebar = p.sidebar;
        k.sidebar_border = p.separator;
        k.sidebar_foreground = p.label;
        k.sidebar_accent = p.selection;
        k.sidebar_accent_foreground = p.label;
        k.list = clear;
        k.list_hover = p.hover;
        k.list_active = p.selection;
        k.list_active_border = clear;
        k.title_bar = clear;
        k.title_bar_border = clear;

        k.slider_bar = p.accent;
        k.slider_thumb = c(0xFFFFFFFF);
        k.switch = if p.dark { c(0xFFFFFF29) } else { c(0x00000024) };
        k.switch_thumb = c(0xFFFFFFFF);
        k.progress_bar = p.accent;
        k.scrollbar = clear;
        k.scrollbar_thumb = if p.dark { c(0xFFFFFF4D) } else { c(0x00000040) };
        k.scrollbar_thumb_hover = if p.dark { c(0xFFFFFF73) } else { c(0x00000066) };
        k.skeleton = p.fill;
    });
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

/// `color` with its alpha scaled by `a`.
pub fn alpha(color: Hsla, a: f32) -> Hsla {
    color.opacity(a)
}

/// An empty, stretchy area that drags the window (double-click zooms), for
/// the parts of a toolbar that hold no controls.
pub fn drag_area(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .h_full()
        .on_mouse_down(MouseButton::Left, |ev, window, _| {
            if ev.click_count >= 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
}

/// Small grey heading above a grouped card.
pub fn group_label(text: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .px_1()
        .pb_1()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.label2)
        .child(text.into())
}

/// Footnote under a grouped card.
pub fn group_note(text: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .px_1()
        .pt_1()
        .text_xs()
        .line_height(rems(1.5))
        .text_color(p.label2)
        .child(text.into())
}

/// A rounded "inset grouped" card; rows are separated by hairlines.
pub fn card(p: &Palette, rows: Vec<AnyElement>) -> Div {
    let n = rows.len();
    let mut col = v_flex()
        .rounded(px(10.))
        .bg(p.surface)
        .border_1()
        .border_color(if p.dark {
            alpha(p.separator, 0.6)
        } else {
            alpha(p.separator, 0.5)
        })
        .overflow_hidden();
    for (i, r) in rows.into_iter().enumerate() {
        col = col.child(r);
        if i + 1 < n {
            col = col.child(div().mx_3().h(px(1.)).bg(p.separator));
        }
    }
    col
}

/// One row of a grouped card: title (and optional subtitle) on the left,
/// controls on the right.
pub fn card_row(
    p: &Palette,
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    trailing: impl IntoElement,
) -> AnyElement {
    h_flex()
        .min_h(px(44.))
        .px_3()
        .py_2()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(1.))
                .child(div().text_sm().text_color(p.label).child(title.into()))
                .children(subtitle.map(|s| div().text_xs().text_color(p.label2).child(s))),
        )
        .child(trailing)
        .into_any_element()
}

/// macOS segmented control.
pub fn segmented(
    id: &'static str,
    items: &[&'static str],
    selected: usize,
    p: &Palette,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let on_select = Rc::new(on_select);
    let mut row = h_flex().p(px(2.)).gap(px(2.)).rounded(px(8.)).bg(p.fill);
    for (i, label) in items.iter().enumerate() {
        let active = i == selected;
        let f = on_select.clone();
        row = row.child(
            div()
                .id((id, i))
                .px_3()
                .py(px(3.))
                .min_w(px(64.))
                .flex()
                .justify_center()
                .rounded(px(6.))
                .text_sm()
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(p.raised)
                        .text_color(p.label)
                        .font_weight(FontWeight::MEDIUM)
                        .shadow(vec![BoxShadow {
                            color: hsla(0., 0., 0., if p.dark { 0.3 } else { 0.12 }),
                            offset: point(px(0.), px(1.)),
                            blur_radius: px(2.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                })
                .when(!active, |d| {
                    d.text_color(p.label2).hover(|s| s.text_color(p.label))
                })
                .child(*label)
                .on_click(move |_, window, cx| f(i, window, cx)),
        );
    }
    row
}

/// A capsule label.
pub fn capsule(text: impl Into<SharedString>, fg: Hsla, bg: Hsla) -> Div {
    div()
        .flex_none()
        .px(px(7.))
        .py(px(1.))
        .rounded_full()
        .bg(bg)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(text.into())
}
