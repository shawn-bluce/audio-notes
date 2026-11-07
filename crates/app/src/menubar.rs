//! The menu bar item (NSStatusItem): record/stop, live levels, open windows,
//! quit. Clicks are forwarded to GPUI through an async channel. A repeating
//! NSTimer in the common run-loop modes refreshes the title and levels, so
//! they keep moving while the menu is open (event-tracking mode), when GPUI's
//! own timers do not fire.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{
    NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer, ns_string,
};

/// What a menu click asks the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCommand {
    ToggleRecording,
    OpenMain,
    OpenHotwords,
    OpenSettings,
    Quit,
    /// The user confirmed quitting while recording.
    QuitConfirmed,
}

/// Live values the timer reads. Set by the app; read on the main thread.
pub type LiveProvider = Box<dyn Fn() -> LiveStatus + Send>;

#[derive(Debug, Clone, Copy, Default)]
pub struct LiveStatus {
    pub elapsed: Duration,
    /// 0..1
    pub mic: f32,
    /// 0..1
    pub system: f32,
}

pub struct Ivars {
    tx: async_channel::Sender<MenuCommand>,
    live: Arc<Mutex<Option<LiveProvider>>>,
    items: RefCell<Option<Items>>,
}

struct Items {
    status: Retained<NSStatusItem>,
    record: Retained<NSMenuItem>,
    mic: Retained<NSMenuItem>,
    system: Retained<NSMenuItem>,
    recording: bool,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop impl.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(toggleRecording:))]
        fn toggle_recording(&self, _sender: Option<&AnyObject>) {
            self.send(MenuCommand::ToggleRecording);
        }
        #[unsafe(method(openMain:))]
        fn open_main(&self, _sender: Option<&AnyObject>) {
            self.send(MenuCommand::OpenMain);
        }
        #[unsafe(method(openHotwords:))]
        fn open_hotwords(&self, _sender: Option<&AnyObject>) {
            self.send(MenuCommand::OpenHotwords);
        }
        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            self.send(MenuCommand::OpenSettings);
        }
        #[unsafe(method(quit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            self.send(MenuCommand::Quit);
        }
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: Option<&AnyObject>) {
            self.refresh();
        }
    }
);

impl MenuTarget {
    fn send(&self, cmd: MenuCommand) {
        let _ = self.ivars().tx.try_send(cmd);
    }

    fn refresh(&self) {
        let live = {
            let guard = self.ivars().live.lock().unwrap();
            guard.as_ref().map(|f| f())
        };
        let mut items = self.ivars().items.borrow_mut();
        let Some(items) = items.as_mut() else { return };
        let mtm = self.mtm();
        match live {
            Some(st) => {
                if !items.recording {
                    items.recording = true;
                    items.record.setTitle(ns_string!("停止录音"));
                    items.mic.setHidden(false);
                    items.system.setHidden(false);
                    if let Some(b) = items.status.button(mtm) {
                        b.setImage(None);
                    }
                }
                let secs = st.elapsed.as_secs();
                let title = if secs >= 3600 {
                    format!("● {}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
                } else {
                    format!("● {:02}:{:02}", secs / 60, secs % 60)
                };
                if let Some(b) = items.status.button(mtm) {
                    b.setTitle(&NSString::from_str(&title));
                }
                items
                    .mic
                    .setTitle(&NSString::from_str(&format!("麦克风    {}", bars(st.mic))));
                items.system.setTitle(&NSString::from_str(&format!(
                    "系统声音  {}",
                    bars(st.system)
                )));
            }
            None => {
                if items.recording {
                    items.recording = false;
                    items.record.setTitle(ns_string!("开始录音"));
                    items.mic.setHidden(true);
                    items.system.setHidden(true);
                    if let Some(b) = items.status.button(mtm) {
                        b.setTitle(ns_string!(""));
                        b.setImage(idle_image().as_deref());
                    }
                }
            }
        }
    }
}

/// `▮▮▮▯▯▯▯▯▯▯` for a 0..1 level.
pub fn bars(level: f32) -> String {
    const N: usize = 10;
    let on = ((level.clamp(0.0, 1.0) * N as f32).round() as usize).min(N);
    "▮".repeat(on) + &"▯".repeat(N - on)
}

fn idle_image() -> Option<Retained<NSImage>> {
    let img = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        ns_string!("waveform.circle"),
        Some(ns_string!("AudioNotes")),
    )?;
    img.setTemplate(true);
    Some(img)
}

