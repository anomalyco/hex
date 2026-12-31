import Accelerate
import AVFAudio
import Foundation
import Observation

/// Where a meeting's samples come from: the iPhone's microphone, or a script in tests and
/// simulator scenes.
@MainActor
protocol MeetingMicrophone: AnyObject {
    var onEvent: ((AudioSystemEvent) -> Void)? { get set }
    func requestPermission() async -> Bool
    /// Starts the microphone. `sink` gets 16 kHz mono samples on the audio thread.
    func start(_ sink: @escaping @Sendable (UnsafeBufferPointer<Int16>) -> Void) throws
    /// Lets the microphone go, for a pause.
    func stop()
    /// Hands the audio session back at the end of the meeting.
    func release()
}

/// While a meeting is recording or paused it holds the microphone: dictation waits, and doesn't
/// touch the audio session.
@MainActor
enum MeetingMicrophoneHold {
    static var isHeld = false {
        didSet {
            if isHeld {
                MeetingMicrophoneLease.refresh()
            } else {
                MeetingMicrophoneLease.clear()
            }
        }
    }
    static var message: String { MeetingMicrophoneLease.message }
}

/// Records a meeting into its `microphone.wav`: starts, pauses, follows calls and route changes,
/// and keeps time by the samples on disk.
@MainActor
@Observable
final class MeetingRecorder {
    enum Pause: Equatable {
        case user
        /// A call, Siri or another app has the microphone.
        case interruption
    }

    enum State: Equatable {
        case idle
        case recording
        case paused(Pause)
    }

    private(set) var state = State.idle
    /// Whole seconds recorded, pauses left out.
    private(set) var seconds = 0
    /// Why it stopped by itself, such as a full iPhone.
    @ObservationIgnored var onFailure: ((Error) -> Void)?
    @ObservationIgnored var onStateChange: (() -> Void)?
    @ObservationIgnored private let microphone: any MeetingMicrophone
    @ObservationIgnored private var writer: MeetingWAVWriter?
    /// What was heard and when, for the waveform.
    @ObservationIgnored let scope = MeetingScope()
    @ObservationIgnored private var clock: Task<Void, Never>?
    @ObservationIgnored private var lastLeaseRefresh: TimeInterval = 0

    init(microphone: any MeetingMicrophone) {
        self.microphone = microphone
        microphone.onEvent = { [weak self] in self?.handle($0) }
    }

    var isActive: Bool { state != .idle }
    var elapsed: TimeInterval { Double(writer?.samples ?? 0) / Double(MeetingWAV.sampleRate) }

    func requestPermission() async -> Bool { await microphone.requestPermission() }

    func start(at url: URL) throws {
        guard !isActive else { return }
        let writer = try MeetingWAVWriter(url: url)
        self.writer = writer
        scope.reset()
        do {
            try open()
        } catch {
            writer.close()
            self.writer = nil
            microphone.release()
            throw error
        }
        seconds = 0
        refreshLease(force: true)
        enter(.recording)
        clock = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(100))
                self?.tick()
            }
        }
    }

    func pause() { pause(.user) }

    func resume() throws {
        guard case .paused = state else { return }
        try open()
        refreshLease(force: true)
        enter(.recording)
    }

    /// Ends the recording and returns the samples in it.
    func stop() -> Int {
        guard let writer else { return 0 }
        clock?.cancel()
        clock = nil
        microphone.stop()
        let samples = writer.close()
        self.writer = nil
        microphone.release()
        lastLeaseRefresh = 0
        MeetingMicrophoneLease.clear()
        enter(.idle)
        return samples
    }

    private func pause(_ reason: Pause) {
        guard state == .recording else { return }
        microphone.stop()
        // On disk before iOS may suspend Hex.
        writer?.flush()
        tick()
        guard state == .recording else { return }
        enter(.paused(reason))
    }

    private func open() throws {
        guard let writer else { return }
        let scope = scope
        try microphone.start { samples in
            writer.append(samples)
            scope.add(samples)
        }
    }

    private func enter(_ next: State) {
        state = next
        onStateChange?()
    }

    private func tick() {
        guard let writer else { return }
        if let error = writer.error {
            onFailure?(error)
            return
        }
        refreshLease(force: false)
        let whole = Int(elapsed)
        if whole != seconds { seconds = whole }
    }

    private func refreshLease(force: Bool) {
        let now = Date()
        guard force || now.timeIntervalSince1970 - lastLeaseRefresh >= 1 else { return }
        lastLeaseRefresh = now.timeIntervalSince1970
        MeetingMicrophoneLease.refresh(now: now)
    }

    private func handle(_ event: AudioSystemEvent) {
        switch event {
        case .interruptionBegan:
            pause(.interruption)
        case .interruptionEnded(let shouldResume):
            // Only what the interruption paused goes on by itself.
            guard state == .paused(.interruption), shouldResume else { return }
            try? resume()
        case .routeOldDeviceUnavailable, .routeNewDeviceAvailable, .mediaServicesReset:
            guard state == .recording else { return }
            // The new input has its own format, so the microphone starts over.
            microphone.stop()
            do {
                try open()
            } catch {
                pauseAfterLostMicrophone()
            }
        }
    }

    private func pauseAfterLostMicrophone() {
        writer?.flush()
        enter(.paused(.interruption))
    }

    #if DEBUG
    /// Simulator scenes: a recording that isn't one.
    func show(fixture state: State, seconds: Int) {
        self.state = state
        self.seconds = seconds
        scope.show(fixture: { Float(MeetingsFixtureScript.loudness($0 + 159)) }, seconds: Double(seconds))
    }
    #endif
}

