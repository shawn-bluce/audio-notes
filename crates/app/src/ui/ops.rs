//! Recording operations shared by the detail view and the list's context
//! menu: (re)run transcription, the summary dialog, delete.

use std::cell::Cell;
use std::rc::Rc;

use an_core::SummaryTemplate;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::notify::Notifier;
use crate::state::{NoticeKind, model};
use crate::ui::actions::{lib_write, notice};
use crate::ui::player::player;
use crate::ui::style::{pal, segmented};

/// Starts transcription; asks first when it would replace existing results.
pub fn run_transcription(id: &str, window: &mut Window, cx: &mut App) {
    let Some(rec) = model(cx).read(cx).get(id) else {
        return;
    };
    let has_results = rec.transcript.is_some() || rec.summary.is_some();
    let id = id.to_string();
    let go = move |cx: &mut App| {
        let Some(p) = model(cx).read(cx).pipeline.clone() else {
            return;
        };
        match p.run_transcription(&id) {
            Ok(()) => cx.global::<Notifier>().ensure_authorized(),
            Err(e) => notice(cx, NoticeKind::Error, e),
        }
    };
    if has_results {
        window.open_alert_dialog(cx, move |a, _, cx| {
            let a = a.bg(cx.theme().popover);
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

/// Asks for the template and the optional background note, then starts
/// the summary.
pub fn open_summary_dialog(id: &str, window: &mut Window, cx: &mut App) {
    let Some(rec) = model(cx).read(cx).get(id) else {
        return;
    };
    let default = model(cx)
        .read(cx)
        .library()
        .map(|l| l.settings().default_template.clone())
        .unwrap_or_default();
    let chosen = Rc::new(Cell::new(an_core::template::resolve(
        &rec.meta.summary_template,
        &default,
    )));
    let ctx_input = cx.new(|cx| {
        TextareaState::new(window, cx).rows(5).placeholder(
            "例如：产品周会，讨论鲲穹项目的 Q4 预算。参与者：老张（产品）、小李（研发）",
        )
    });
    ctx_input.update(cx, |s, cx| {
        s.set_value(rec.meta.summary_context.clone(), window, cx)
    });
    let id = id.to_string();
    let submit = {
        let ctx_input = ctx_input.clone();
        let chosen = chosen.clone();
        move |window: &mut Window, cx: &mut App| -> bool {
            let text = ctx_input.read(cx).value().to_string();
            let Some(p) = model(cx).read(cx).pipeline.clone() else {
                return true;
            };
            match p.run_summary(&id, &text, chosen.get()) {
                Ok(()) => {
                    cx.global::<Notifier>().ensure_authorized();
                    true
                }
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
    {
        let submit = submit.clone();
        // Lives as long as the input (dropped with the dialog).
        window
            .subscribe(&ctx_input, cx, move |_, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter {
                    secondary: true, ..
                } = ev
                    && submit(window, cx)
                {
                    window.close_dialog(cx);
                }
            })
            .detach();
    }
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            ctx_input.update(cx, |s, cx| s.focus(window, cx));
        }
        let len = ctx_input.read(cx).value().chars().count();
        let submit = submit.clone();
        let p = pal(cx);
        let current = chosen.get();
        let selected = SummaryTemplate::ALL
            .iter()
            .position(|t| *t == current)
            .unwrap_or(0);
        let names = SummaryTemplate::ALL.map(SummaryTemplate::name);
        let pick = chosen.clone();
        dialog
            .bg(cx.theme().popover)
            .title("这个录音是什么内容？")
            .width(px(520.))
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("总结模板"))
                            .child(segmented("summary-template", &names, selected, &p, move |i, window, _| {
                                pick.set(SummaryTemplate::ALL[i]);
                                window.refresh();
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .pb_2()
                            .child(current.description()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("背景说明，可选。说明场合、参与者、项目和术语，帮助 AI 理解语境、纠正人名。不会被当作录音内容复述。"),
                    )
                    .child(Textarea::new(&ctx_input).h(px(130.)))
                    .child(
                        h_flex()
                            .text_xs()
                            .text_color(if len > 1000 {
                                cx.theme().danger
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(format!("{len} / 1000"))
                            .child(div().flex_1())
                            .child("⌘↩ 开始总结"),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(DialogClose::new().trigger(|b| b.label("取消")))
                    .child(
                        DialogAction::new()
                            .child(Button::new("go").primary().label("开始总结")),
                    ),
            )
            .on_ok(move |_, window, cx| submit(window, cx))
    });
}

/// Confirms, then deletes the recording on every Mac.
pub fn confirm_delete(id: &str, window: &mut Window, cx: &mut App) {
    let Some(rec) = model(cx).read(cx).get(id) else {
        return;
    };
    let active = rec.job.transcription.state.is_active() || rec.job.summary.state.is_active();
    let desc = if active {
        "录音文件、转写、总结和校对都会被删除，所有 Mac 上都会消失。这条录音有正在进行的任务，删除后该任务会被放弃。"
    } else {
        "录音文件、转写、总结和校对都会被删除，所有 Mac 上都会消失。"
    };
    let id = id.to_string();
    let title = rec.meta.title.clone();
    window.open_alert_dialog(cx, move |a, _, cx| {
        let a = a.bg(cx.theme().popover);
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
