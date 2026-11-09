//! AudioNotes: menu bar recorder + transcription + AI notes.

mod debug;
mod keychain;
mod logging;
mod menubar;
mod notify;
mod pipeline_glue;
mod player;
mod probe;
mod state;
mod ui;

use gpui_kit::*;
use menubar::{MenuBar, MenuCommand};
use state::{AppModel, GlobalModel, NoticeKind, model};
use ui::main_view::{MainView, Page};
use ui::player::{GlobalPlayer, PlayerModel};

gpui_kit::actions!(
    audio_notes,
    [
        FocusSearch,
        SaveHotwords,
        OpenSettings,
        OpenHotwords,
        CloseWindow,
        Quit,
        ToggleRecording,
        Import
    ]
);

struct Bar(MenuBar);
impl Global for Bar {}

#[derive(Default)]
struct MainWindow(Option<(AnyWindowHandle, Entity<MainView>)>);
impl Global for MainWindow {}

/// The main window's view, when the window is open.
pub fn main_view(cx: &App) -> Option<Entity<MainView>> {
    cx.try_global::<MainWindow>()
        .and_then(|w| w.0.as_ref().map(|(_, v)| v.clone()))
}

/// Updates the menu bar's live recording display.
pub fn set_menubar_live(provider: Option<menubar::LiveProvider>, cx: &mut App) {
    if let Some(bar) = cx.try_global::<Bar>() {
        bar.0.set_live(provider);
    }
}

fn open_main(cx: &mut App, page: Option<Page>) {
    if let Some((handle, view)) = cx.global::<MainWindow>().0.clone() {
        let ok = handle
            .update(cx, |_, window, cx| {
                window.activate_window();
                if let Some(p) = page {
                    view.update(cx, |v, cx| v.show_page(p, window, cx));
                }
            })
            .is_ok();
        if ok {
            cx.activate(true);
            return;
        }
    }
    cx.set_activation_policy(ActivationPolicy::Regular);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::centered(size(px(1120.), px(740.)), cx)),
        window_min_size: Some(size(px(780.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some("AudioNotes".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(
                px(ui::style::TRAFFIC_LIGHTS.0),
                px(ui::style::TRAFFIC_LIGHTS.1),
            )),
        }),
        window_background: WindowBackgroundAppearance::Blurred,
        ..Default::default()
    };
    let opened = gpui_kit::open_window(opts, cx, |window, cx| {
        ui::style::apply_theme(Some(window), cx);
        window
            .observe_window_appearance(|w, cx| ui::style::apply_theme(Some(w), cx))
            .detach();
        cx.new(|cx| {
            let mut v = MainView::new(window, cx);
            if let Some(p) = page {
                v.show_page(p, window, cx);
            }
            v
        })
    });
    match opened {
        Ok((handle, view)) => {
            cx.set_global(MainWindow(Some((handle, view))));
            cx.activate(true);
        }
        Err(e) => log::error!("cannot open window: {e:#}"),
    }
}

/// Quits; while recording, asks first and saves before quitting.
fn request_quit(cx: &mut App) {
    let m = model(cx).read(cx);
    if !m.has_unsaved_audio() {
        cx.quit();
        return;
    }
    if !m.is_recording() {
        // Starting/stopping/saving: just finish saving, then quit.
        model(cx).update(cx, |m, cx| m.quit_when_saved(cx));
        return;
    }
    // Run the modal alert outside of any GPUI callback (a nested run loop
    // inside one could re-enter GPUI); the answer comes back as a command.
    let tx = cx.global::<MenuTx>().0.clone();
    dispatch2::DispatchQueue::main().exec_async(move || {
        if confirm_native(
            "正在录音，要停止并退出吗？",
            "录音会先保存进资料库，然后 AudioNotes 退出。",
            "停止录音并退出",
        ) {
            let _ = tx.try_send(MenuCommand::QuitConfirmed);
        }
    });
}

struct MenuTx(async_channel::Sender<MenuCommand>);
impl Global for MenuTx {}

/// A modal NSAlert (works without any window). Returns true for OK.
fn confirm_native(title: &str, text: &str, ok: &str) -> bool {
    use objc2_app_kit::NSAlert;
    use objc2_foundation::NSString;
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return false;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(text));
    alert.addButtonWithTitle(&NSString::from_str(ok));
    alert.addButtonWithTitle(&NSString::from_str("取消"));
    alert.runModal() == 1000 // NSAlertFirstButtonReturn
}

