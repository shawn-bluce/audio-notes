import AudioNotesCore
import SwiftUI

/// Playback of the shown recording.
struct PlayerBar: View {
    @Environment(Player.self) private var player
    let model: RecordingModel
    /// Position while it is being dragged, 0...1.
    @State private var dragged: Double?

    private var isLoading: Bool { player.loading == model.id }
    private var isPlaying: Bool { player.current == model.id && player.isPlaying }
    private var end: Double { Double(max(model.durationMs, 1)) }
    private var fraction: Double { dragged ?? min(Double(model.playhead ?? 0) / end, 1) }

    var body: some View {
        HStack(spacing: 16) {
            playButton
            if let failure = player.failure, failure.id == model.id {
                Text(failure.reason).foregroundStyle(Theme.red).lineLimit(3).textSelection(.enabled)
                Spacer(minLength: 0)
            } else {
                Text(clock(ms: UInt64(fraction * end))).frame(minWidth: 32, alignment: .leading)
                track
                Text(isLoading ? "正在下载…" : clock(ms: model.durationMs)).foregroundStyle(Theme.sub)
            }
            Button {
                player.nextRate()
            } label: {
                Text("\(player.rate.formatted())×").frame(width: 48, height: 32)
            }
            .buttonStyle(FilledButton())
            .help("播放速度")
            .accessibilityLabel("播放速度")
            .accessibilityValue("\(player.rate.formatted()) 倍")
        }
        .font(.system(size: 13))
        .monospacedDigit()
        .padding(.leading, 8)
        .padding(.trailing, 12)
        .frame(height: 60)
        .glass()
        .frame(maxWidth: Metrics.content + 2 * Metrics.margin)
        .padding(.horizontal, 16)
        .frame(maxWidth: .infinity)
        .frame(height: Metrics.bottomBar)
    }

    private var playButton: some View {
        Button {
            player.toggle(model.id)
        } label: {
            ZStack {
                if isLoading {
                    ProgressView().controlSize(.small).colorScheme(.dark)
                } else {
                    Image(systemName: isPlaying ? "pause.fill" : "play.fill")
                        .font(.system(size: 15))
                        .foregroundStyle(.white)
                }
            }
            .frame(width: 44, height: 44)
        }
        .buttonStyle(FilledButton(color: Theme.btn, radius: 22))
        .help(isLoading ? "正在从 iCloud 下载…" : isPlaying ? "暂停  空格" : "播放  空格")
        .accessibilityLabel(isPlaying ? "暂停" : "播放")
    }

    private var track: some View {
        GeometryReader { geometry in
            let width = geometry.size.width
            ZStack(alignment: .leading) {
                Capsule().fill(Theme.lift)
                if let speaker = model.focusedSpeaker { SpeakerMarks(model: model, speaker: speaker) }
                Capsule().fill(Theme.btn).frame(width: width * fraction)
            }
            .frame(height: 4)
            .frame(maxHeight: .infinity)
            .contentShape(.rect)
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { dragged = min(max($0.location.x / width, 0), 1) }
                    .onEnded { _ in
                        if let dragged { move(to: dragged) }
                        dragged = nil
                    })
        }
        .frame(height: 44)
        .accessibilityElement()
        .accessibilityLabel("播放进度")
        .accessibilityValue(clock(ms: UInt64(fraction * end)))
        .accessibilityAdjustableAction { direction in
            let step = 10_000 / end
            move(to: min(max(fraction + (direction == .increment ? step : -step), 0), 1))
        }
    }

    private func move(to fraction: Double) {
        let ms = UInt64(fraction * end)
        if player.current == model.id { player.seek(ms) } else { player.play(model.id, at: ms) }
    }
}

/// Where the chosen speaker talks.
private struct SpeakerMarks: View {
    let model: RecordingModel
    let speaker: String

    var body: some View {
        Canvas { context, size in
            let scale = size.width / CGFloat(max(model.durationMs, 1))
            for s in model.sentences where s.speaker == speaker {
                let start = min(CGFloat(s.startMs) * scale, size.width - 2)
                let width = max(CGFloat(s.endMs - min(s.startMs, s.endMs)) * scale, 2)
                context.fill(
                    Path(CGRect(x: start, y: 0, width: width, height: size.height)),
                    with: .color(Theme.speaker(s.colorIndex)))
            }
        }
        .allowsHitTesting(false)
    }
}
