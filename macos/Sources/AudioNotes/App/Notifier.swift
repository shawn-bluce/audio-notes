import AppKit
import AudioNotesCore
import Observation
import UserNotifications

/// Posts system notifications for finished stages and tracks the permission.
///
/// Only a bundled app has a bundle identifier, which UNUserNotificationCenter
/// requires (it raises an exception otherwise): a dev build only logs.
@MainActor @Observable
final class Notifier: NSObject, UNUserNotificationCenterDelegate {
    enum Status { case unsupported, unknown, notDetermined, denied, authorized }

    private(set) var status: Status
    @ObservationIgnored private let center: UNUserNotificationCenter?

    override init() {
        center = Bundle.main.bundleIdentifier == nil ? nil : .current()
        status = center == nil ? .unsupported : .unknown
        super.init()
    }

    func start() {
        center?.delegate = self
        refreshStatus()
    }

    /// Re-reads the permission; it may have been changed in System Settings.
    func refreshStatus() { Task { await updateStatus() } }

    private func updateStatus() async {
        guard let center else { return }
        status =
            switch await center.notificationSettings().authorizationStatus {
            case .notDetermined: .notDetermined
            case .denied: .denied
            default: .authorized
            }
    }

    /// Asks for permission if the user was never asked.
    func ensureAuthorized() {
        guard let center else { return }
        Task {
            await updateStatus()
            guard status == .notDetermined else { return }
            do {
                let granted = try await center.requestAuthorization(options: [.alert, .sound])
                log("notification permission granted: \(granted)")
            } catch {
                log("notification permission request failed: \(error.localizedDescription)", warning: true)
            }
            await updateStatus()
        }
    }

    func post(_ notice: StageNotice) {
        guard let center else {
            log("notification (disabled): \(notice.title) — \(notice.body)")
            return
        }
        log("notification \(notice.identifier): \(notice.body)")
        let content = UNMutableNotificationContent()
        content.title = notice.title
        content.body = notice.body
        content.sound = .default
        content.userInfo = [
            "recording": notice.recording,
            "tab": notice.target == .summary ? "summary" : notice.target == .transcript ? "transcript" : "",
        ]
        let request = UNNotificationRequest(identifier: notice.identifier, content: content, trigger: nil)
        Task {
            do { try await center.add(request) } catch {
                log("posting a notification failed: \(error.localizedDescription)", warning: true)
            }
        }
    }

    func openSystemSettings() {
        let id = Bundle.main.bundleIdentifier.map { "?id=\($0)" } ?? ""
        let url = "x-apple.systempreferences:com.apple.Notifications-Settings.extension\(id)"
        NSWorkspace.shared.open(URL(string: url)!)
    }

    private func log(_ message: String, warning: Bool = false) {
        AppModel.shared.core.log(warning: warning, message: message)
    }

    // MARK: UNUserNotificationCenterDelegate

    // Whether to notify is decided before posting; once posted, show it even
    // though the app is active.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions { [.banner, .list, .sound] }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        let info = response.notification.request.content.userInfo
        guard let recording = info["recording"] as? String else { return }
        let tab: DetailTab? =
            switch info["tab"] as? String {
            case "summary": .summary
            case "transcript": .transcript
            default: nil
            }
        await AppModel.shared.openNotification(recording: recording, tab: tab)
    }
}