fn handle_menu(cmd: MenuCommand, cx: &mut App) {
    match cmd {
        MenuCommand::ToggleRecording => model(cx).update(cx, |m, cx| m.toggle_recording(cx)),
        MenuCommand::OpenMain => open_main(cx, None),
        MenuCommand::OpenHotwords => open_main(cx, Some(Page::Hotwords)),
        MenuCommand::OpenSettings => open_main(cx, Some(Page::Settings)),
        MenuCommand::Quit => request_quit(cx),
        MenuCommand::QuitConfirmed => model(cx).update(cx, |m, cx| m.quit_when_saved(cx)),
    }
}

/// Whether the user is looking at recording `id` right now: the main window
/// is frontmost and shows it.
fn is_viewing(id: &str, cx: &mut App) -> bool {
    let Some((h, v)) = cx.global::<MainWindow>().0.clone() else {
        return false;
    };
    h.update(cx, |_, window, cx| {
        window.is_window_active() && v.read(cx).showing() == Some(id)
    })
    .unwrap_or(false)
}

/// A stage run ended on this Mac: notify, unless the user is looking at
/// that recording (the view already shows the new state).
pub fn notify_stage_end(ev: &an_pipeline::StageEvent, cx: &mut App) {
    let (stage, target, body) = notify::content(ev);
    if is_viewing(&ev.id, cx) {
        log::info!("notification for {} {stage} skipped: being viewed", ev.id);
        return;
    }
    // Committed before the event was sent, so this is the new title.
    let Some(title) = model(cx).read(cx).get(&ev.id).map(|r| r.meta.title.clone()) else {
        return;
    };
    cx.global::<notify::Notifier>()
        .post(&ev.id, stage, target, &title, &body);
}

/// A notification was clicked, or the notification permission changed.
fn handle_notify(ev: notify::NotifyEvent, cx: &mut App) {
    match ev {
        notify::NotifyEvent::StatusChanged => cx.refresh_windows(),
        notify::NotifyEvent::Opened { recording, target } => {
            open_main(cx, None);
            let exists = model(cx)
                .read(cx)
                .library()
                .is_some_and(|l| l.get(&recording).is_some());
            if !exists {
                return;
            }
            let tab = match target {
                notify::Target::Summary => Some(ui::detail::DetailTab::Summary),
                notify::Target::Transcript => Some(ui::detail::DetailTab::Transcript),
                notify::Target::Stage => None,
            };
            if let Some((h, v)) = cx.global::<MainWindow>().0.clone() {
                let _ = h.update(cx, |_, window, cx| {
                    v.update(cx, |v, cx| v.select(&recording, tab, window, cx))
                });
            }
        }
    }
}