/// The iPhone's microphone for a meeting, on dictation's own audio session rules
/// (`SystemAudioManager`) and Settings › Microphone.
@MainActor
final class SystemMeetingMicrophone: MeetingMicrophone {
    var onEvent: ((AudioSystemEvent) -> Void)?
    private let choice: () -> MicrophoneChoice
    private lazy var audio: SystemAudioManager = {
        let audio = SystemAudioManager()
        audio.isForMeeting = true
        audio.onSystemEvent = { [weak self] in self?.onEvent?($0) }
        return audio
    }()
    private var engine: AVAudioEngine?
    private var changes: NSObjectProtocol?

    init(choice: @escaping () -> MicrophoneChoice) {
        self.choice = choice
    }

    func requestPermission() async -> Bool { await audio.requestPermission() }

    func start(_ sink: @escaping @Sendable (UnsafeBufferPointer<Int16>) -> Void) throws {
        stop()
        try audio.configureAudioSession(recordingFrom: choice())
        // A fresh engine each time: one from before a route change keeps the old input's format,
        // and tapping it raises an exception Swift can't catch.
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.inputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0,
              input.outputFormat(forBus: 0).sampleRate == format.sampleRate else {
            throw CocoaError(.coderInvalidValue)
        }
        let tap = try MeetingTap(sampleRate: format.sampleRate, sink: sink)
        input.installTap(onBus: 0, bufferSize: 4_096, format: format, block: tap.block)
        engine.prepare()
        do {
            try engine.start()
        } catch {
            input.removeTap(onBus: 0)
            throw error
        }
        self.engine = engine
        changes = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.onEvent?(.routeNewDeviceAvailable) }
        }
    }

    func stop() {
        if let changes { NotificationCenter.default.removeObserver(changes) }
        changes = nil
        engine?.inputNode.removeTap(onBus: 0)
        engine?.stop()
        engine = nil
    }

    func release() {
        stop()
        audio.deactivateSession()
    }
}

/// Turns what the hardware records into 16 kHz mono samples, on the audio thread.
private nonisolated final class MeetingTap: @unchecked Sendable {
    private let resampler: StreamingAudioResampler
    private let sink: @Sendable (UnsafeBufferPointer<Int16>) -> Void

    init(sampleRate: Double, sink: @escaping @Sendable (UnsafeBufferPointer<Int16>) -> Void) throws {
        resampler = try StreamingAudioResampler(inputSampleRate: sampleRate)
        self.sink = sink
    }

    var block: AVAudioNodeTapBlock {
        { [self] buffer, _ in
            guard let channel = buffer.floatChannelData?[0], buffer.frameLength > 0 else { return }
            try? resampler.append(floats: UnsafeBufferPointer(start: channel, count: Int(buffer.frameLength))) { floats in
                var (scale, low, high): (Float, Float, Float) = (32_768, -32_768, 32_767)
                let count = vDSP_Length(floats.count)
                var scaled = [Float](repeating: 0, count: floats.count)
                var samples = [Int16](repeating: 0, count: floats.count)
                vDSP_vsmul(floats.baseAddress!, 1, &scale, &scaled, 1, count)
                vDSP_vclip(scaled, 1, &low, &high, &scaled, 1, count)
                vDSP_vfixr16(scaled, 1, &samples, 1, count)
                samples.withUnsafeBufferPointer(sink)
            }
        }
    }
}
