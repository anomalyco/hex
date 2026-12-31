import SwiftUI

/// Where Meetings' screens sit on Home's navigation stack.
enum MeetingRoute: Hashable {
    case list
    /// One meeting, from its recording through its transcript.
    case meeting(String)
    case settings
}

struct MeetingsDestination: View {
    let route: MeetingRoute
    let controller: MeetingsController

    var body: some View {
        switch route {
        case .list: MeetingsListView(controller: controller)
        case .meeting(let id): MeetingView(controller: controller, id: id)
        case .settings: MeetingSettingsPage(controller: controller)
        }
    }
}

enum MeetingFormat {
    /// `42 min`, `1 hr 4 min`, or `38 sec` under a minute.
    static func duration(_ seconds: TimeInterval) -> String {
        let whole = Int(seconds.rounded())
        let units: Set<Duration.UnitsFormatStyle.Unit> = whole < 60 ? [.seconds] : [.hours, .minutes]
        return Duration.seconds(whole < 60 ? whole : whole / 60 * 60)
            .formatted(.units(allowed: units, width: .abbreviated).locale(.hexInterface))
    }

    static func time(_ date: Date) -> String {
        date.formatted(.dateTime.hour().minute().locale(.hexInterface))
    }

    /// `Today`, `Yesterday`, a weekday within the week, or the date.
    static func day(_ date: Date, now: Date = Date(), calendar: Calendar = .current) -> String {
        if calendar.isDate(date, inSameDayAs: now) { return String(localized: "Today") }
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)).day ?? 0
        if days == 1 { return String(localized: "Yesterday") }
        if (2 ..< 7).contains(days) { return date.formatted(.dateTime.weekday(.wide).locale(.hexInterface)) }
        let sameYear = calendar.isDate(date, equalTo: now, toGranularity: .year)
        let style = Date.FormatStyle.dateTime.month(.wide).day().locale(.hexInterface)
        return date.formatted(sameYear ? style : style.year())
    }

    struct Group: Identifiable, Equatable {
        let title: String
        var meetings: [Meeting]
        var id: String { title }
    }

    /// `meetings`, newest first, under the day each was recorded.
    static func grouped(_ meetings: [Meeting], now: Date = Date()) -> [Group] {
        meetings.reduce(into: []) { groups, meeting in
            let title = day(meeting.manifest.createdAt, now: now)
            if groups.last?.title == title {
                groups[groups.count - 1].meetings.append(meeting)
            } else {
                groups.append(Group(title: title, meetings: [meeting]))
            }
        }
    }

    static func speakers(_ count: Int) -> String {
        count == 1 ? String(localized: "1 speaker") : String(localized: "\(count) speakers")
    }
}

/// A quiet colour for each voice, the same everywhere the voice shows.
enum MeetingPalette {
    private static let colors: [Color] = [
        Color(red: 0.61, green: 0.78, blue: 0.96), // sky
        Color(red: 0.94, green: 0.78, blue: 0.52), // straw
        Color(red: 0.66, green: 0.84, blue: 0.64), // sage
        Color(red: 0.95, green: 0.67, blue: 0.68), // rose
        Color(red: 0.78, green: 0.71, blue: 0.95), // lilac
        Color(red: 0.54, green: 0.84, blue: 0.80), // teal
        Color(red: 0.88, green: 0.69, blue: 0.57), // clay
    ]

    static func color(_ speaker: MeetingSpeaker) -> Color {
        let number = speaker.voice ?? Int(speaker.id.dropFirst()) ?? 1
        return colors[(max(1, number) - 1) % colors.count]
    }
}

/// Overlapping dots, one a voice.
struct MeetingSpeakerDots: View {
    let speakers: [MeetingSpeaker]
    var limit = 4

