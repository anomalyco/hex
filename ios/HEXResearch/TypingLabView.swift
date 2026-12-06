#if HEX_RESEARCH
import SwiftUI
import UIKit

/// The research app's one screen: a setup checklist until the keyboard is on, then pick a
/// pack and type. Typing is one endless stream: each sentence is typed whole into one field
/// (Backspace crosses spaces), and Space after its last word, or Return, rolls on to the next
/// until Done. With a receiver connected and auto-send on, finished words upload
/// in the background while you keep going; otherwise Done opens a review before anything
/// is sent. A real system text input: no replica keyboard or synthesized touch measurements.
struct TypingLabView: View {
    private enum Stage: Equatable { case idle, typing, summary }

    private enum Sheet: Identifiable {
        case preview(ResearchPreviewItem), settings, setup(ResearchSetupLink.Config)
        var id: String {
            switch self {
            case .preview(let item): "preview-\(item.id)"
            case .settings: "settings"
            case .setup(let config): "setup-\(config.id)"
            }
        }
    }

    /// The session that just ended, for the summary card.
    private struct Finished: Equatable {
        let session: UUID
        let pack: String
        let words: Int
        let accuracy: Double?
        let wordsPerMinute: Int?
        let autoSends: Bool
    }

    /// The review of a session typed with auto-send off.
    private enum Review {
        case reading, ready(ResearchPreviewItem), failed(String)
    }

    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var keyboardSetup = KeyboardSetupMonitor()
    @State private var receiver = ResearchKeychain.receiverStatus()
    @State private var logsOn = TypingLogSettings().isEnabled
    @AppStorage(ResearchFlow.Key.skippedKeyboard) private var skippedKeyboard = false
    @AppStorage(ResearchFlow.Key.skippedUpload) private var skippedUpload = false
    @AppStorage(ResearchFlow.Key.split) private var split = PromptDrill.Split.train
    @AppStorage(ResearchFlow.Key.pack) private var packID = PromptDrill.packs[0].id
    @AppStorage(ResearchFlow.Key.sentDay) private var sentDay = ""
    @AppStorage(ResearchFlow.Key.sentCount) private var sentCount = 0
    @AppStorage(ResearchFlow.Key.autoSendDrills) private var autoSendDrills = true
    @State private var stage = Stage.idle
    @State private var stream: ResearchFlow.Stream?
    @State private var session = UUID()
    /// Whether this session uploads as you type; fixed when it starts.
    @State private var autoSends = false
    @State private var vocabulary: PromptDrill.Vocabulary?
    @State private var input = ""
    @State private var uploader = DrillUploader()
    @State private var finished: Finished?
    @State private var review: Review?
    @State private var reviewSentParts = 0
    @State private var notice: String?
    @State private var sheet: Sheet?
    @State private var startAfterSheet = false
    @State private var setupLink = ResearchSetupConfirmation()
    @FocusState private var focused: Bool

    #if DEBUG
    private static let launchArguments: Void = ResearchFlow.applyLaunchArguments()
    init() { _ = Self.launchArguments }
    #endif

    private var pack: PromptDrill.Pack { ResearchFlow.pack(packID) }
    private var keyboard: ResearchFlow.Keyboard {
        .init(added: keyboardSetup.keyboardAdded, fullAccess: keyboardSetup.fullAccess)
    }
    private var step: ResearchFlow.Step {
        ResearchFlow.step(keyboard: keyboard, uploadConnected: receiver != nil,
                          skippedKeyboard: skippedKeyboard, skippedUpload: skippedUpload)
    }
    /// Never pull the checklist over a session in progress.
    private var showsSetup: Bool { step != .train && stage == .idle }
    private var sentToday: Int {
        ResearchFlow.sentToday(storedDay: sentDay, count: sentCount, today: ResearchFlow.day())
    }
    /// Practice uploads as you type only with somewhere to send them.
    private var willAutoSend: Bool { autoSendDrills && receiver != nil }
    private var nowMS: Double { Date().timeIntervalSince1970 * 1000 }
    private var motion: Animation { HexMotion.stageAnimation(reduceMotion: reduceMotion) }

