import AVFoundation
import AudioNotesCore
import Observation

/// The app-wide player: at most one recording plays at a time.
@MainActor @Observable
final class Player {
    /// The recording loaded in the player.
    private(set) var current: String?
    private(set) var isPlaying = false
    private(set) var positionMs: UInt64 = 0
    private(set) var durationMs: UInt64 = 0
    /// The recording whose audio is being fetched (maybe from iCloud).
    private(set) var loading: String?
    private(set) var failure: (id: String, reason: String)?
    /// Playback speed, for every recording.
    private(set) var rate: Float = 1

    @ObservationIgnored private let core: AppCore
    @ObservationIgnored private var audio: AVAudioPlayer?
    @ObservationIgnored private var timer: Timer?
    /// Called after every change of the playhead.
    @ObservationIgnored var onTick: @MainActor () -> Void = {}

    init(core: AppCore) { self.core = core }

    func toggle(_ id: String) {
        if current == id, let audio {
            audio.isPlaying ? audio.pause() : resume()
            sync()
        } else {
            load(id, at: nil)
        }
    }

    func play(_ id: String, at ms: UInt64) {
        if current == id, audio != nil {
            seek(ms)
            resume()
            sync()
        } else {
            load(id, at: ms)
        }
    }

    /// 1× → 1.5× → 2× → 1×
    func nextRate() {
        rate = rate == 1 ? 1.5 : rate == 1.5 ? 2 : 1
        audio?.rate = rate
    }

    func pause() {
        audio?.pause()
        sync()
    }

    /// Moves the playhead without starting or stopping playback.
    func seek(_ ms: UInt64) {
        guard let audio else { return }
        audio.currentTime = min(Double(ms) / 1000, audio.duration)
        sync()
    }

    /// Drops everything about a (deleted) recording.
    func forget(_ id: String) {
        if loading == id { loading = nil }
        if failure?.id == id { failure = nil }
        if current == id { unload() }
    }

    private func unload() {
        audio?.stop()
        audio = nil
        current = nil
        sync()
    }

    private func load(_ id: String, at ms: UInt64?) {
        unload()
        failure = nil
        loading = id
        Task { [core] in
            let result: Result<AVAudioPlayer, Error>
            do {
                let path = try await offMain { try core.localAudio(id: id) }
                result = Result { try AVAudioPlayer(contentsOf: URL(filePath: path)) }
            } catch {
                result = .failure(error)
            }
            guard loading == id else { return }  // the user moved on
            loading = nil
            switch result {
            case .success(let player):
                player.enableRate = true
                audio = player
                current = id
                if let ms { player.currentTime = min(Double(ms) / 1000, player.duration) }
                resume()
                sync()
            case .failure(let error):
                failure = (id, error is AppError ? error.reason : "无法播放：\(error.reason)")
            }
        }
    }

    private func resume() {
        audio?.play()
        audio?.rate = rate
        guard timer == nil else { return }
        let timer = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.sync() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    /// Copies the player's state into the observable properties.
    private func sync() {
        let playing = audio?.isPlaying ?? false
        if isPlaying != playing { isPlaying = playing }
        positionMs = UInt64(max(0, audio?.currentTime ?? 0) * 1000)
        durationMs = UInt64(max(0, audio?.duration ?? 0) * 1000)
        if !playing {
            timer?.invalidate()
            timer = nil
        }
        onTick()
    }
}