    var body: some View {
        HStack(spacing: -4) {
            ForEach(speakers.prefix(limit)) { speaker in
                Circle()
                    .fill(MeetingPalette.color(speaker))
                    .frame(width: 11, height: 11)
                    .padding(1.5)
                    .background(HexTheme.bgBase, in: Circle())
            }
            if speakers.count > limit {
                Text(verbatim: "+\(speakers.count - limit)")
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(HexTheme.textMuted)
                    .padding(.leading, 7)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(MeetingFormat.speakers(speakers.count))
    }
}

extension MeetingsController.Stage {
    var title: String {
        switch self {
        case .waiting: String(localized: "Waiting…")
        case .preparing: String(localized: "Getting the speech model ready…")
        case .transcribing: String(localized: "Transcribing…")
        case .labeling: String(localized: "Labeling speakers…")
        }
    }
}

/// A progress line as thin as a divider, that never jumps.
struct MeetingProgressBar: View {
    let fraction: Double
    var height: CGFloat = 4
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { geo in
            Capsule()
                .fill(Color.white.opacity(0.09))
                .overlay(alignment: .leading) {
                    Capsule()
                        .fill(HexTheme.warmPearl)
                        .frame(width: max(height, geo.size.width * min(1, max(0, fraction))))
                }
        }
        .frame(height: height)
        .animation(reduceMotion ? nil : .smooth(duration: 0.45), value: fraction)
        .accessibilityElement()
        .accessibilityLabel("Progress")
        .accessibilityValue(Text(min(1, max(0, fraction)), format: .percent.precision(.fractionLength(0))))
    }
}

/// A capsule the size of a finger, filled or quiet.
struct MeetingCapsuleStyle: ButtonStyle {
    var prominent = false
    var height: CGFloat = 52
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.body.weight(.semibold))
            .foregroundStyle(prominent ? HexTheme.textContrast : HexTheme.textBase)
            .frame(minHeight: height)
            .background(prominent ? HexTheme.bgContrast : Color.white.opacity(0.10), in: Capsule())
            .contentShape(Capsule())
            .opacity(configuration.isPressed ? 0.75 : 1)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.98 : 1)
            .animation(.easeOut(duration: 0.14), value: configuration.isPressed)
    }
}

/// The small capsule buttons inside cards.
struct MeetingChipStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.subheadline.weight(.medium))
            .foregroundStyle(HexTheme.textBase)
            .padding(.horizontal, 12)
            .frame(minHeight: 32)
            .background(Color.white.opacity(configuration.isPressed ? 0.16 : 0.09), in: Capsule())
            .contentShape(Capsule())
    }
}

/// Something that didn't work, with what to do about it in reach.
struct MeetingProblemCard<Action: View>: View {
    let message: String
    @ViewBuilder var action: Action

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.circle.fill")
                .foregroundStyle(HexTheme.danger)
            Text(message)
                .font(.subheadline)
                .foregroundStyle(HexTheme.textBase)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            action
        }
        .padding(14)
        .background(HexTheme.dangerSurface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

/// Home's way in: the Meetings row, and above it the meeting under way.
struct MeetingsHomeCard: View {
    let controller: MeetingsController
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        SettingsCard {
            if let active = controller.active {
                NavigationLink(value: HomeRoute.meetings(.meeting(active.id))) {
                    MeetingActiveRow(title: active.manifest.title, recorder: controller.recorder)
                }
                .buttonStyle(.plain)
                SettingsDivider(leading: 50)
            } else if let working = controller.processing, let stage = controller.stage(working.id) {
                NavigationLink(value: HomeRoute.meetings(.meeting(working.id))) {
                    MeetingWorkingRow(title: working.manifest.title, stage: stage)
                }
                .buttonStyle(.plain)
                SettingsDivider(leading: 50)
            }
            NavigationLink(value: HomeRoute.meetings(.list)) {
                SettingsLinkLabel(title: String(localized: "Meetings"), icon: "person.2.wave.2")
            }
            .buttonStyle(.plain)
            .meetingDemoTarget("home-meetings")
        }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: controller.activeID)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: controller.processing?.id)
    }
}

/// The meeting being recorded, and its clock.
struct MeetingActiveRow: View {
    let title: String
    let recorder: MeetingRecorder

    var body: some View {
        HStack(spacing: 12) {
            HexStatusDot(color: recorder.state == .recording ? HexTheme.danger : HexTheme.textFaint, size: 9)
                .frame(width: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.body)
                    .foregroundStyle(HexTheme.textBase)
                    .lineLimit(1)
                Text(recorder.state == .recording ? "Recording" : "Paused")
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
            }
            Spacer(minLength: 8)
            Text(HexTheme.formatLongClock(TimeInterval(recorder.seconds)))
                .font(.body.weight(.medium))
                .monospacedDigit()
                .foregroundStyle(HexTheme.textBase)
            Image(systemName: "chevron.right")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(HexTheme.textMuted)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: 62)
        .contentShape(Rectangle())
    }
}

/// A meeting being transcribed, on Home.
private struct MeetingWorkingRow: View {
    let title: String
    let stage: MeetingsController.Stage

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "waveform")
                .font(.body)
                .foregroundStyle(HexTheme.textMuted)
                .frame(width: 24)
            VStack(alignment: .leading, spacing: 7) {
                HStack {
                    Text(title)
                        .font(.body)
                        .foregroundStyle(HexTheme.textBase)
                        .lineLimit(1)
                    Spacer(minLength: 8)
                    Text(stage.title)
                        .font(.footnote)
                        .foregroundStyle(HexTheme.textMuted)
                        .lineLimit(1)
                }
                MeetingProgressBar(fraction: stage.fraction, height: 3)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .contentShape(Rectangle())
    }
}