    var body: some View {
        NavigationStack {
            ZStack {
                HexTheme.bgDeep.ignoresSafeArea()
                if showsSetup {
                    ResearchSetupGate(keyboard: keyboard, receiver: receiver, step: step, notice: notice,
                                      skipKeyboard: { skippedKeyboard = true },
                                      skipUpload: { skippedUpload = true },
                                      receiverChanged: refreshReceiver)
                        .transition(.opacity)
                } else {
                    training.transition(.opacity)
                }
            }
            .animation(motion, value: showsSetup)
            .animation(motion, value: stage)
            .navigationTitle("Hex Research")
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(HexTheme.bgDeep, for: .navigationBar)
            // Typing has its own two-item bar; nothing else above the words.
            .toolbar(stage == .typing ? .hidden : .visible, for: .navigationBar)
            .toolbar { toolbar }
            .sheet(item: $sheet, onDismiss: sheetClosed) { destination in
                switch destination {
                case .preview(let item):
                    ResearchPreview(item: item, onSent: {
                        reviewSentParts += 1
                        recordSent()
                    }, onKeepTraining: { startAfterSheet = true })
                case .settings:
                    ResearchSettingsView(keyboard: keyboard, fullAccessOn: keyboardSetup.fullAccessOn,
                                         split: $split, receiverChanged: refreshReceiver)
                case .setup(let config):
                    ResearchSetupConfirmationView(config: config, confirmation: setupLink) { sheet = nil }
                }
            }
            .onOpenURL(perform: openSetupLink)
            .onAppear {
                uploader.onSent = recordSent
                // Drops a previous launch couldn't finish sending.
                if willAutoSend { uploader.resume() }
            }
            .onChange(of: scenePhase) { _, phase in
                // Leaving the app ends the session; its words still go out.
                if phase == .background, stage == .typing { finish() }
                if phase == .active {
                    logsOn = TypingLogSettings().isEnabled
                    refreshReceiver()
                    if willAutoSend { uploader.resume() }
                }
            }
        }
        .preferredColorScheme(.dark)
    }

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Button { sheet = .settings } label: {
                Image(systemName: "gearshape")
                    .overlay(alignment: .topTrailing) {
                        // Only when training without a working keyboard.
                        if !showsSetup && keyboard != .ready {
                            HexStatusDot(color: HexTheme.warmMic, size: 7).offset(x: 3, y: -2)
                        }
                    }
            }
            .accessibilityLabel("Settings")
            .accessibilityIdentifier("research-settings")
        }
    }

    @ViewBuilder
    private var training: some View {
        switch stage {
        case .idle: home
        case .typing: typing
        case .summary: summary
        }
    }

    // MARK: Home

    private var home: some View {
        VStack(spacing: 0) {
            packPills.padding(.top, 8)
            Spacer(minLength: 24)
            VStack(spacing: 10) {
                if split == .holdout {
                    Text("Holdout")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(HexTheme.warmMic)
                        .padding(.horizontal, 9).frame(height: 22)
                        .background(HexTheme.warmMic.opacity(0.14), in: Capsule())
                        .accessibilityLabel("Holdout prompts")
                        .accessibilityIdentifier("research-holdout-badge")
                }
                Text(pack.title)
                    .font(.system(size: 40, weight: .semibold, design: .rounded))
                    .foregroundStyle(HexTheme.textBase)
                Text(pack.hint)
                    .font(.callout)
                    .foregroundStyle(HexTheme.textMuted)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                Text(pack.sentences ? "\(pack.prompts(split).count) sentences · type until Done"
                                    : "\(pack.prompts(split).count) words · type until Done")
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textFaint)
                if let notice {
                    Text(notice)
                        .font(.footnote)
                        .foregroundStyle(HexTheme.textMuted)
                        .multilineTextAlignment(.center)
                        .padding(.top, 6)
                }
            }
            .padding(.horizontal, 28)
            Spacer(minLength: 24)
            VStack(spacing: 12) {
                Button("Start typing", action: startSession)
                    .buttonStyle(ResearchPrimaryButtonStyle())
                    .accessibilityIdentifier("research-start")
                Text(disclosure)
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("research-disclosure")
                if keyboard != .ready { keyboardStatus }
                uploadStatus
            }
            .padding(.horizontal, HexTheme.pageMargin + 4)
            .padding(.bottom, 12)
        }
    }

    private var disclosure: String {
        let sending = willAutoSend
            ? "Practice drills auto-send touch coordinates as you type (no messages or personal text)."
            : "Nothing leaves this iPhone until you review and send it."
        return logsOn ? sending : "Starting turns on local typing logs. " + sending
    }

    private var packPills: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(PromptDrill.packs) { candidate in
                    let selected = candidate.id == packID
                    Button {
                        withAnimation(HexMotion.settleAnimation(reduceMotion: reduceMotion)) { packID = candidate.id }
                    } label: {
                        Text(candidate.title)
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(selected ? HexTheme.textContrast : HexTheme.textMuted)
                            .padding(.horizontal, 14)
                            .frame(height: 34)
                            .background(selected ? HexTheme.bgContrast : Color.white.opacity(0.07), in: Capsule())
                            .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
            .padding(.horizontal, HexTheme.pageMargin + 4)
        }
        .hexHorizontalEdgeFade()
    }

    /// Training after Skip for now: says the keyboard isn't ready and reopens the checklist.
    private var keyboardStatus: some View {
        Button { skippedKeyboard = false } label: {
            HStack(spacing: 6) {
                HexStatusDot(color: HexTheme.warmMic, size: 6)
                Text("Keyboard: \(keyboard.status) · Finish setup")
                Image(systemName: "chevron.right").font(.caption2.weight(.semibold))
            }
            .font(.caption)
            .foregroundStyle(HexTheme.textMuted)
            .lineLimit(1)
            .minimumScaleFactor(0.85)
            .frame(minHeight: 32)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("research-keyboard-status")
    }

    private var uploadStatus: some View {
        Button { sheet = .settings } label: {
            HStack(spacing: 6) {
                HexStatusDot(color: receiver == nil ? HexTheme.textFaint : HexTheme.success, size: 6)
                Text(receiver.map { "Uploads to \($0.name)" } ?? "Uploads off · practice stays on this iPhone")
                if sentToday > 0 { Text("· \(sentToday) sent today") }
            }
            .font(.caption)
            .foregroundStyle(HexTheme.textMuted)
            .lineLimit(1)
            .minimumScaleFactor(0.85)
            .frame(minHeight: 32)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("research-upload-status")
    }

    // MARK: Typing

    @ViewBuilder
    private var typing: some View {
        if let stream {
            let states = stream.wordStates()
            VStack(alignment: .leading, spacing: 0) {
                typingBar(stream).padding(.top, 6)
                Spacer(minLength: 12)
                Text(lineText(stream, states))
                    .font(.system(size: 30, weight: .medium, design: .rounded))
                    .lineSpacing(8)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .id(stream.lineNumber)
                    .transition(.asymmetric(insertion: .opacity.combined(with: .offset(y: reduceMotion ? 0 : 14)),
                                            removal: .opacity))
                    .accessibilityLabel(stream.line.joined(separator: " "))
                    .accessibilityValue("Type \(stream.target)")
                    .accessibilityIdentifier("research-prompt")
                Text(stream.nextLine.joined(separator: " "))
                    .font(.system(size: 20, weight: .regular, design: .rounded))
                    .foregroundStyle(HexTheme.textFaint.opacity(0.7))
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 16)
                    .id("next-\(stream.lineNumber)")
                    .transition(.opacity)
                    .accessibilityLabel("Next: \(stream.nextLine.joined(separator: " "))")
                    .accessibilityIdentifier("research-next-line")
                Spacer(minLength: 16)
                // One field for the whole line: Backspace crosses spaces, and the keyboard
                // sees the words before the cursor as it would in Messages.
                TextField("", text: $input,
                          prompt: Text(stream.words == 0 ? "Start typing" : "").foregroundStyle(HexTheme.textFaint),
                          axis: .vertical)
                    .lineLimit(1...3)
                    .focused($focused)
                    .textInputAutocapitalization(.never)
                    .font(.system(size: 22, weight: .regular, design: .rounded))
                    .foregroundStyle(HexTheme.textBase)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 11)
                    .frame(minHeight: 48)
                    .background(Color.white.opacity(0.05), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .accessibilityLabel("Type the sentence with Hex Research Keyboard")
                    .accessibilityIdentifier("research-input")
                    .padding(.bottom, 10)
            }
            .padding(.horizontal, HexTheme.pageMargin + 4)
            .onChange(of: input) { _, text in
                guard stage == .typing else { return }
                type(text)
            }
            .task {
                focused = true
                try? await Task.sleep(for: .milliseconds(150))
                focused = true
            }
        }
    }

    private func typingBar(_ stream: ResearchFlow.Stream) -> some View {
        let stats = uploader.stats(session)
        let status = autoSends ? stats.pill(offline: uploader.offline) : nil
        // Warm only when something needs a look: offline, refused, or nothing capturing.
        let warns = autoSends && ((uploader.offline && stats.waitingBatches > 0) || stats.refusedBatches > 0
                                  || (stats.skippedWords > 0 && stats.sentWords == 0))
        return HStack(spacing: 10) {
            HStack(spacing: 6) {
                Text(stream.words == 1 ? "1 word" : "\(stream.words) words")
                if let status {
                    Text("·")
                    Text(status)
                }
            }
            .font(.footnote.weight(.medium))
            .monospacedDigit()
            .foregroundStyle(warns ? HexTheme.warmMic : HexTheme.textMuted)
            .padding(.horizontal, 11)
            .frame(height: 28)
            .background(Color.white.opacity(0.07), in: Capsule())
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("research-progress")
            Spacer()
            if stream.words >= 5, let wpm = stream.wordsPerMinute {
                Text("\(wpm) wpm")
                    .font(.footnote.weight(.medium))
                    .monospacedDigit()
                    .foregroundStyle(HexTheme.textFaint)
                    .contentTransition(.numericText())
            }
            Button("Done", action: finish)
                .font(.body.weight(.semibold))
                .foregroundStyle(HexTheme.textBase)
                .frame(minHeight: 44)
                .accessibilityIdentifier("research-done")
        }
    }

    /// The current line: typed words dimmed (a miss faintly warm), a skipped word struck
    /// through and faint so it's clear the highlight stayed on the word being typed, the
    /// active word bright and underlined, the rest waiting.
    private func lineText(_ stream: ResearchFlow.Stream, _ states: [ResearchFlow.Stream.WordState]) -> AttributedString {
        var text = AttributedString()
        for (index, word) in stream.line.enumerated() {
            if index > 0 { text += AttributedString(" ") }
            var run = AttributedString(word)
            switch states[index] {
            case .matched:
                run.foregroundColor = HexTheme.textFaint
            case .missed:
                run.foregroundColor = HexTheme.warmMic.opacity(0.38)
            case .skipped:
                run.foregroundColor = HexTheme.warmMic.opacity(0.26)
                run.strikethroughStyle = Text.LineStyle(pattern: .solid, color: HexTheme.warmMic.opacity(0.3))
            case .active:
                run.foregroundColor = HexTheme.textBase
                run.underlineStyle = Text.LineStyle(pattern: .solid, color: HexTheme.textMuted)
            case .waiting:
                run.foregroundColor = HexTheme.textMuted
            }
            text += run
        }
        return text
    }

    // MARK: Summary

    private var summary: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 24)
            if let finished {
                let stats = uploader.stats(finished.session)
                VStack(spacing: 20) {
                    VStack(spacing: 6) {
                        Text(finished.pack)
                            .font(.subheadline)
                            .foregroundStyle(HexTheme.textMuted)
                        Text(headline(finished, stats))
                            .font(.title2.weight(.semibold))
                            .foregroundStyle(HexTheme.textBase)
                    }
                    HStack(spacing: 0) {
                        ResearchStat(value: "\(finished.words)", label: "Words")
                        ResearchStat(value: ResearchFormat.percent(finished.accuracy), label: "Accuracy")
                        ResearchStat(value: finished.wordsPerMinute.map(String.init) ?? "–", label: "WPM")
                    }
                    .researchCard(padding: 16)
                    uploadLine(finished, stats)
                        .font(.footnote)
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("research-upload-line")
                }
                .padding(.horizontal, HexTheme.pageMargin + 4)
            }
            Spacer(minLength: 24)
            VStack(spacing: 10) {
                if case .ready(let item) = review, reviewSentParts < item.parts.count {
                    Button(reviewSentParts == 0 ? "Review & Send" : "Send the rest") { sheet = .preview(item) }
                        .buttonStyle(ResearchPrimaryButtonStyle())
                        .accessibilityIdentifier("research-review")
                    keepGoing(prominent: false)
                } else {
                    keepGoing(prominent: true)
                }
                Button("Change pack") { stage = .idle }
                    .buttonStyle(ResearchQuietButtonStyle())
                    .accessibilityIdentifier("research-change-pack")
            }
            .padding(.horizontal, HexTheme.pageMargin + 4)
            .padding(.bottom, 12)
        }
    }

    private func headline(_ finished: Finished, _ stats: DrillUploader.Stats) -> String {
        if finished.autoSends { return stats.headline(offline: uploader.offline) }
        if case .ready(let item) = review, reviewSentParts == item.parts.count { return "Session sent" }
        return "Session complete"
    }

    @ViewBuilder
    private func uploadLine(_ finished: Finished, _ stats: DrillUploader.Stats) -> some View {
        if finished.autoSends {
            VStack(spacing: 4) {
                HStack(spacing: 6) {
                    if stats.waitingBatches > 0 && !uploader.offline {
                        ProgressView().controlSize(.mini).tint(HexTheme.textMuted)
                    }
                    if let line = batchLine(stats) {
                        Text(line)
                            .foregroundStyle(stats.waitingBatches > 0 && uploader.offline ? HexTheme.warmMic
                                             : stats.waitingBatches == 0 && stats.sentBatches > 0 ? HexTheme.success
                                             : HexTheme.textMuted)
                    }
                }
                ForEach(stats.problems, id: \.self) { problem in
                    Text(problem).foregroundStyle(stats.refusedBatches > 0 ? HexTheme.danger : HexTheme.textMuted)
                }
            }
        } else {
            switch review {
            case .reading:
                HStack(spacing: 6) {
                    ProgressView().controlSize(.mini).tint(HexTheme.textMuted)
                    Text("Reading your session…").foregroundStyle(HexTheme.textMuted)
                }
            case .ready(let item):
                Text(reviewSentParts == item.parts.count
                     ? "Sent after your review."
                     : receiver == nil ? "Uploads are off. Review to export the JSON or connect uploads."
                     : "Nothing is sent until you review it.")
                    .foregroundStyle(reviewSentParts == item.parts.count ? HexTheme.success : HexTheme.textMuted)
            case .failed(let message):
                Text(message).foregroundStyle(HexTheme.textMuted)
            case nil:
                EmptyView()
            }
        }
    }

    private func batchLine(_ stats: DrillUploader.Stats) -> String? {
        let sent = "\(plural(stats.sentWords, "word", "words")) sent"
        guard stats.waitingBatches > 0 else { return stats.sentBatches > 0 ? sent + " ✓" : nil }
        if uploader.offline { return "\(sent) · \(stats.waitingBatches) saved, sending when you’re back online" }
        return "\(sent) · sending \(stats.waitingBatches) more"
    }

    private func plural(_ count: Int, _ one: String, _ many: String) -> String {
        "\(count) \(count == 1 ? one : many)"
    }

    private func keepGoing(prominent: Bool) -> some View {
        Button(action: startSession) {
            HStack(spacing: 6) {
                Text("Keep going")
                Image(systemName: "arrow.right").font(.footnote.weight(.semibold))
            }
        }
        .buttonStyle(ResearchPrimaryButtonStyle(prominent: prominent))
        .accessibilityIdentifier("research-keep-training")
    }

    // MARK: Actions

    private func startSession() {
        do {
            if vocabulary == nil { vocabulary = try PromptDrill.vocabulary() }
        } catch {
            notice = "Couldn’t load the prompt words. Reinstall Hex Research."
            stage = .idle
            return
        }
        // The keyboard only records while logs are on; the home screen says so before this tap.
        if !TypingLogSettings().isEnabled { TypingLogSettings().isEnabled = true }
        logsOn = true
        notice = nil
        review = nil
        reviewSentParts = 0
        input = ""
        session = UUID()
        autoSends = willAutoSend
        #if DEBUG
        stream = ResearchFlow.dealsInOrder
            ? ResearchFlow.Stream(pack: pack, split: split, startMS: nowMS, seed: 1, shuffle: false)
            : ResearchFlow.Stream(pack: pack, split: split, startMS: nowMS)
        #else
        stream = ResearchFlow.Stream(pack: pack, split: split, startMS: nowMS)
        #endif
        stage = .typing
        focused = true
    }

    /// Follows the field after every edit. A finished line leaves for upload at once, and the
    /// field keeps only what came in after its last word.
    private func type(_ text: String) {
        guard var current = stream, let vocabulary else { return }
        let carry = current.type(text, vocabulary: vocabulary, at: nowMS)
        if autoSends {
            while let batch = current.takeBatch() {
                uploader.enqueue(batch, session: session, split: current.split, vocabulary: vocabulary)
            }
        }
        if current.lineNumber != stream?.lineNumber {
            withAnimation(motion) { stream = current }
        } else {
            stream = current
        }
        if let carry, carry != input { input = carry }
    }

    /// Ends the session: dismissing the keyboard flushes its logger, then whatever's left
    /// goes out in the background, or into one review when auto-send is off.
    private func finish() {
        guard stage == .typing, var current = stream, let vocabulary else { return }
        let id = session, sends = autoSends, split = current.split
        // Before anything waits: iOS suspends an app moments after it leaves the screen, and
        // the last words still have to be read from the log, encoded and sent.
        if sends { uploader.holdBackground() }
        let batches = current.takeRest(vocabulary: vocabulary)
        stream = current
        focused = false
        input = ""
        guard current.words > 0 else {
            stage = .idle
            if sends { uploader.finish(id) }
            return
        }
        finished = Finished(session: id, pack: current.pack.title, words: current.words,
                            accuracy: current.accuracy, wordsPerMinute: current.wordsPerMinute, autoSends: sends)
        review = sends ? nil : .reading
        stage = .summary
        if sends {
            // Queued now, so the summary counts them; each still waits for its words to reach the log.
            for batch in batches {
                uploader.enqueue(batch, session: id, split: split, vocabulary: vocabulary)
            }
        }
        Task {
            // TypingLogger writes on dismiss; give its serial writer a turn.
            try? await Task.sleep(for: .milliseconds(400))
            if sends {
                uploader.finish(id)
                return
            }
            do {
                let item = try await ResearchSession.drill(batches, split: split, vocabulary: vocabulary)
                if session == id { review = .ready(item) }
            } catch let error as ResearchSieve.Failure {
                if session == id { review = .failed(error.localizedDescription) }
            } catch is ResearchKeychain.Failure {
                if session == id { review = .failed("Couldn’t open this app’s Keychain. Unlock your iPhone, then type again.") }
            } catch {
                if session == id { review = .failed("Couldn’t read the keyboard’s log.") }
            }
        }
    }

    private func recordSent() {
        let today = ResearchFlow.day()
        sentCount = ResearchFlow.sentToday(storedDay: sentDay, count: sentCount, today: today) + 1
        sentDay = today
    }

    private func refreshReceiver() { receiver = ResearchKeychain.receiverStatus() }

    private func sheetClosed() {
        refreshReceiver()
        logsOn = TypingLogSettings().isEnabled
        if startAfterSheet {
            startAfterSheet = false
            startSession()
        }
    }

    private func openSetupLink(_ url: URL) {
        // This entire root compiles only in HEXMobileResearch.
        guard url.scheme == "hexresearch" else { return }
        // A second link never replaces a receiver that's already waiting for confirmation.
        let waiting = setupLink.pending != nil
        setupLink.open(url)
        guard !waiting else { return }
        if let config = setupLink.pending {
            focused = false
            sheet = .setup(config)
        } else {
            notice = setupLink.error
        }
    }
}
#endif