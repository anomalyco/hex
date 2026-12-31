import SwiftUI

/// Transcript or Notes, the width of the page. The raised half slides to the one picked.
struct MeetingSwitcher: View {
    let isNotes: Bool
    /// Notes has something in it.
    let hasNotes: Bool
    let choose: (Bool) -> Void
    @Namespace private var space
    @ScaledMetric(relativeTo: .subheadline) private var height: CGFloat = 34

    var body: some View {
        HStack(spacing: 0) {
            half("Transcript", "tab-transcript", isChosen: !isNotes) { choose(false) }
            half("Notes", "tab-notes", isChosen: isNotes, dot: hasNotes) { choose(true) }
        }
        .padding(3)
        .background {
            Capsule()
                .fill(Color.white.opacity(0.055))
                .overlay { Capsule().strokeBorder(Color.white.opacity(0.055), lineWidth: MeetingMetric.hairline) }
        }
        .sensoryFeedback(.selection, trigger: isNotes)
    }

    private func half(
        _ title: LocalizedStringKey, _ target: String, isChosen: Bool, dot: Bool = false, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Text(title)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(isChosen ? MeetingInk.primary : MeetingInk.secondary)
                .overlay(alignment: .trailing) {
                    if dot {
                        Circle()
                            .fill(isChosen ? HexTheme.warmPearl.opacity(0.9) : MeetingInk.tertiary)
                            .frame(width: 4.5, height: 4.5)
                            .offset(x: 11)
                    }
                }
                .frame(maxWidth: .infinity, minHeight: height)
                .background {
                    if isChosen {
                        Capsule()
                            .fill(LinearGradient(
                                colors: [Color.white.opacity(0.165), Color.white.opacity(0.115)], startPoint: .top, endPoint: .bottom
                            ))
                            .overlay { Capsule().strokeBorder(.meetingEdge(strength: 1.4), lineWidth: MeetingMetric.hairline) }
                            .shadow(color: .black.opacity(0.3), radius: 5, y: 2)
                            .matchedGeometryEffect(id: "half", in: space)
                    }
                }
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .meetingDemoTarget(target)
        .accessibilityAddTraits(isChosen ? .isSelected : [])
    }
}

/// Finds words in the transcript, over it.
struct MeetingFindBar: View {
    @Binding var query: String
    let current: Int
    let total: Int
    let step: (Int) -> Void
    let close: () -> Void
    @FocusState private var typing: Bool

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(MeetingInk.secondary)
                .padding(.trailing, 5)
            TextField("Find in transcript", text: $query)
                .font(.callout)
                .foregroundStyle(MeetingInk.primary)
                .tint(HexTheme.warmPearl)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .focused($typing)
                .onSubmit { step(1) }
            if !query.isEmpty {
                Text("\(current) of \(total)")
                    .font(.footnote)
                    .monospacedDigit()
                    .foregroundStyle(MeetingInk.secondary)
                    .fixedSize()
                    .padding(.trailing, 4)
            }
            arrow("chevron.up", "Previous match") { step(-1) }
            arrow("chevron.down", "Next match") { step(1) }
            Button(action: close) {
                Image(systemName: "xmark")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(MeetingInk.primary)
                    .frame(width: 34, height: 34)
                    .background { Circle().fill(Color.white.opacity(0.12)) }
            }
            .buttonStyle(MeetingPressStyle())
            .accessibilityLabel("Done")
        }
        .padding(.leading, 18)
        .padding(.trailing, 8)
        .frame(height: 50)
        .frame(maxWidth: 460)
        .meetingGlass(in: Capsule())
        .onAppear {
            #if DEBUG
            if MeetingsFixture.scene == "detail-find" { return }
            #endif
            typing = true
        }
    }

    private func arrow(_ icon: String, _ label: LocalizedStringKey, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(total > 0 ? MeetingInk.primary : MeetingInk.tertiary)
                .frame(width: 32, height: 40)
                .contentShape(Rectangle())
        }
        .buttonStyle(MeetingPressStyle())
        .disabled(total == 0)
        .accessibilityLabel(label)
    }
}