fn main() {
    logging::init();
    log::info!("AudioNotes {} starting", env!("CARGO_PKG_VERSION"));
    let app = gpui_kit::application().with_assets(ui::icons::AppAssets);
    app.on_reopen(|cx| open_main(cx, None));
    app.run(|cx| {
        gpui_kit::init(cx);
        cx.set_global(MainWindow::default());

        cx.bind_keys([
            KeyBinding::new("cmd-k", FocusSearch, None),
            KeyBinding::new("cmd-s", SaveHotwords, None),
            KeyBinding::new("cmd-,", OpenSettings, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-shift-r", ToggleRecording, None),
            KeyBinding::new("cmd-o", Import, None),
        ]);
        // Global handlers run while the dispatching window is checked out, so
        // anything that updates windows is deferred until dispatch is done.
        cx.on_action(|_: &Quit, cx| cx.defer(request_quit));
        cx.on_action(|_: &OpenSettings, cx| cx.defer(|cx| open_main(cx, Some(Page::Settings))));
        cx.on_action(|_: &OpenHotwords, cx| cx.defer(|cx| open_main(cx, Some(Page::Hotwords))));
        cx.on_action(|_: &ToggleRecording, cx| {
            model(cx).update(cx, |m, cx| m.toggle_recording(cx))
        });
        cx.on_action(|_: &Import, cx| ui::actions::prompt_import(cx));
        cx.on_action(|_: &FocusSearch, cx| {
            cx.defer(|cx| {
                if let Some(v) = main_view(cx)
                    && let Some((h, _)) = cx.global::<MainWindow>().0.clone()
                {
                    let _ = h.update(cx, |_, window, cx| {
                        v.update(cx, |v, cx| v.focus_search(window, cx))
                    });
                }
            })
        });
        cx.on_action(|_: &CloseWindow, cx| {
            if let Some((h, _)) = cx.global::<MainWindow>().0.clone() {
                cx.defer(move |cx| {
                    let _ = h.update(cx, |_, window, _| window.remove_window());
                });
            }
        });
        {
            use gpui_kit::component::input as ci;
            cx.set_menus([
                Menu::new("AudioNotes").items([
                    MenuItem::action("设置…", OpenSettings),
                    MenuItem::action("热词…", OpenHotwords),
                    MenuItem::separator(),
                    MenuItem::action("退出 AudioNotes", Quit),
                ]),
                Menu::new("文件").items([
                    MenuItem::action("开始/停止录音", ToggleRecording),
                    MenuItem::action("导入音频…", Import),
                    MenuItem::separator(),
                    MenuItem::action("搜索", FocusSearch),
                    MenuItem::action("关闭窗口", CloseWindow),
                ]),
                Menu::new("编辑").items([
                    MenuItem::os_action("撤销", ci::Undo, OsAction::Undo),
                    MenuItem::os_action("重做", ci::Redo, OsAction::Redo),
                    MenuItem::separator(),
                    MenuItem::os_action("剪切", ci::Cut, OsAction::Cut),
                    MenuItem::os_action("拷贝", ci::Copy, OsAction::Copy),
                    MenuItem::os_action("粘贴", ci::Paste, OsAction::Paste),
                    MenuItem::os_action("全选", ci::SelectAll, OsAction::SelectAll),
                ]),
            ]);
        }

        let m = cx.new(AppModel::new);
        cx.set_global(GlobalModel(m.clone()));
        let p = cx.new(|_| PlayerModel::new());
        cx.set_global(GlobalPlayer(p));

        // Errors raised while no window is open bring the window up.
        cx.observe(&m, |m, cx| {
            let has_error = m
                .read(cx)
                .notices
                .iter()
                .any(|n| n.kind == NoticeKind::Error);
            if has_error && main_view(cx).is_none() {
                open_main(cx, None);
            }
        })
        .detach();
        cx.subscribe(&m, |_, _: &state::ModelEvent, cx| {
            if main_view(cx).is_none() {
                open_main(cx, None);
            }
        })
        .detach();

        let (tx, rx) = async_channel::unbounded();
        let mtm = objc2::MainThreadMarker::new().expect("main thread");
        cx.set_global(MenuTx(tx.clone()));
        cx.set_global(Bar(MenuBar::new(mtm, tx)));
        cx.spawn(async move |cx| {
            while let Ok(cmd) = rx.recv().await {
                cx.update(|cx| handle_menu(cmd, cx));
            }
        })
        .detach();

        let (notifier, notify_rx) = notify::Notifier::new();
        cx.set_global(notifier);
        cx.spawn(async move |cx| {
            while let Ok(ev) = notify_rx.recv().await {
                cx.update(|cx| handle_notify(ev, cx));
            }
        })
        .detach();

        cx.on_window_closed(|cx, id| {
            let gone = cx
                .global::<MainWindow>()
                .0
                .as_ref()
                .is_some_and(|(h, _)| h.window_id() == id);
            if gone {
                cx.set_global(MainWindow(None));
            }
            if cx.windows().is_empty() {
                cx.set_activation_policy(ActivationPolicy::Accessory);
            }
        })
        .detach();

        // Save an ongoing recording if the app is quit some other way.
        cx.on_app_quit(|cx| {
            let m = model(cx);
            let handle = match &m.read(cx).rec {
                state::RecState::Recording(h) => h.lock().ok().and_then(|mut g| g.take()),
                _ => None,
            };
            let lib = m.read(cx).library().cloned();
            async move {
                if let Some(h) = handle {
                    log::info!("quitting while recording: stopping and saving");
                    // A failed stop keeps the journal; an M4A that can't be
                    // moved now is picked up on the next launch.
                    match h.stop() {
                        Ok(Some(saved)) => match lib {
                            Some(lib) => match state::ingest_blocking(&lib, &saved) {
                                Ok(id) => log::info!("saved {id} before quitting"),
                                Err(e) => log::warn!("ingest at quit failed: {e}"),
                            },
                            None => {
                                log::warn!("no library at quit; {} kept", saved.m4a_path.display())
                            }
                        },
                        Ok(None) => {}
                        Err(e) => log::warn!("stop at quit failed: {e:#}"),
                    }
                }
            }
        })
        .detach();

        open_main(cx, None);
        if let Ok(script) = std::env::var("AN_SCRIPT") {
            run_script(script, cx);
        }
    });
}

/// Development: drive the UI from `AN_SCRIPT` and capture snapshots.
fn run_script(script: String, cx: &mut App) {
    let dir = std::path::PathBuf::from(
        std::env::var("AN_SNAPSHOT_DIR").unwrap_or_else(|_| "/tmp".into()),
    );
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
        for step in script.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let (cmd, arg) = step.split_once(':').unwrap_or((step, ""));
            let arg = arg.to_string();
            match cmd {
                "wait" => {
                    let ms = arg.parse().unwrap_or(500);
                    cx.background_executor().timer(std::time::Duration::from_millis(ms)).await;
                    continue;
                }
                "quit" => {
                    cx.update(|cx| cx.quit());
                    return;
                }
                _ => {}
            }
            cx.update(|cx| {
                let win = cx.global::<MainWindow>().0.clone();
                let with_view = |cx: &mut App, f: &dyn Fn(&mut MainView, &mut Window, &mut Context<MainView>)| {
                    if let Some((h, v)) = win.clone() {
                        let _ = h.update(cx, |_, window, cx| v.update(cx, |v, cx| f(v, window, cx)));
                    }
                };
                match cmd {
                    "snap" => {
                        let p = dir.join(format!("{arg}.png"));
                        let ok = match win.clone() {
                            Some((h, _)) => h
                                .update(cx, |_, window, cx| debug::snapshot_window(window, cx, &p))
                                .unwrap_or(false),
                            None => false,
                        };
                        eprintln!("SCRIPT snap {} {}", p.display(), if ok { "ok" } else { "FAILED" });
                    }
                    "select" => with_view(cx, &|v, w, cx| v.select_index(arg.parse().unwrap_or(0), w, cx)),
                    "search" => with_view(cx, &|v, w, cx| v.set_search(&arg, w, cx)),
                    "page" => {
                        let page = match arg.as_str() {
                            "hotwords" => Page::Hotwords,
                            "settings" => Page::Settings,
                            _ => Page::Recordings,
                        };
                        with_view(cx, &|v, w, cx| v.show_page(page, w, cx));
                    }
                    "tab" => with_view(cx, &|v, _, cx| {
                        if let Some(d) = v.detail() {
                            let t = if arg == "transcript" { ui::detail::DetailTab::Transcript } else { ui::detail::DetailTab::Summary };
                            d.update(cx, |d, cx| d.set_tab(t, cx));
                        }
                    }),
                    "record" => model(cx).update(cx, |m, cx| m.toggle_recording(cx)),
                    "import" => {
                        let paths = arg.split('|').map(std::path::PathBuf::from).collect();
                        model(cx).update(cx, |m, cx| m.import_files(paths, cx));
                    }
                    "play" => with_view(cx, &|v, _, cx| {
                        if let Some(d) = v.detail() {
                            let (id, audio) = {
                                let d = d.read(cx);
                                (d.id.clone(), d.rec(cx).and_then(|r| r.audio.clone()))
                            };
                            ui::player::player(cx).update(cx, |p, cx| p.toggle(&id, audio, cx));
                        }
                    }),
                    "speaker" | "speakername" | "speakerstep" | "speakeronly" | "speakerreset" => {
                        with_view(cx, &|v, w, cx| {
                            if let Some(d) = v.detail() {
                                d.update(cx, |d, cx| d.debug_speaker(cmd, &arg, w, cx));
                            }
                        })
                    }
                    "tag" => with_view(cx, &|v, w, cx| {
                        if let Some(d) = v.detail() {
                            d.update(cx, |d, cx| d.add_tag(&arg, w, cx));
                        }
                    }),
                    "rename" => with_view(cx, &|v, w, cx| {
                        if let Some(d) = v.detail() {
                            d.update(cx, |d, cx| d.debug_rename(&arg, w, cx));
                        }
                    }),
                    "dialog" => with_view(cx, &|v, w, cx| {
                        if let Some(d) = v.detail() {
                            d.update(cx, |d, cx| match arg.as_str() {
                                "summary" => d.open_summary_dialog(w, cx),
                                "delete" => d.delete(w, cx),
                                _ => d.run_transcription(w, cx),
                            });
                        }
                    }),
                    "hotwords" => with_view(cx, &|v, w, cx| {
                        let h = v.hotwords();
                        h.update(cx, |h, cx| h.set_text(&arg.replace("\\n", "\n"), w, cx));
                    }),
                    "exportmd" => with_view(cx, &|v, _, cx| {
                        if let Some(r) = v.detail().and_then(|d| d.read(cx).rec(cx)) {
                            let (md, name) = ui::actions::markdown_for(&r);
                            let p = dir.join(&name);
                            let _ = std::fs::write(&p, md);
                            eprintln!("SCRIPT exported {}", p.display());
                        }
                    }),
                    "runasr" | "runsummary" => with_view(cx, &|v, _, cx| {
                        let id = v.detail().map(|d| d.read(cx).id.clone());
                        let p = model(cx).read(cx).pipeline.clone();
                        if let (Some(id), Some(p)) = (id, p) {
                            let r = if cmd == "runasr" {
                                p.run_transcription(&id)
                            } else {
                                // runsummary:TEMPLATE|CONTEXT (template optional).
                                let (t, ctx) = arg.split_once('|').unwrap_or(("", arg.as_str()));
                                p.run_summary(&id, ctx, an_core::SummaryTemplate::from_id_or_default(t))
                            };
                            eprintln!("SCRIPT {cmd} {id}: {r:?}");
                        }
                    }),
                    "click" | "rclick" => {
                        // click:X,Y in window points (top-left origin).
                        let mut it = arg.split(',').filter_map(|v| v.trim().parse::<f32>().ok());
                        if let (Some(x), Some(y), Some((h, _))) = (it.next(), it.next(), win.clone()) {
                            let button = if cmd == "rclick" { MouseButton::Right } else { MouseButton::Left };
                            let position = point(px(x), px(y));
                            let _ = h.update(cx, |_, window, cx| {
                                // Hit testing uses the last drawn frame, which may be
                                // stale while the display sleeps: draw one first.
                                window.draw(cx).clear(cx);
                                window.dispatch_event(
                                    PlatformInput::MouseMove(MouseMoveEvent {
                                        position,
                                        pressed_button: None,
                                        modifiers: Modifiers::default(),
                                    }),
                                    cx,
                                );
                                window.dispatch_event(
                                    PlatformInput::MouseDown(MouseDownEvent {
                                        button,
                                        position,
                                        modifiers: Modifiers::default(),
                                        click_count: 1,
                                        first_mouse: false,
                                    }),
                                    cx,
                                );
                                window.dispatch_event(
                                    PlatformInput::MouseUp(MouseUpEvent {
                                        button,
                                        position,
                                        modifiers: Modifiers::default(),
                                        click_count: 1,
                                    }),
                                    cx,
                                );
                            });
                        }
                    }
                    "notify-status" => eprintln!("SCRIPT notify-status {:?}", cx.global::<notify::Notifier>().status()),
                    "stage-end" => {
                        // stage-end:<id|selected>:<summary|transcription|auto|silent|fail>
                        use an_pipeline::{StageEnd, StageEvent, StageKind};
                        let (who, kind) = arg.rsplit_once(':').unwrap_or((arg.as_str(), "summary"));
                        let id = if who == "selected" {
                            main_view(cx).and_then(|v| v.read(cx).showing().map(str::to_string))
                        } else {
                            Some(who.to_string())
                        };
                        let (stage, end) = match kind {
                            "transcription" => (StageKind::Transcription, StageEnd::TranscriptionDone { speech: true, summary_started: false }),
                            "auto" => (StageKind::Transcription, StageEnd::TranscriptionDone { speech: true, summary_started: true }),
                            "silent" => (StageKind::Transcription, StageEnd::TranscriptionDone { speech: false, summary_started: false }),
                            "fail" => (StageKind::Summary, StageEnd::Failed { error: "余额不足（Insufficient Balance）".into() }),
                            _ => (StageKind::Summary, StageEnd::SummaryDone),
                        };
                        match id {
                            Some(id) => notify_stage_end(&StageEvent { id, stage, end }, cx),
                            None => eprintln!("SCRIPT stage-end: no recording"),
                        }
                    }
                    "scroll" => {
                        // scroll:X,Y,DY in window points; negative DY scrolls down.
                        let v: Vec<f32> = arg.split(',').filter_map(|v| v.trim().parse().ok()).collect();
                        if let (&[x, y, dy], Some((h, _))) = (v.as_slice(), win.clone()) {
                            let _ = h.update(cx, |_, window, cx| {
                                window.draw(cx).clear(cx);
                                window.dispatch_event(
                                    PlatformInput::Scroll(ScrollEvent {
                                        position: point(px(x), px(y)),
                                        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                                        modifiers: Modifiers::default(),
                                        touch_phase: TouchPhase::Moved,
                                        source: ScrollSource::Pointer,
                                    }),
                                    cx,
                                );
                            });
                        }
                    }
                    "quitask" => request_quit(cx),
                    "menubar" => eprintln!("SCRIPT menubar {}", cx.global::<Bar>().0.describe()),
                    "open" => open_main(cx, None),
                    "close" => {
                        if let Some((h, _)) = win.clone() {
                            let _ = h.update(cx, |_, window, _| window.remove_window());
                        }
                    }
                    other => eprintln!("SCRIPT unknown step {other}"),
                }
            });
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
        }
    })
    .detach();
}
