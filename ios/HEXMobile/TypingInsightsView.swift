import SwiftUI

/// What Learn how I type has gathered so far, with a way to edit individual word fixes or erase all of it.
struct TypingInsightsView: View {
    private static let collapsedFixLimit = 5

    @State private var snapshot = TypingJournalSnapshot()
    @State private var disabledFixes: Set<String> = []
    @State private var showingAllFixes = false
    @State private var editingFix: TypingJournalFix?
    @State private var confirmingDelete = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(summary)
                .font(.footnote)
                .foregroundStyle(HexTheme.textMuted)

            if !dictationFixes.isEmpty {
                section("Dictation fixes Hex learned") {
                    ForEach(dictationFixes) { fix in
                        Toggle(isOn: isApplied(fix)) {
                            HStack {
                                Text("\(fix.heard) → \(fix.meant)")
                                    .font(.subheadline)
                                    .foregroundStyle(HexTheme.textBase)
                                Spacer()
                                Text("\(fix.count)×")
                                    .font(.footnote)
                                    .foregroundStyle(HexTheme.textMuted)
                            }
                        }
                        .tint(HexTheme.success)
                    }
                }
            }

            if !snapshot.dictationOutcomes.isEmpty {
                section("Dictation") {
                    row(String(localized: "Kept as is"), detail: share(of: .kept))
                    row(String(localized: "Edited"), detail: share(of: .edited))
                }
            }

