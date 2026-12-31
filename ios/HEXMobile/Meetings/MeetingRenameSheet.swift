import SwiftUI

/// Who a voice belongs to. Every line they said follows.
struct MeetingRenameSheet: View {
    @Environment(\.dismiss) private var dismiss
    let controller: MeetingsController
    let meeting: Meeting
    let speaker: MeetingSpeaker
    @State private var name = ""
    @FocusState private var typing: Bool
    @ScaledMetric(relativeTo: .body) private var height: CGFloat = 256

    private var color: Color { MeetingPalette.color(speaker) }
    private var share: MeetingTalk.Share? { MeetingTalk.shares(meeting).first { $0.id == speaker.id } }
    /// What the voice is called without a name of its own.
    private var number: String { speaker.renamed("").name }

    /// `You`, then the names given in other meetings, newest first, without the ones taken here.
    private var suggestions: [String] {
        let taken = Set(meeting.manifest.speakers.map(\.name))
        let known = controller.meetings.flatMap(\.manifest.speakers).filter { $0.from == .user }.map(\.name)
        var seen = taken
        return ([MeetingSpeakerName.you] + known).filter { seen.insert($0).inserted }.prefix(8).map { $0 }
    }

    /// Something they said, to know them by.
    private var quote: MeetingLine? {
        let said = meeting.lines.filter { $0.speaker == speaker.id }
        // As much as two lines hold.
        return said.filter { $0.text.count <= 84 }.max { $0.text.count < $1.text.count } ?? said.min { $0.text.count < $1.text.count }
    }

    private var isChanged: Bool {
        name.trimmingCharacters(in: .whitespaces) != (speaker.from == .voice ? "" : speaker.name)
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 18) {
                if let quote { said(quote) }
                field
                if !suggestions.isEmpty { chips }
            }
            // Whole, and in one piece, while the sheet is still on its way up.
            .fixedSize(horizontal: false, vertical: true)
            .geometryGroup()
            .padding(.horizontal, 20)
            .padding(.top, 10)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .principal) { heading }
                ToolbarItem(placement: .confirmationAction) { saveButton }
            }
        }
        .presentationDetents([.height(min(height, 380))])
        .presentationCornerRadius(34)
        .presentationBackground(HexTheme.layer01)
        .preferredColorScheme(.dark)
        .tint(HexTheme.textBase)
        .onAppear {
            if speaker.from != .voice { name = speaker.name }
            typing = true
        }
        #if DEBUG
        .onChange(of: MeetingsDirector.shared.typed) { _, typed in name = typed }
        .onChange(of: MeetingsDirector.shared.renaming) { _, speaker in
            if speaker == nil { save() }
        }
        #endif
    }

    private var heading: some View {
        VStack(spacing: 2) {
            HStack(spacing: 7) {
                Circle().fill(color).frame(width: 8, height: 8)
                Text(speaker.name)
                    .font(.headline)
                    .foregroundStyle(MeetingInk.primary)
                    .lineLimit(1)
            }
            if let share {
                Text(verbatim: "\(MeetingFormat.turns(share.turns)) · \((Double(share.percent) / 100).formatted(.percent.precision(.fractionLength(0))))")
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(MeetingInk.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var saveButton: some View {
        if #available(iOS 26.0, *), isChanged {
            Button("Save", action: save)
                .fontWeight(.semibold)
                .buttonStyle(.glassProminent)
                .tint(HexTheme.warmPearl)
                .foregroundStyle(HexTheme.textContrast)
        } else {
            Button("Save", action: save)
                .fontWeight(.semibold)
                .disabled(!isChanged)
        }
    }

    private func said(_ line: MeetingLine) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Capsule()
                .fill(color)
                .frame(width: 2)
            Text(verbatim: "“\(line.text)”")
                .font(.subheadline)
                .lineSpacing(3)
                .foregroundStyle(MeetingInk.page.opacity(0.86))
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(verbatim: MeetingFormat.moment(line.startMS))
                .font(.caption)
                .monospacedDigit()
                .foregroundStyle(MeetingInk.tertiary)
                .padding(.top, 2)
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private var field: some View {
        HStack(spacing: 8) {
            TextField("Name", text: $name, prompt: Text(number).foregroundStyle(MeetingInk.tertiary))
                .font(.title3)
                .foregroundStyle(MeetingInk.primary)
                .tint(color)
                .textContentType(.name)
                .textInputAutocapitalization(.words)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .focused($typing)
                .onSubmit(save)
            if !name.isEmpty {
                Button {
                    name = ""
                    typing = true
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.body)
                        .foregroundStyle(MeetingInk.tertiary)
                        .frame(width: 32, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear")
                .transition(.opacity)
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 8)
        .frame(minHeight: 52)
        .background {
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .fill(Color.black.opacity(0.24))
                .overlay {
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(typing ? AnyShapeStyle(color.opacity(0.55)) : AnyShapeStyle(.meetingEdge()), lineWidth: 1)
                        .animation(.easeOut(duration: 0.15), value: typing)
                }
        }
        .animation(.easeOut(duration: 0.15), value: name.isEmpty)
    }

    private var chips: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(suggestions, id: \.self) { suggestion in
                    Button(suggestion) {
                        name = suggestion
                        save()
                    }
                    .buttonStyle(MeetingChipStyle())
                    .meetingDemoTarget("name-\(suggestion)")
                }
            }
            .padding(.horizontal, 20)
        }
        .scrollIndicators(.hidden)
        .scrollClipDisabled()
        .padding(.horizontal, -20)
    }

    private func save() {
        controller.rename(speaker: speaker.id, to: name, in: meeting.id)
        dismiss()
    }
}