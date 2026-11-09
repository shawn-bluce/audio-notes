//! macOS system notifications (UNUserNotificationCenter) for finished
//! processing stages.
//!
//! - Only a bundled app (`make bundle` / `make install`) has a bundle
//!   identifier, which UNUserNotificationCenter requires: without one
//!   `currentNotificationCenter` raises an ObjC exception. A dev build run as a
//!   bare binary therefore gets a [`Notifier`] that only logs.
//! - The delegate makes banners show while the app is frontmost (a menu bar
//!   app often is) and forwards clicks to GPUI through a channel; it never
//!   touches GPUI itself (it may be called outside any GPUI callback).
//! - A request's identifier is `{recording}:{stage}`, so a newer notification
//!   for the same recording and stage replaces the older one. What to show on
//!   click travels in `targetContentIdentifier`.

use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use an_pipeline::{StageEnd, StageEvent, StageKind};
use block2::RcBlock;
use gpui_kit::Global;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};

/// Notification permission as shown in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthStatus {
    /// Dev build without a bundle identifier: notifications unavailable.
    Unsupported,
    /// Not fetched from the system yet.
    Unknown,
    NotDetermined,
    Denied,
    Authorized,
}

impl AuthStatus {
    fn from_un(s: UNAuthorizationStatus) -> AuthStatus {
        if s == UNAuthorizationStatus::NotDetermined {
            AuthStatus::NotDetermined
        } else if s == UNAuthorizationStatus::Denied {
            AuthStatus::Denied
        } else {
            // Authorized, Provisional, Ephemeral all deliver notifications.
            AuthStatus::Authorized
        }
    }
}

/// What to show when a notification is clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Summary,
    Transcript,
    /// The status card of the stage that failed.
    Stage,
}

impl Target {
    fn as_str(self) -> &'static str {
        match self {
            Target::Summary => "summary",
            Target::Transcript => "transcript",
            Target::Stage => "stage",
        }
    }
    fn parse(s: &str) -> Target {
        match s {
            "summary" => Target::Summary,
            "transcript" => Target::Transcript,
            _ => Target::Stage,
        }
    }
}

/// Sent from Cocoa callbacks to the GPUI side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyEvent {
    /// The user clicked a notification.
    Opened { recording: String, target: Target },
    /// The cached permission status changed.
    StatusChanged,
}

pub struct Ivars {
    tx: async_channel::Sender<NotifyEvent>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop impl. The
    // ivars are Send + Sync, so the delegate may be called on any thread.
    #[unsafe(super(NSObject))]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            // Whether to skip a notification is decided before posting; once
            // posted, show it even though the app is active.
            handler.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            handler: &block2::DynBlock<dyn Fn()>,
        ) {
            let request = response.notification().request();
            let ident = request.identifier().to_string();
            let target = request
                .content()
                .targetContentIdentifier()
                .map(|s| s.to_string())
                .unwrap_or_default();
            if let Some(recording) = recording_of(&ident) {
                let _ = self.ivars().tx.try_send(NotifyEvent::Opened {
                    recording: recording.to_string(),
                    target: Target::parse(&target),
                });
            }
            handler.call(());
        }
    }
);

impl Delegate {
    fn new(tx: async_channel::Sender<NotifyEvent>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { tx });
        // SAFETY: plain NSObject init.
        unsafe { msg_send![super(this), init] }
    }
}

/// `{recording}:{stage}` -> recording id.
fn recording_of(ident: &str) -> Option<&str> {
    ident
        .split_once(':')
        .map(|(r, _)| r)
        .filter(|r| !r.is_empty())
}

struct Center {
    center: Retained<UNUserNotificationCenter>,
    // The center holds its delegate weakly.
    _delegate: Retained<Delegate>,
}

/// The app's notification sender (a GPUI global).
pub struct Notifier {
    center: Option<Center>,
    bundle_id: String,
    status: Arc<Mutex<AuthStatus>>,
    tx: async_channel::Sender<NotifyEvent>,
}

impl Global for Notifier {}