/// Owns the status item. Keep it alive for the life of the app.
pub struct MenuBar {
    target: Retained<MenuTarget>,
    _timer: Retained<NSTimer>,
    live: Arc<Mutex<Option<LiveProvider>>>,
}

impl MenuBar {
    pub fn new(mtm: MainThreadMarker, tx: async_channel::Sender<MenuCommand>) -> MenuBar {
        let live: Arc<Mutex<Option<LiveProvider>>> = Arc::new(Mutex::new(None));
        let target = MenuTarget::alloc(mtm).set_ivars(Ivars {
            tx,
            live: live.clone(),
            items: RefCell::new(None),
        });
        let target: Retained<MenuTarget> = unsafe { msg_send![super(target), init] };

        let bar = NSStatusBar::systemStatusBar();
        let status = bar.statusItemWithLength(NSVariableStatusItemLength);
        if let Some(b) = status.button(mtm) {
            b.setImage(idle_image().as_deref());
        }
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);

        let add =
            |title: &str, action: Option<objc2::runtime::Sel>, key: &str| -> Retained<NSMenuItem> {
                let item = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(title),
                        action,
                        &NSString::from_str(key),
                    )
                };
                if action.is_some() {
                    unsafe { item.setTarget(Some(&target)) };
                } else {
                    item.setEnabled(false);
                }
                menu.addItem(&item);
                item
            };

        let record = add("开始录音", Some(sel!(toggleRecording:)), "");
        let mic = add("麦克风", None, "");
        let system = add("系统声音", None, "");
        mic.setHidden(true);
        system.setHidden(true);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("打开主窗口", Some(sel!(openMain:)), "");
        add("热词…", Some(sel!(openHotwords:)), "");
        add("设置…", Some(sel!(openSettings:)), ",");
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("退出 AudioNotes", Some(sel!(quit:)), "q");
        status.setMenu(Some(&menu));

        *target.ivars().items.borrow_mut() = Some(Items {
            status,
            record,
            mic,
            system,
            recording: false,
        });

        // Repeating timer in common modes (also fires while the menu is open).
        let timer: Retained<NSTimer> = unsafe {
            msg_send![
                NSTimer::class(),
                timerWithTimeInterval: 0.25f64,
                target: &*target,
                selector: sel!(tick:),
                userInfo: Option::<&AnyObject>::None,
                repeats: true
            ]
        };
        unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        MenuBar {
            target,
            _timer: timer,
            live,
        }
    }

    /// Diagnostics for self-tests: visibility and on-screen frame.
    pub fn describe(&self) -> String {
        let items = self.target.ivars().items.borrow();
        let Some(items) = items.as_ref() else {
            return "no items".into();
        };
        let mtm = self.target.mtm();
        let visible = items.status.isVisible();
        let frame = items
            .status
            .button(mtm)
            .and_then(|b| b.window())
            .map(|w| format!("{:?}", w.frame()))
            .unwrap_or_else(|| "no window".into());
        let title = items
            .status
            .button(mtm)
            .map(|b| b.title().to_string())
            .unwrap_or_default();
        format!(
            "visible={visible} frame={frame} title={title:?} record={:?} mic={:?} system={:?}",
            items.record.title().to_string(),
            items.mic.title().to_string(),
            items.system.title().to_string()
        )
    }

    /// Shows the recording state; `None` returns to idle.
    pub fn set_live(&self, provider: Option<LiveProvider>) {
        *self.live.lock().unwrap() = provider;
        self.target.refresh();
    }
}