            if !allTypingFixes.isEmpty {
                section("Words you fix most") {
                    ForEach(visibleTypingFixes) { fix in
                        typingFixRow(fix)
                    }
                    if allTypingFixes.count > Self.collapsedFixLimit {
                        Button {
                            showingAllFixes.toggle()
                        } label: {
                            Text(
                                showingAllFixes
                                    ? String(localized: "Show fewer")
                                    : String(localized: "Show all (\(allTypingFixes.count))")
                            )
                            .font(.footnote.weight(.medium))
                            .foregroundStyle(HexTheme.textMuted)
                            .padding(.vertical, 2)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }

            if !missedKeys.isEmpty {
                section("Where you tap off-center") {
                    ForEach(missedKeys, id: \.key) { item in
                        row(item.key.uppercased(), detail: item.direction)
                    }
                }
            }

            Button(role: .destructive) {
                confirmingDelete = true
            } label: {
                Text("Delete what Hex learned")
                    .font(.subheadline.weight(.medium))
            }
            .disabled(snapshot.isEmpty && disabledFixes.isEmpty)
            .confirmationDialog("Delete what Hex learned?", isPresented: $confirmingDelete) {
                Button("Delete", role: .destructive) {
                    TypingJournal.delete()
                    AdaptiveTouchSettings().requestReset()
                    reload()
                }
            }
        }
        .onAppear(perform: reload)
        .sheet(item: $editingFix) { fix in
            TypingFixEditSheet(
                fix: fix,
                onSave: { toTyped, toFinal in
                    TypingJournal.updateTypingFix(
                        fromTyped: fix.typed,
                        fromFinal: fix.final,
                        toTyped: toTyped,
                        toFinal: toFinal
                    )
                    reload()
                },
                onRemove: {
                    TypingJournal.removeTypingFix(typed: fix.typed, final: fix.final)
                    reload()
                }
            )
        }
    }

    private var summary: String {
        if snapshot.isEmpty {
            return String(localized: "Nothing learned yet")
        }
        let taps = snapshot.tapCount
        let fixes = snapshot.corrections.filter(\.teaches).count
        let dictations = snapshot.dictationOutcomes.count
        return dictations == 1
            ? String(localized: "\(taps) taps, \(fixes) typing fixes and 1 dictation learned")
            : String(localized: "\(taps) taps, \(fixes) typing fixes and \(dictations) dictations learned")
    }

    /// Learned fixes, most used first; each can be switched off. With Learn each language
    /// separately on, every language's are listed, so a fix only one language learned shows too.
    private var dictationFixes: [DictationLearnedFix] {
        let learned = TypingJournalSettings().learnsPerLanguage
            ? snapshot.learnedDictationFixesByLanguage()
            : snapshot.learnedDictationFixes
        return Array(learned
            .sorted { $0.count == $1.count ? $0.id < $1.id : $0.count > $1.count }
            .prefix(12))
    }

    private func isApplied(_ fix: DictationLearnedFix) -> Binding<Bool> {
        Binding(
            get: { !disabledFixes.contains(fix.id) },
            set: { applied in
                if applied {
                    disabledFixes.remove(fix.id)
                } else {
                    disabledFixes.insert(fix.id)
                }
                TypingJournalSettings().disabledDictationFixes = disabledFixes
            }
        )
    }

    private func share(of outcome: DictationOutcome) -> String {
        let total = snapshot.dictationOutcomes.count
        guard total > 0 else { return "–" }
        let percent = (Double(snapshot.count(of: outcome)) / Double(total) * 100).rounded()
        return "\(Int(percent))%"
    }

    private var allTypingFixes: [TypingJournalFix] {
        snapshot.typingFixes
    }

    private var visibleTypingFixes: [TypingJournalFix] {
        if showingAllFixes || allTypingFixes.count <= Self.collapsedFixLimit {
            return allTypingFixes
        }
        return Array(allTypingFixes.prefix(Self.collapsedFixLimit))
    }

    private var missedKeys: [(key: String, direction: String)] {
        snapshot.keys
            .filter { $0.value.count >= 20 }
            .map { (key: $0.key, offset: $0.value.meanOffset) }
            .filter { hypot($0.offset.dx, $0.offset.dy) >= 0.12 }
            .sorted { hypot($0.offset.dx, $0.offset.dy) > hypot($1.offset.dx, $1.offset.dy) }
            .prefix(4)
            .map { item in
                let right = abs(item.offset.dx) < 0.08 ? nil : item.offset.dx > 0
                let low = abs(item.offset.dy) < 0.08 ? nil : item.offset.dy > 0
                return (key: item.key, direction: Self.direction(low: low, right: right))
            }
    }

    /// "low and right": where taps land from the key's centre, empty when they're centred.
    private static func direction(low: Bool?, right: Bool?) -> String {
        switch (low, right) {
        case (true?, true?): String(localized: "low and right")
        case (true?, false?): String(localized: "low and left")
        case (false?, true?): String(localized: "high and right")
        case (false?, false?): String(localized: "high and left")
        case (true?, nil): String(localized: "low")
        case (false?, nil): String(localized: "high")
        case (nil, true?): String(localized: "right")
        case (nil, false?): String(localized: "left")
        case (nil, nil): ""
        }
    }

    private func reload() {
        snapshot = TypingJournal.load(from: FileManager.default
            .containerURL(forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup)?
            .appendingPathComponent(TypingJournal.fileName))
        disabledFixes = TypingJournalSettings().disabledDictationFixes
        if snapshot.typingFixes.count <= Self.collapsedFixLimit {
            showingAllFixes = false
        }
    }

    private func section<Content: View>(_ title: LocalizedStringKey, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.footnote.weight(.medium))
                .foregroundStyle(HexTheme.textMuted)
            content()
        }
    }

    private func row(_ title: String, detail: String) -> some View {
        HStack {
            Text(title)
                .font(.subheadline)
                .foregroundStyle(HexTheme.textBase)
            Spacer()
            Text(detail)
                .font(.footnote)
                .foregroundStyle(HexTheme.textMuted)
        }
    }

    private func typingFixRow(_ fix: TypingJournalFix) -> some View {
        HStack(spacing: 8) {
            Button {
                editingFix = fix
            } label: {
                HStack(spacing: 8) {
                    Text(verbatim: fix.label)
                        .font(.subheadline)
                        .foregroundStyle(HexTheme.textBase)
                        .multilineTextAlignment(.leading)
                    Spacer(minLength: 8)
                    Text("\(fix.count)×")
                        .font(.footnote)
                        .foregroundStyle(HexTheme.textMuted)
                }
                .frame(minHeight: 30)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(String(localized: "Edit \(fix.label)"))
            .accessibilityValue("\(fix.count)×")

            Button {
                TypingJournal.removeTypingFix(typed: fix.typed, final: fix.final)
                reload()
            } label: {
                Image(systemName: "xmark")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(HexTheme.textMuted)
                    .frame(width: 22, height: 22)
                    .background(HexTheme.layer02, in: Circle())
                    .frame(width: 30, height: 30, alignment: .trailing)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(String(localized: "Remove \(fix.label)"))
        }
    }
}

private struct TypingFixEditSheet: View {
    private enum Field {
        case typed
        case final
    }

    let fix: TypingJournalFix
    let onSave: (String, String) -> Void
    let onRemove: () -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var typed: String
    @State private var final: String
    @FocusState private var focusedField: Field?

    init(
        fix: TypingJournalFix,
        onSave: @escaping (String, String) -> Void,
        onRemove: @escaping () -> Void
    ) {
        self.fix = fix
        self.onSave = onSave
        self.onRemove = onRemove
        _typed = State(initialValue: fix.typed)
        _final = State(initialValue: fix.final)
    }

    private var trimmedTyped: String {
        typed.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var trimmedFinal: String {
        final.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var isValid: Bool {
        !trimmedTyped.isEmpty && !trimmedFinal.isEmpty && trimmedTyped != trimmedFinal
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    SettingsCard {
                        fieldRow(
                            title: String(localized: "Typed"),
                            text: $typed,
                            field: .typed,
                            submitLabel: .next
                        ) {
                            focusedField = .final
                        }
                        SettingsDivider()
                        fieldRow(
                            title: String(localized: "Fixed to"),
                            text: $final,
                            field: .final,
                            submitLabel: .done
                        ) {
                            if isValid { save() }
                        }
                    }

                    SettingsCard {
                        Button(role: .destructive) {
                            onRemove()
                            dismiss()
                        } label: {
                            Text("Remove fix")
                                .font(.body)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 16)
                                .padding(.vertical, 13)
                                .contentShape(Rectangle())
                        }
                    }
                }
                .frame(maxWidth: HexLayout.compactColumn)
                .padding(.horizontal, HexTheme.pageMargin)
                .padding(.top, 8)
                .padding(.bottom, 24)
                .frame(maxWidth: .infinity)
            }
            .scrollBounceBehavior(.basedOnSize)
            .background(HexTheme.bgDeep.ignoresSafeArea())
            .navigationTitle("Edit fix")
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(HexTheme.bgDeep, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { save() }
                        .fontWeight(.semibold)
                        .disabled(!isValid)
                }
            }
        }
        .presentationDetents([.medium])
        .presentationDragIndicator(.visible)
        .presentationBackground(HexTheme.bgDeep)
        .preferredColorScheme(.dark)
        .onAppear {
            focusedField = .final
        }
    }

    private func fieldRow(
        title: String,
        text: Binding<String>,
        field: Field,
        submitLabel: SubmitLabel,
        onSubmit: @escaping () -> Void
    ) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.footnote.weight(.medium))
                .foregroundStyle(HexTheme.textMuted)
            TextField(title, text: text)
                .font(.body)
                .foregroundStyle(HexTheme.textBase)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .focused($focusedField, equals: field)
                .submitLabel(submitLabel)
                .onSubmit(onSubmit)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
    }

    private func save() {
        guard isValid else { return }
        onSave(trimmedTyped, trimmedFinal)
        dismiss()
    }
}
