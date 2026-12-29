import AudioNotesCore
import SwiftUI

/// Bottom of the sidebar: the record button, what is being recorded, and the
/// way to the settings.
struct RecordBar: View {
    @Environment(AppModel.self) private var app

    private var isOnSettings: Bool { app.page != .recordings }

    var body: some View {
        HStack(spacing: 4) {
            RecordButton(size: 44)
            Group {
                if app.recorder == .recording, let live = app.live {
                    VStack(alignment: .leading, spacing: 0) {
                        Text(clock(ms: live.elapsedMs))
                            .font(.system(size: 16, weight: .semibold))
                            .monospacedDigit()
                            .frame(height: 22)
                        if live.paused {
                            Text("已暂停").font(.system(size: 12)).foregroundStyle(Theme.sub).frame(height: 14)
                        } else {
                            LevelBars(levels: app.levels).frame(height: 14)
                        }
                    }
                } else if app.recorder != .idle {
                    Text(app.recorder == .stopping ? "正在保存…" : "请稍候…")
                        .font(.system(size: 13))
                        .foregroundStyle(Theme.sub)
                }
            }
            .padding(.leading, 8)
            Spacer(minLength: 0)
            if app.recorder == .recording { PauseButton() }
            IconButton("设置  ⌘,", "slider.horizontal.3", isOn: isOnSettings) {
                app.show(isOnSettings ? .recordings : .settings)
            }
        }
        .padding(.leading, 20)
        .padding(.trailing, 16)
        .frame(height: Metrics.bottomBar)
    }
}

/// While the sidebar is hidden, recording stays in sight up here.
struct MiniRecorder: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        HStack(spacing: 8) {
            RecordButton(size: 28)
            Text(clock(ms: app.live?.elapsedMs ?? 0))
                .fontWeight(.semibold)
                .monospacedDigit()
                .frame(minWidth: 40, alignment: .leading)
            PauseButton()
        }
    }
}

private struct RecordButton: View {
    @Environment(AppModel.self) private var app
    let size: CGFloat

    private var isRecording: Bool { app.recorder == .recording }
    private var isBusy: Bool { app.recorder == .starting || app.recorder == .stopping }

    var body: some View {
        Button {
            app.toggleRecording()
        } label: {
            ZStack {
                Circle().fill(Theme.red)
                if isBusy {
                    ProgressView().controlSize(.small).colorScheme(.dark)
                } else {
                    RoundedRectangle(cornerRadius: isRecording ? 3 : size / 2)
                        .fill(.white)
                        .frame(width: size * 0.34, height: size * 0.34)
                }
            }
            .frame(width: size, height: size)
            .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .opacity(app.libraryState == .ready ? 1 : 0.5)
        .disabled(app.libraryState != .ready || isBusy)
        .help(isRecording ? "结束录音  ⌘⇧R" : "开始录音  ⌘⇧R")
        .accessibilityLabel(isRecording ? "结束录音" : "开始录音")
    }
}

private struct PauseButton: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        let isPaused = app.live?.paused ?? false
        IconButton(isPaused ? "继续录音  ⌘⇧P" : "暂停录音  ⌘⇧P", isPaused ? "record.circle" : "pause") {
            app.togglePause()
        }
    }
}

/// The last moments of the louder input, oldest first.
struct LevelBars: View {
    let levels: [Float]

    var body: some View {
        HStack(spacing: 2) {
            ForEach(Array(levels.enumerated()), id: \.offset) { _, level in
                Capsule().fill(Theme.sub).frame(width: 2, height: 3 + 11 * Self.height(level))
            }
        }
        .accessibilityHidden(true)
    }

    /// A quiet room is at about 0.3 and speech between 0.5 and 0.8.
    private static func height(_ level: Float) -> CGFloat { CGFloat(min(max((level - 0.3) / 0.5, 0), 1)) }
}