impl Notifier {
    /// Sets up the center and its delegate (bundled app) or a log-only
    /// notifier (dev build). Events arrive on the returned channel.
    pub fn new() -> (Notifier, async_channel::Receiver<NotifyEvent>) {
        let (tx, rx) = async_channel::unbounded();
        let bundle_id = NSBundle::mainBundle()
            .bundleIdentifier()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let (center, status) = if bundle_id.is_empty() {
            log::info!("notifications disabled: no bundle identifier (dev build)");
            (None, AuthStatus::Unsupported)
        } else {
            let center = UNUserNotificationCenter::currentNotificationCenter();
            let delegate = Delegate::new(tx.clone());
            center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            (
                Some(Center {
                    center,
                    _delegate: delegate,
                }),
                AuthStatus::Unknown,
            )
        };
        let n = Notifier {
            center,
            bundle_id,
            status: Arc::new(Mutex::new(status)),
            tx,
        };
        n.refresh_status();
        (n, rx)
    }

    /// The cached permission status.
    pub fn status(&self) -> AuthStatus {
        *self.status.lock().unwrap()
    }

    /// Re-reads the permission status from the system (asynchronously;
    /// [`NotifyEvent::StatusChanged`] follows when it changed).
    pub fn refresh_status(&self) {
        self.with_settings(|_| {});
    }

    /// Asks for permission if the user was never asked; otherwise does
    /// nothing (the system never asks twice anyway).
    pub fn ensure_authorized(&self) {
        let status = self.status.clone();
        let tx = self.tx.clone();
        self.with_settings(move |s| {
            if s != AuthStatus::NotDetermined {
                return;
            }
            let status = status.clone();
            let tx = tx.clone();
            let done = RcBlock::new(move |granted: Bool, err: *mut NSError| {
                if !err.is_null() {
                    // SAFETY: a non-null NSError from the completion handler.
                    let e = unsafe { &*err };
                    log::warn!(
                        "notification permission request failed: {}",
                        e.localizedDescription()
                    );
                }
                log::info!("notification permission granted: {}", granted.as_bool());
                let s = if granted.as_bool() {
                    AuthStatus::Authorized
                } else {
                    AuthStatus::Denied
                };
                *status.lock().unwrap() = s;
                let _ = tx.try_send(NotifyEvent::StatusChanged);
            });
            UNUserNotificationCenter::currentNotificationCenter()
                .requestAuthorizationWithOptions_completionHandler(
                    UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                    &done,
                );
        });
    }

    /// Fetches the settings, updates the cache and then calls `then` with
    /// the fresh status (on a background thread).
    fn with_settings(&self, then: impl Fn(AuthStatus) + 'static) {
        let Some(c) = &self.center else { return };
        let status = self.status.clone();
        let tx = self.tx.clone();
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: the system passes a valid settings object.
            let s = AuthStatus::from_un(unsafe { settings.as_ref() }.authorizationStatus());
            let changed = {
                let mut g = status.lock().unwrap();
                let changed = *g != s;
                *g = s;
                changed
            };
            if changed {
                let _ = tx.try_send(NotifyEvent::StatusChanged);
            }
            then(s);
        });
        c.center
            .getNotificationSettingsWithCompletionHandler(&block);
    }

    /// Posts a notification for `recording`'s `stage` ("transcription" or
    /// "summary"). In a dev build only logs it.
    pub fn post(&self, recording: &str, stage: &str, target: Target, title: &str, body: &str) {
        let Some(c) = &self.center else {
            log::info!("notification (disabled): {title} — {body}");
            return;
        };
        log::info!("notification for {recording} {stage}: {body}");
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        content.setTargetContentIdentifier(Some(&NSString::from_str(target.as_str())));
        let ident = NSString::from_str(&format!("{recording}:{stage}"));
        let request =
            UNNotificationRequest::requestWithIdentifier_content_trigger(&ident, &content, None);
        let done = RcBlock::new(|err: *mut NSError| {
            if !err.is_null() {
                // SAFETY: a non-null NSError from the completion handler.
                let e = unsafe { &*err };
                log::warn!(
                    "posting a notification failed: {}",
                    e.localizedDescription()
                );
            }
        });
        c.center
            .addNotificationRequest_withCompletionHandler(&request, Some(&done));
    }

    /// Opens System Settings at this app's notification settings.
    pub fn open_system_settings(&self) {
        let url = if self.bundle_id.is_empty() {
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension".to_string()
        } else {
            format!(
                "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={}",
                self.bundle_id
            )
        };
        if let Err(e) = std::process::Command::new("/usr/bin/open").arg(url).spawn() {
            log::warn!("open notification settings: {e}");
        }
    }
}

