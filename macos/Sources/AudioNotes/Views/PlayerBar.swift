import AudioNotesCore
import SwiftUI

/// Playback of the shown recording, with the focused speaker's strip above.
struct PlayerBar: View {
    @Environment(Player.self) private var player
    let model: RecordingModel
    /// Slider position while it is being dragged.
    @State private var dragged: Double?

    private var isLoading: Bool { player.loading == model.id }
    private var isPlaying: Bool { player.current == model.id && player.isPlaying }
    private var position: Double { dragged ?? Double(model.playhead ?? 0) }

    var body: some View {
        VStack(spacing: 0) {
            if let failure = player.failure, failure.id == model.id {
                Text(failure.reason)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 8)
            }
            if let id = model.focusedSpeaker, let speaker = model.speakers.first(where: { $0.id == id }) {
                FocusBar(model: model, speaker: speaker).padding(.top, 8)
            }
            HStack(spacing: 12) {
                playButton
                time(UInt64(position)).frame(minWidth: 40, alignment: .leading)
                VStack(spacing: 4) {
                    slider
                    if let speaker = model.focusedSpeaker { FocusMarks(model: model, speaker: speaker) }
                }
                time(model.durationMs)
                if isLoading { Text("下载中…").font(.caption).foregroundStyle(.secondary) }
            }
            .frame(height: 67)
        }
        .padding(.horizontal, 20)
        .background(.bar)
        .overlay(alignment: .top) { Divider() }
    }

    private var playButton: some View {
        Button {
            player.toggle(model.id)
        } label: {
            ZStack {
                Circle().fill(Color.accentColor)
                if isLoading {
                    ProgressView().controlSize(.small).tint(.white)
                } else {
                    Image(systemName: isPlaying ? "pause.fill" : "play.fill").foregroundStyle(.white)
                }
            }
            .frame(width: 32, height: 32)
        }
        .buttonStyle(.plain)
        .help(isLoading ? "正在从 iCloud 下载…" : isPlaying ? "暂停" : "播放")
        .accessibilityLabel(isPlaying ? "暂停" : "播放")
    }

    private var slider: some View {
        Slider(
            value: Binding(get: { min(position, end) }, set: { dragged = $0 }), in: 0...end
        ) { isEditing in
            guard !isEditing, let ms = dragged.map({ UInt64($0) }) else { return }
            dragged = nil
            if player.current == model.id { player.seek(ms) } else { player.play(model.id, at: ms) }
        }
        .controlSize(.small)
        .accessibilityLabel("播放位置")
    }

    private var end: Double { Double(max(model.durationMs, 1)) }

    private func time(_ ms: UInt64) -> some View {
        Text(clock(ms: ms)).font(.caption).monospacedDigit().foregroundStyle(.secondary)
    }
}

/// Steps through one speaker's sentences.
private struct FocusBar: View {
    @Bindable var model: RecordingModel
    let speaker: SpeakerInfo

    var body: some View {
        HStack(spacing: 10) {
            Circle().fill(Color.speaker(speaker.colorIndex)).frame(width: 8, height: 8)
            Text("\(speaker.label) 的话").fontWeight(.semibold).lineLimit(1)
            if let progress = model.focusProgress {
                Text(progress.reached == 0 ? "共 \(progress.total) 句" : "第 \(progress.reached) / \(progress.total) 句")
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            Button("上一句", systemImage: "chevron.left") { model.step(forward: false) }
                .disabled(!model.canStepBack)
            Button("下一句", systemImage: "chevron.right") { model.step(forward: true) }
                .disabled(!model.canStepForward)
            Toggle("只播放 TA 的话", isOn: $model.focusOnly).toggleStyle(.switch).controlSize(.mini)
            Spacer(minLength: 0)
            Button("退出", systemImage: "xmark") { model.toggleFocus(speaker.id) }
                .labelStyle(.iconOnly)
                .help("退出（不再突出这个人）")
        }
        .buttonStyle(.borderless)
        .font(.callout)
    }
}

/// Where the focused speaker talks, lined up with the slider's track.
private struct FocusMarks: View {
    let model: RecordingModel
    let speaker: String

    private struct Mark {
        let sentence: SentenceInfo
        let range: ClosedRange<CGFloat>
    }

    var body: some View {
        GeometryReader { geometry in
            let marks = marks(width: geometry.size.width)
            Canvas { context, size in
                for mark in marks {
                    let rect = CGRect(
                        x: mark.range.lowerBound, y: 0,
                        width: mark.range.upperBound - mark.range.lowerBound, height: size.height)
                    context.fill(
                        Path(roundedRect: rect, cornerRadius: 2),
                        with: .color(.speaker(mark.sentence.colorIndex)))
                }
            }
            .background(.quaternary.opacity(0.6), in: .rect(cornerRadius: 3))
            .contentShape(.rect)
            .gesture(
                SpatialTapGesture().onEnded { tap in
                    if let mark = marks.first(where: { $0.range.contains(tap.location.x) }) {
                        model.jump(to: mark.sentence)
                    }
                })
        }
        .frame(height: 6)
        // The track starts half a knob inside the slider.
        .padding(.horizontal, 6)
    }

    private func marks(width: CGFloat) -> [Mark] {
        let scale = width / CGFloat(max(model.durationMs, 1))
        return model.sentences.filter { $0.speaker == speaker }.map { s in
            let start = min(CGFloat(s.startMs) * scale, width - 3)
            return Mark(sentence: s, range: start...max(min(CGFloat(s.endMs) * scale, width), start + 3))
        }
    }
}
