mod menubar;

use gpui_kit::component::button::*;
use gpui_kit::*;
use menubar::{MenuBar, MenuCommand};

struct Hello {
    count: usize,
}

impl Render for Hello {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .child(format!("点击次数 {}", self.count))
            .child(Button::new("ok").primary().label("点我").on_click(cx.listener(|this, _, _, cx| {
                this.count += 1;
                cx.notify();
            })))
    }
}

struct Bar(#[allow(dead_code)] MenuBar);
impl Global for Bar {}

fn open_main(cx: &mut App) {
    if let Some(w) = cx.windows().first().cloned() {
        let _ = w.update(cx, |_, window, _| window.activate_window());
        cx.activate(true);
        return;
    }
    cx.set_activation_policy(ActivationPolicy::Regular);
    gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello { count: 0 }))
        .expect("failed to open window");
    cx.activate(true);
}

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        let (tx, rx) = async_channel::unbounded();
        let tx_test = tx.clone();
        let mtm = objc2::MainThreadMarker::new().expect("main thread");
        cx.set_global(Bar(MenuBar::new(mtm, tx)));
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.set_activation_policy(ActivationPolicy::Accessory);
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            while let Ok(cmd) = rx.recv().await {
                let _ = cx.update(|cx| match cmd {
                    MenuCommand::Quit => cx.quit(),
                    _ => open_main(cx),
                });
            }
        })
        .detach();
        open_main(cx);
        if std::env::var("AN_SELFTEST").is_ok() {
            let tx2 = tx_test.clone();
            cx.spawn(async move |cx| {
                let policy = || {
                    let mtm = objc2::MainThreadMarker::new().unwrap();
                    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
                    app.activationPolicy().0
                };
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let _ = cx.update(|cx| eprintln!("SELFTEST windows={} policy={} status={}", cx.windows().len(), policy(), cx.global::<Bar>().0.describe()));
                let _ = cx.update(|cx| {
                    for w in cx.windows() { let _ = w.update(cx, |_, window, _| window.remove_window()); }
                });
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let _ = cx.update(|cx| eprintln!("SELFTEST after close windows={} policy={}", cx.windows().len(), policy()));
                let _ = tx2.try_send(MenuCommand::OpenMain);
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let _ = cx.update(|cx| eprintln!("SELFTEST after menu open windows={} policy={}", cx.windows().len(), policy()));
                let _ = tx2.try_send(MenuCommand::Quit);
            }).detach();
        }
    });
}
