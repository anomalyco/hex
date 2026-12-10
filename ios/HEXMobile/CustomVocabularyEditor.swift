import SwiftUI

/// The custom vocabulary list, on its own page (`CustomVocabularyPage`) from Settings › Dictation ›
/// Custom vocabulary and Settings › Keyboard › Custom vocabulary: one list, which dictation spells
/// (with its switch on) and the full keyboard never autocorrects away, completes and swipes. The
/// field comes first and the newest term right under it; the list is stored oldest first.
struct CustomVocabularyEditor: View {
    private let settings = CustomVocabularySettings()
    var footer = String(localized: "Fixes spelling, not words Hex mishears")

    @State private var terms: [String] = []
    @State private var draft = ""
    @State private var notice: String?

    private var isAtLimit: Bool {
        terms.count >= CustomVocabularySettings.maxTermCount
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            TextField("Add a word or phrase", text: $draft)
                .font(.callout)
                .foregroundStyle(HexTheme.textBase)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .onSubmit(add)
                .onChange(of: draft) { _, _ in
                    notice = nil
                }
                .disabled(isAtLimit)
                .padding(.horizontal, 12)
                .frame(minHeight: 38)
                .background(
                    HexTheme.layer01,
                    in: RoundedRectangle(
                        cornerRadius: HexTheme.controlRadius,
                        style: .continuous
                    )
                )
                .opacity(isAtLimit ? 0.5 : 1)

            if isAtLimit {
                Text("Up to 100 terms")
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
            }

            if let notice {
                Text(notice)
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
                    .fixedSize(horizontal: false, vertical: true)
            }

            // Newest first, right under the field: display order only.
            ForEach(terms.reversed(), id: \.self) { term in
                HStack(spacing: 10) {
                    Text(term)
                        .font(.callout)
                        .foregroundStyle(HexTheme.textBase)
                        .lineLimit(1)

                    Spacer(minLength: 8)

                    Button {
                        remove(term)
                    } label: {
                        Image(systemName: "xmark")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(HexTheme.textMuted)
                            .frame(width: 26, height: 26)
                            .background(HexTheme.layer02, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Remove \(term)")
                }
                .padding(.leading, 12)
                .padding(.trailing, 6)
                .frame(minHeight: 36)
                .background(
                    HexTheme.layer01,
                    in: RoundedRectangle(
                        cornerRadius: HexTheme.controlRadius,
                        style: .continuous
                    )
                )
            }

            Text(footer)
            .font(.footnote)
            .foregroundStyle(HexTheme.textMuted)
            .fixedSize(horizontal: false, vertical: true)
        }
        .onAppear {
            terms = settings.terms
        }
        .onReceive(NotificationCenter.default.publisher(for: .hexWordsListsDidChange)) { _ in
            terms = settings.terms
        }
    }

    private func add() {
        guard !isAtLimit else { return }
        let candidate = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !candidate.isEmpty else { return }

        guard candidate.count <= CustomVocabularySettings.maxTermLength else {
            notice = String(localized: "Too long")
            return
        }
        let key = VocabularySpelling.normalizedKey(candidate)
        guard key.count >= 2 else {
            notice = String(localized: "Needs at least two letters or digits")
            return
        }
        let isDuplicate = terms.contains {
            VocabularySpelling.normalizedKey($0) == key
        }
        guard !isDuplicate else {
            notice = String(localized: "Already in the list")
            return
        }

        let updated = CustomVocabularySettings.sanitize(terms + [candidate])
        terms = updated
        settings.terms = updated
        draft = ""
        notice = nil
    }

    private func remove(_ term: String) {
        terms.removeAll { $0 == term }
        settings.terms = terms
        notice = nil
    }
}

/// Settings › Keyboard › Custom vocabulary: how many words the list holds, opening its page.
struct KeyboardVocabularyRow: View {
    var body: some View {
        CustomVocabularyRow(
            title: String(localized: "Custom vocabulary"),
            detail: { count in
                count == 0
                    ? String(localized: "Words autocorrect keeps and suggests")
                    : String(localized: "\(count) words autocorrect keeps and suggests")
            },
            footer: String(localized: "Hold a word you typed in the keyboard's suggestions to add it. Dictation spells these too while Custom vocabulary is on.")
        )
    }
}

/// Settings › Dictation › Custom vocabulary, while it's on: how many terms the list holds,
/// opening the same page as Keyboard's row. The list stays off this page so a long one
/// doesn't push Speech model and Microphone down (TestFlight: "a bit difficult to scroll").
struct DictationVocabularyRow: View {
    var body: some View {
        CustomVocabularyRow(
            title: String(localized: "Vocabulary"),
            detail: { count in
                count == 0
                    ? String(localized: "Add a word or phrase")
                    : HexWordsReviewSheet.terms(count)
            },
            footer: String(localized: "Fixes spelling, not words Hex mishears")
        )
    }
}

/// A row giving how many terms the list holds, opening `CustomVocabularyPage`.
private struct CustomVocabularyRow: View {
    let title: String
    let detail: (Int) -> String
    /// The page's note under the list: each row keeps the one its page always had.
    let footer: String

    @State private var count = CustomVocabularySettings().terms.count
    @State private var showsPage = false

    var body: some View {
        Button {
            showsPage = true
        } label: {
            HStack(spacing: 12) {
                SettingsRowLabel(title: title, detail: detail(count))
                Spacer(minLength: 8)
                Image(systemName: "chevron.right")
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(HexTheme.textMuted)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .frame(minHeight: 50)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .navigationDestination(isPresented: $showsPage) {
            CustomVocabularyPage(footer: footer)
        }
        .onAppear(perform: reload)
        .onChange(of: showsPage) { _, shown in
            if !shown { reload() }
        }
        // An import or its Undo changes the list without opening the page.
        .onReceive(NotificationCenter.default.publisher(for: .hexWordsListsDidChange)) { _ in reload() }
    }

    private func reload() {
        count = CustomVocabularySettings().terms.count
    }
}

/// The list's own page, the same from Dictation and Keyboard.
struct CustomVocabularyPage: View {
    var footer: String

    var body: some View {
        SettingsPageScaffold(title: "Custom vocabulary") {
            SettingsCard {
                CustomVocabularyEditor(footer: footer)
                    .padding(16)
            }
        }
    }
}