/// Longest failure reason shown, in chars.
const MAX_ERROR_CHARS: usize = 80;

/// What to post for `ev`: (stage name for the identifier, click target,
/// body). The notification's title is the recording's current title. Never
/// includes transcript or summary text.
pub fn content(ev: &StageEvent) -> (&'static str, Target, String) {
    let stage = match ev.stage {
        StageKind::Transcription => "transcription",
        StageKind::Summary => "summary",
    };
    let (target, body) = match &ev.end {
        StageEnd::TranscriptionDone { speech: false, .. } => (
            Target::Transcript,
            "语音识别完成，但没有识别到说话内容。".to_string(),
        ),
        StageEnd::TranscriptionDone {
            summary_started: true,
            ..
        } => (
            Target::Transcript,
            "语音识别已完成，正在生成 AI 总结。".to_string(),
        ),
        StageEnd::TranscriptionDone { .. } => (
            Target::Transcript,
            "语音识别已完成，点击查看转写。".to_string(),
        ),
        StageEnd::SummaryDone => (Target::Summary, "AI 总结已生成，点击查看。".to_string()),
        StageEnd::Failed { error } => {
            let what = match ev.stage {
                StageKind::Transcription => "语音识别",
                StageKind::Summary => "AI 总结",
            };
            (
                Target::Stage,
                format!("{what}失败：{}", truncate(error.trim(), MAX_ERROR_CHARS)),
            )
        }
    };
    (stage, target, body)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(stage: StageKind, end: StageEnd) -> StageEvent {
        StageEvent {
            id: "20261108-101500-abc123".into(),
            stage,
            end,
        }
    }

    #[test]
    fn content_per_outcome() {
        let t = StageKind::Transcription;
        let done = |speech, summary_started| StageEnd::TranscriptionDone {
            speech,
            summary_started,
        };
        assert_eq!(
            content(&ev(t, done(true, false))),
            (
                "transcription",
                Target::Transcript,
                "语音识别已完成，点击查看转写。".into()
            )
        );
        assert_eq!(
            content(&ev(t, done(true, true))).2,
            "语音识别已完成，正在生成 AI 总结。"
        );
        assert_eq!(
            content(&ev(t, done(false, false))).2,
            "语音识别完成，但没有识别到说话内容。"
        );
        assert_eq!(
            content(&ev(StageKind::Summary, StageEnd::SummaryDone)),
            (
                "summary",
                Target::Summary,
                "AI 总结已生成，点击查看。".into()
            )
        );
        let failed = |e: &str| StageEnd::Failed { error: e.into() };
        assert_eq!(
            content(&ev(t, failed("请先在设置里填写语音识别（豆包）API Key"))),
            (
                "transcription",
                Target::Stage,
                "语音识别失败：请先在设置里填写语音识别（豆包）API Key".into()
            )
        );
        assert_eq!(
            content(&ev(StageKind::Summary, failed(" 余额不足 "))).2,
            "AI 总结失败：余额不足"
        );
    }

    #[test]
    fn long_errors_are_truncated() {
        let long = "错".repeat(200);
        let body = content(&ev(StageKind::Summary, StageEnd::Failed { error: long })).2;
        let reason = body.strip_prefix("AI 总结失败：").unwrap();
        assert_eq!(reason.chars().count(), MAX_ERROR_CHARS);
        assert!(reason.ends_with('…'));
    }

    #[test]
    fn identifier_and_target_round_trip() {
        assert_eq!(
            recording_of("20261108-101500-abc123:summary"),
            Some("20261108-101500-abc123")
        );
        assert_eq!(recording_of("nocolon"), None);
        assert_eq!(recording_of(":summary"), None);
        for t in [Target::Summary, Target::Transcript, Target::Stage] {
            assert_eq!(Target::parse(t.as_str()), t);
        }
        assert_eq!(Target::parse("junk"), Target::Stage);
    }
}
