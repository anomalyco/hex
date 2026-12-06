#if HEX_RESEARCH
import SwiftUI
import UIKit

/// The research app's one screen: a setup checklist until the keyboard is on, then
/// pick a pack and type. Rounds loop; every upload goes through `ResearchPreview`.
/// A real system text input: no replica keyboard or synthesized touch measurements.
struct TypingLabView: View {
    private enum Stage: Equatable { case idle, typing, reading, done, failed }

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
    @State private var stage = Stage.idle
    @State private var round: ResearchFlow.Round?
    @State private var vocabulary: PromptDrill.Vocabulary?
    @State private var input = ""
    /// When `input` last changed without committing: where a word ends when the next one
    /// arrives with its space, so the next word's touches stay out of its window.
    @State private var lastEditMS: Double = 0
    @State private var completed: ResearchPreviewItem?
    @State private var sentIDs: Set<UUID> = []
    @State private var failure: String?
    @State private var notice: String?
    @State private var roundsThisSession = 0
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
    /// Never pull the checklist over a round in progress.
    private var showsSetup: Bool { step != .train && stage == .idle }
    private var sentToday: Int {
        ResearchFlow.sentToday(storedDay: sentDay, count: sentCount, today: ResearchFlow.day())
    }
    private var completedSent: Bool { completed.map { sentIDs.contains($0.id) } ?? false }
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
            .toolbar { toolbar }
            .sheet(item: $sheet, onDismiss: sheetClosed) { destination in
                switch destination {
                case .preview(let item):
                    ResearchPreview(item: item, onSent: { recordSent(item.id) },
                                    onKeepTraining: { startAfterSheet = true })
                case .settings:
                    ResearchSettingsView(keyboard: keyboard, fullAccessOn: keyboardSetup.fullAccessOn,
                                         split: $split, receiverChanged: refreshReceiver)
                case .setup(let config):
                    ResearchSetupConfirmationView(config: config, confirmation: setupLink) { sheet = nil }
                }
            }
            .onOpenURL(perform: openSetupLink)
            .onChange(of: scenePhase) { _, phase in
                if phase == .background, stage == .typing {
                    endRound()
                    notice = "Paused when you left the app. Start again when you’re ready."
                }
                if phase == .active {
                    logsOn = TypingLogSettings().isEnabled
                    refreshReceiver()
                }
            }
        }
        .preferredColorScheme(.dark)
    }

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            if stage == .typing {
                Button("End") { endRound() }
                    .accessibilityIdentifier("research-end-round")
            } else {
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
    }

    @ViewBuilder
    private var training: some View {
        switch stage {
        case .idle: home
        case .typing: typing
        case .reading:
            ProgressView("Reading your round…")
                .tint(HexTheme.textMuted)
                .foregroundStyle(HexTheme.textMuted)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .done, .failed: finished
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
                Text("\(pack.words(split).count) words")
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
                Button("Start training", action: startRound)
                    .buttonStyle(ResearchPrimaryButtonStyle())
                    .accessibilityIdentifier("research-start")
                Text(logsOn
                     ? "Nothing leaves this iPhone until you review and send it."
                     : "Starting turns on local typing logs. Nothing leaves this iPhone until you review and send it.")
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                if keyboard != .ready { keyboardStatus }
                uploadStatus
            }
            .padding(.horizontal, HexTheme.pageMargin + 4)
            .padding(.bottom, 12)
        }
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
                Text(receiver.map { "Uploads to \($0.name)" } ?? "Uploads off · rounds stay on this iPhone")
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
        if let round {
            let isLast = round.attempts.count + 1 == round.prompts.count
            VStack(spacing: 0) {
                HStack(spacing: 10) {
                    Text(round.pack.title)
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(HexTheme.textMuted)
                    if round.split == .holdout {
                        Text("Holdout").font(.caption.weight(.semibold)).foregroundStyle(HexTheme.warmMic)
                    }
                    Spacer()
                    HStack(spacing: 5) {
                        ForEach(round.prompts.indices, id: \.self) { index in
                            Circle()
                                .fill(index < round.attempts.count ? HexTheme.textBase
                                      : index == round.attempts.count ? HexTheme.textMuted : Color.white.opacity(0.14))
                                .frame(width: 6, height: 6)
                        }
                    }
                    .accessibilityHidden(true)
                    Text("\(round.position) / \(round.prompts.count)")
                        .font(.subheadline)
                        .monospacedDigit()
                        .foregroundStyle(HexTheme.textMuted)
                }
                .padding(.top, 8)
                Spacer(minLength: 12)
                Text(round.target ?? "")
                    .font(.system(size: 56, weight: .semibold, design: .rounded))
                    .foregroundStyle(HexTheme.textBase)
                    .lineLimit(1)
                    .minimumScaleFactor(0.4)
                    .id(round.position)
                    .transition(.asymmetric(insertion: .opacity.combined(with: .offset(y: reduceMotion ? 0 : 10)),
                                            removal: .opacity))
                    .accessibilityLabel("Type \(round.target ?? "")")
                    .accessibilityIdentifier("research-prompt")
                Text(round.pack.hint)
                    .font(.callout)
                    .foregroundStyle(HexTheme.textMuted)
                    .multilineTextAlignment(.center)
                    .padding(.top, 10)
                Spacer(minLength: 12)
                HStack(spacing: 10) {
                    TextField("", text: $input, prompt: Text("Type, then space").foregroundStyle(HexTheme.textFaint),
                              axis: .vertical)
                        .lineLimit(1...2)
                        .focused($focused)
                        .textInputAutocapitalization(.never)
                        .font(.title3)
                        .foregroundStyle(HexTheme.textBase)
                        .padding(.horizontal, 16)
                        .frame(minHeight: 52)
                        .background(HexTheme.bgBase, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                        .overlay {
                            RoundedRectangle(cornerRadius: 14, style: .continuous)
                                .strokeBorder(focused ? HexTheme.borderStrong : HexTheme.borderWeak)
                        }
                        .accessibilityLabel("Type the word with Hex Research Keyboard")
                        .accessibilityIdentifier("research-input")
                    Button { commit(input + " ", at: nowMS) } label: {
                        Image(systemName: isLast ? "checkmark" : "arrow.right")
                            .font(.body.weight(.semibold))
                            .foregroundStyle(HexTheme.textContrast)
                            .frame(width: 52, height: 52)
                            .background(HexTheme.bgContrast, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .disabled(input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .opacity(input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? 0.35 : 1)
                    .accessibilityLabel(isLast ? "Finish round" : "Next word")
                    .accessibilityIdentifier("research-next")
                }
                .padding(.bottom, 12)
            }
            .padding(.horizontal, HexTheme.pageMargin + 4)
            // Space or Return commits the word; the arrow button does the same for swipe or voice.
            .onChange(of: input) { _, text in
                guard let next = ResearchFlow.commitment(text) else {
                    lastEditMS = nowMS
                    return
                }
                commit(text, at: next.rest.isEmpty ? nowMS : lastEditMS)
            }
            .task {
                focused = true
                try? await Task.sleep(for: .milliseconds(150))
                focused = true
            }
        }
    }

    // MARK: Finished round

    private var finished: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 24)
            if stage == .done, let completed {
                VStack(spacing: 20) {
                    VStack(spacing: 6) {
                        Image(systemName: completedSent ? "checkmark.circle.fill" : "checkmark.circle")
                            .font(.system(size: 34, weight: .regular))
                            .foregroundStyle(HexTheme.success)
                        Text(completedSent ? "Round sent" : "Round complete")
                            .font(.title2.weight(.semibold))
                            .foregroundStyle(HexTheme.textBase)
                        Text("Round \(roundsThisSession) · \(round?.pack.title ?? pack.title)")
                            .font(.subheadline)
                            .foregroundStyle(HexTheme.textMuted)
                    }
                    HStack(spacing: 0) {
                        ResearchStat(value: "\(completed.summary.words)", label: "Words")
                        ResearchStat(value: "\(completed.summary.touches)", label: "Touches")
                        ResearchStat(value: ResearchFormat.milliseconds(completed.summary.p50Us), label: "Median decode")
                    }
                    .researchCard(padding: 16)
                }
                .padding(.horizontal, HexTheme.pageMargin + 4)
            } else {
                VStack(spacing: 8) {
                    Image(systemName: "exclamationmark.circle")
                        .font(.system(size: 30))
                        .foregroundStyle(HexTheme.warmMic)
                    Text("Couldn’t read this round")
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(HexTheme.textBase)
                    Text(failure ?? "")
                        .font(.callout)
                        .foregroundStyle(HexTheme.textMuted)
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, 28)
            }
            Spacer(minLength: 24)
            VStack(spacing: 10) {
                if stage == .done, let completed, !completedSent {
                    Button("Review & Send") { sheet = .preview(completed) }
                        .buttonStyle(ResearchPrimaryButtonStyle())
                        .accessibilityIdentifier("research-review")
                    keepTraining(prominent: false)
                    Text("Keep training without review and this round isn’t sent.")
                        .font(.footnote)
                        .foregroundStyle(HexTheme.textFaint)
                        .multilineTextAlignment(.center)
                } else if stage == .done {
                    keepTraining(prominent: true)
                } else {
                    Button("Read again", action: readRound)
                        .buttonStyle(ResearchPrimaryButtonStyle())
                    keepTraining(prominent: false)
                }
                if sentToday > 0 {
                    Text(sentToday == 1 ? "1 round sent today" : "\(sentToday) rounds sent today")
                        .font(.caption)
                        .foregroundStyle(HexTheme.textMuted)
                        .padding(.top, 2)
                }
            }
            .padding(.horizontal, HexTheme.pageMargin + 4)
            .padding(.bottom, 12)
        }
    }

    private func keepTraining(prominent: Bool) -> some View {
        Button(action: startRound) {
            HStack(spacing: 6) {
                Text("Keep training")
                Image(systemName: "arrow.right").font(.footnote.weight(.semibold))
            }
        }
        .buttonStyle(ResearchPrimaryButtonStyle(prominent: prominent))
        .accessibilityIdentifier("research-keep-training")
    }

    // MARK: Actions

    private func startRound() {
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
        failure = nil
        completed = nil
        input = ""
        lastEditMS = nowMS
        round = ResearchFlow.Round(pack: pack, split: split, startMS: lastEditMS)
        stage = .typing
        focused = true
    }

    /// Closes the current word's window at `endMS` and keeps any next word that came with it.
    private func commit(_ text: String, at endMS: Double) {
        guard var current = round, let vocabulary, let next = ResearchFlow.commitment(text) else { return }
        guard current.commit(next.word, vocabulary: vocabulary, at: endMS) else { return }
        lastEditMS = endMS
        input = current.isFinished ? "" : next.rest
        withAnimation(motion) { round = current }
        if current.isFinished { readRound() }
    }

    private func endRound() {
        focused = false
        round = nil
        input = ""
        stage = .idle
    }

    private func readRound() {
        guard let round, let vocabulary, round.isFinished else { return }
        focused = false
        failure = nil
        stage = .reading
        Task {
            // Resigning the field flushes the keyboard's logger. Give its serial writer a turn;
            // an incomplete write fails closed and offers Read again.
            try? await Task.sleep(for: .milliseconds(350))
            do {
                let item = try await ResearchSession.round(round, vocabulary: vocabulary)
                roundsThisSession += 1
                completed = item
                stage = .done
            } catch let error as ResearchSieve.Failure {
                failure = error.localizedDescription
                stage = .failed
            } catch is ResearchKeychain.Failure {
                failure = "Couldn’t open this app’s Keychain. Unlock your iPhone, then read again."
                stage = .failed
            } catch {
                failure = "Couldn’t read the keyboard’s log. Wait a moment, then read again."
                stage = .failed
            }
        }
    }

    private func recordSent(_ id: UUID) {
        sentIDs.insert(id)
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
            startRound()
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