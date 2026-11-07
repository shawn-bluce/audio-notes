//! Settings: API keys (Keychain, this Mac only) and synced preferences.

use an_store::{EFFORTS, Settings};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::keychain::KeyKind;
use crate::state::{NoticeKind, model};
use crate::ui::actions::{lib_write, notice};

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
        let th = cx.theme().clone();
        let has = model(cx).read(cx).keys.has(k);
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .w(px(140.))
                            .child(format!("{} API Key", k.label())),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if has { th.success } else { th.muted_foreground })
                            .child(if has {
                                "已保存在钥匙串"
                            } else {
                                "未填写"
                            }),
                    ),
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
                            .ghost()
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
        let th = cx.theme().clone();
        let m = model(cx).read(cx);
        let settings = m.library().map(|l| l.settings()).unwrap_or_default();
        let lib_path = m.library().map(|l| l.paths().root.clone());
        let device = m.device.clone();
        let section = |title: &str| {
            div()
                .mt_4()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string())
        };
        let note = |text: &str| {
            div()
                .text_xs()
                .text_color(th.muted_foreground)
                .child(text.to_string())
        };

        let effort_buttons = h_flex().gap_1().children(EFFORTS.iter().map(|e| {
            let e2 = e.to_string();
            let b = Button::new(SharedString::from(format!("effort-{e}")))
                .xsmall()
                .label(*e);
            let b = if settings.effort == *e {
                b.primary()
            } else {
                b.outline()
            };
            b.on_click(cx.listener(move |this, _, _, cx| {
                let e3 = e2.clone();
                this.update_settings(cx, move |s| s.effort = e3);
            }))
        }));

        v_flex()
            .id("settings")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_3()
            .max_w(px(720.))
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("设置"),
            )
            .child(section("API Key（仅本机）"))
            .child(note(
                "Key 保存在这台 Mac 的钥匙串里，不会写进 iCloud 资料库。每台 Mac 需要各自填写。",
            ))
            .child(self.key_row(KeyKind::Asr, cx))
            .child(self.key_row(KeyKind::DeepSeek, cx))
            .child(section("自动化（所有 Mac 共用）"))
            .child(note("只在保存或导入这条录音的那台 Mac 上自动执行。"))
            .child(
                Switch::new("auto-asr")
                    .checked(settings.auto_transcribe)
                    .label("保存或导入后自动语音识别")
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        let v = *v;
                        this.update_settings(cx, move |s| s.auto_transcribe = v);
                    })),
            )
            .child(
                Switch::new("auto-sum")
                    .checked(settings.auto_summarize)
                    .label("识别完成后自动 AI 总结")
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        let v = *v;
                        this.update_settings(cx, move |s| s.auto_summarize = v);
                    })),
            )
            .child(section("AI 总结（所有 Mac 共用）"))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_sm().w(px(140.)).child("DeepSeek 模型"))
                    .child(
                        div()
                            .w(px(240.))
                            .child(Input::new(&self.model_input).small()),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_sm().w(px(140.)).child("推理强度"))
                    .child(effort_buttons),
            )
            .child(section("资料库"))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().text_sm().flex_1().min_w_0().truncate().child(
                            lib_path
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| "不可用".into()),
                        ),
                    )
                    .children(lib_path.map(|p| {
                        Button::new("reveal-lib")
                            .small()
                            .ghost()
                            .label("在 Finder 中显示")
                            .on_click(move |_, _, cx| cx.reveal_path(&p))
                    })),
            )
            .children(device.map(|d| note(&format!("本机：{}", d.name))))
            .child(
                h_flex()
                    .gap_2()
                    .child(note("日志：~/Library/Logs/AudioNotes/app.log"))
                    .child(
                        Button::new("reveal-logs")
                            .xsmall()
                            .ghost()
                            .label("打开")
                            .on_click(|_, _, cx| {
                                cx.reveal_path(&crate::logging::log_dir().join("app.log"))
                            }),
                    ),
            )
    }
}
