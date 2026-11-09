//! Settings: API keys (Keychain, this Mac only), synced preferences and the
//! notification permission.

use an_core::SummaryTemplate;
use an_store::{EFFORTS, Settings};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::keychain::KeyKind;
use crate::notify::{AuthStatus, Notifier};
use crate::state::{NoticeKind, model};
use crate::ui::actions::{lib_write, notice};
use crate::ui::style;

pub struct SettingsView {
    asr_key: Entity<InputState>,
    llm_key: Entity<InputState>,
    model_input: Entity<InputState>,
    /// The user typed in the model field since it was last loaded/saved.
    model_dirty: bool,
    /// Model name last loaded into the field.
    loaded_model: String,
    _subs: Vec<Subscription>,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> SettingsView {
        let asr_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("未填写")
        });
        let llm_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("未填写")
        });
        let model_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(an_store::DEFAULT_MODEL));
        let subs = vec![
            cx.subscribe_in(&asr_key, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_key(KeyKind::Asr, cx);
                }
            }),
            cx.subscribe_in(&llm_key, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_key(KeyKind::DeepSeek, cx);
                }
            }),
            cx.subscribe_in(
                &model_input,
                window,
                |this, _, ev: &InputEvent, _, cx| match ev {
                    InputEvent::PressEnter { .. } | InputEvent::Blur => this.save_model(cx),
                    _ => {}
                },
            ),
            cx.observe(&model(cx), |_, _, cx| cx.notify()),
            // The permission may have been changed in System Settings.
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    cx.global::<Notifier>().refresh_status();
                }
            }),
        ];
        let mut this = SettingsView {
            asr_key,
            llm_key,
            model_input,
            model_dirty: false,
            loaded_model: String::new(),
            _subs: subs,
        };
        this.refresh(window, cx);
        this
    }

    /// Reloads field values from the Keychain and the library.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let m = model(cx).read(cx);
        let asr = m.keys.get(KeyKind::Asr).unwrap_or_default();
        let llm = m.keys.get(KeyKind::DeepSeek).unwrap_or_default();
        let settings = m.library().map(|l| l.settings()).unwrap_or_default();
        self.asr_key
            .update(cx, |s, cx| s.set_value(asr, window, cx));
        self.llm_key
            .update(cx, |s, cx| s.set_value(llm, window, cx));
        self.model_input
            .update(cx, |s, cx| s.set_value(settings.model.clone(), window, cx));
        cx.global::<Notifier>().refresh_status();
        cx.notify();
    }

    fn input_for(&self, k: KeyKind) -> &Entity<InputState> {
        match k {
            KeyKind::Asr => &self.asr_key,
            KeyKind::DeepSeek => &self.llm_key,
        }
    }

    fn save_key(&mut self, k: KeyKind, cx: &mut Context<Self>) {
        let v = self.input_for(k).read(cx).value().to_string();
        let keys = model(cx).read(cx).keys.clone();
        match keys.set(k, &v) {
            Ok(()) if v.trim().is_empty() => notice(
                cx,
                NoticeKind::Success,
                format!("已清除 {} API Key", k.label()),
            ),
            Ok(()) => notice(
                cx,
                NoticeKind::Success,
                format!("已保存 {} API Key 到钥匙串", k.label()),
            ),
            Err(e) => notice(cx, NoticeKind::Error, e),
        }
        if let Some(p) = &model(cx).read(cx).pipeline {
            p.wake();
        }
        model(cx).update(cx, |_, cx| cx.notify());
    }

    fn clear_key(&mut self, k: KeyKind, window: &mut Window, cx: &mut Context<Self>) {
        self.input_for(k)
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.save_key(k, cx);
    }

    fn update_settings(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Settings) + Send + 'static,
    ) {
        lib_write(cx, "保存设置", move |lib| lib.update_settings(f));
    }

    /// The notification permission row.
    fn notify_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = style::pal(cx);
        let status = cx.global::<Notifier>().status();
        let (capsule, note) = match status {
            AuthStatus::Authorized => (
                style::capsule("已允许", p.green, style::alpha(p.green, 0.15)),
                "语音识别和 AI 总结在这台 Mac 上完成或失败时通知你。可以在系统设置里调整样式或关闭。",
            ),
            AuthStatus::Denied => (
                style::capsule("未允许", p.orange, p.orange_soft),
                "通知被关闭了。想在处理完成时收到通知，请在系统设置里允许 AudioNotes 发送通知。",
            ),
            AuthStatus::NotDetermined => (
                style::capsule("尚未询问", p.label2, p.fill),
                "第一次开始语音识别或 AI 总结时会询问是否允许通知。",
            ),
            AuthStatus::Unknown => (style::capsule("读取中…", p.label2, p.fill), ""),
            AuthStatus::Unsupported => (
                style::capsule("开发版不支持", p.label2, p.fill),
                "从终端运行的开发版没有应用标识，系统不允许它发送通知（只写入日志）。",
            ),
        };
        let trailing = h_flex().gap_2().child(capsule).when(
            matches!(status, AuthStatus::Denied | AuthStatus::Authorized),
            |row| {
                row.child(
                    Button::new("open-notify-settings")
                        .small()
                        .label("打开系统设置")
                        .on_click(|_, _, cx| cx.global::<Notifier>().open_system_settings()),
                )
            },
        );
        style::card_row(
            &p,
            "处理完成时通知",
            (!note.is_empty()).then(|| note.into()),
            trailing,
        )
        .into_any_element()
    }

    fn save_model(&mut self, cx: &mut Context<Self>) {
        if !self.model_dirty {
            return;
        }
        self.model_dirty = false;
        let v = self.model_input.read(cx).value().trim().to_string();
        let v = if v.is_empty() {
            an_store::DEFAULT_MODEL.to_string()
        } else {
            v
        };
        if v.chars().count() > 100 || v.chars().any(char::is_control) {
            notice(cx, NoticeKind::Error, "模型名不合法");
            return;
        }
        if v == self.loaded_model {
            return;
        }
        self.loaded_model = v.clone();
        self.update_settings(cx, move |s| s.model = v);
    }

    fn key_row(&self, k: KeyKind, cx: &mut Context<Self>) -> AnyElement {
        let p = style::pal(cx);
        let has = model(cx).read(cx).keys.has(k);
        v_flex()
            .px_3()
            .py_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(p.label)
                            .child(format!("{} API Key", k.label())),
                    )
                    .child(if has {
                        style::capsule("已保存在钥匙串", p.green, style::alpha(p.green, 0.15))
                    } else {
                        style::capsule("未填写", p.label2, p.fill)
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(self.input_for(k)).small().mask_toggle()),
                    )
                    .child(
                        Button::new(SharedString::from(format!("save-{}", k.account())))
                            .small()
                            .primary()
                            .label("保存")
                            .on_click(cx.listener(move |this, _, _, cx| this.save_key(k, cx))),
                    )
                    .child(
                        Button::new(SharedString::from(format!("clear-{}", k.account())))
                            .small()
                            .label("清除")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.clear_key(k, window, cx)
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = style::pal(cx);
        let m = model(cx).read(cx);
        let settings = m.library().map(|l| l.settings()).unwrap_or_default();
        let lib_path = m.library().map(|l| l.paths().root.clone());
        let device = m.device.clone();

        let effort_ix = EFFORTS
            .iter()
            .position(|e| *e == settings.effort)
            .unwrap_or(0);
        let view = cx.entity().downgrade();
        let effort = style::segmented("effort", &EFFORTS, effort_ix, &p, move |ix, _, cx| {
            let e = EFFORTS[ix].to_string();
            view.update(cx, |this, cx| {
                this.update_settings(cx, move |s| s.effort = e)
            })
            .ok();
        });

        let template_ix = SummaryTemplate::ALL
            .iter()
            .position(|t| t.id() == settings.default_template)
            .unwrap_or(0);
        let view = cx.entity().downgrade();
        let template = style::segmented(
            "default-template",
            &SummaryTemplate::ALL.map(SummaryTemplate::name),
            template_ix,
            &p,
            move |ix, _, cx| {
                let t = SummaryTemplate::ALL[ix].id().to_string();
                view.update(cx, |this, cx| {
                    this.update_settings(cx, move |s| s.default_template = t)
                })
                .ok();
            },
        );

        let keys = style::card(
            &p,
            vec![
                self.key_row(KeyKind::Asr, cx),
                self.key_row(KeyKind::DeepSeek, cx),
            ],
        );
        let auto = style::card(
            &p,
            vec![
                style::card_row(
                    &p,
                    "保存或导入后自动语音识别",
                    None,
                    Switch::new("auto-asr")
                        .checked(settings.auto_transcribe)
                        .on_change(cx.listener(|this, v: &bool, _, cx| {
                            let v = *v;
                            if v {
                                cx.global::<Notifier>().ensure_authorized();
                            }
                            this.update_settings(cx, move |s| s.auto_transcribe = v);
                        })),
                ),
                style::card_row(
                    &p,
                    "识别完成后自动 AI 总结",
                    None,
                    Switch::new("auto-sum")
                        .checked(settings.auto_summarize)
                        .on_change(cx.listener(|this, v: &bool, _, cx| {
                            let v = *v;
                            if v {
                                cx.global::<Notifier>().ensure_authorized();
                            }
                            this.update_settings(cx, move |s| s.auto_summarize = v);
                        })),
                ),
            ],
        );
        let ai = style::card(
            &p,
            vec![
                style::card_row(
                    &p,
                    "DeepSeek 模型",
                    None,
                    div()
                        .w(px(220.))
                        .child(Input::new(&self.model_input).small()),
                ),
                style::card_row(&p, "推理强度", None, effort),
                style::card_row(
                    &p,
                    "默认模板",
                    Some("自动总结和没有选过模板的录音使用它".into()),
                    template,
                ),
            ],
        );
        let notify = style::card(&p, vec![self.notify_row(cx)]);
        let path_text = lib_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "不可用".into());
        let library = style::card(
            &p,
            vec![
                style::card_row(
                    &p,
                    "资料库位置",
                    Some(path_text.into()),
                    h_flex().children(lib_path.map(|lp| {
                        Button::new("reveal-lib")
                            .small()
                            .label("在 Finder 中显示")
                            .on_click(move |_, _, cx| cx.reveal_path(&lp))
                    })),
                ),
                style::card_row(
                    &p,
                    "本机",
                    None,
                    div()
                        .text_sm()
                        .text_color(p.label2)
                        .child(device.map(|d| d.name).unwrap_or_else(|| "未知".into())),
                ),
                style::card_row(
                    &p,
                    "日志",
                    Some("~/Library/Logs/AudioNotes/app.log".into()),
                    Button::new("reveal-logs")
                        .small()
                        .label("打开")
                        .on_click(|_, _, cx| {
                            cx.reveal_path(&crate::logging::log_dir().join("app.log"))
                        }),
                ),
            ],
        );

        div().id("settings").size_full().overflow_y_scroll().child(
            v_flex()
                .w_full()
                .max_w(px(680.))
                .mx_auto()
                .px_10()
                .pt_1()
                .pb_10()
                .gap_6()
                .child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::BOLD)
                        .child("设置"),
                )
                .child(
                    v_flex()
                        .child(style::group_label("API Key（仅本机）", &p))
                        .child(keys)
                        .child(style::group_note(
                            "Key 保存在这台 Mac 的钥匙串里，不会写进 iCloud 资料库。每台 Mac 需要各自填写。",
                            &p,
                        )),
                )
                .child(
                    v_flex()
                        .child(style::group_label("自动化", &p))
                        .child(auto)
                        .child(style::group_note(
                            "所有 Mac 共用这两个开关；只在保存或导入这条录音的那台 Mac 上自动执行。",
                            &p,
                        )),
                )
                .child(
                    v_flex()
                        .child(style::group_label("AI 总结", &p))
                        .child(ai)
                        .child(style::group_note("所有 Mac 共用。", &p)),
                )
                .child(
                    v_flex()
                        .child(style::group_label("通知（仅本机）", &p))
                        .child(notify),
                )
                .child(
                    v_flex()
                        .child(style::group_label("资料库", &p))
                        .child(library),
                ),
        )
    }
}
