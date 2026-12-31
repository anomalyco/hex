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
            .replacingOccurrences(of: ", ", with: " ")
    }

    static func time(_ date: Date) -> String {
        date.formatted(.dateTime.hour().minute().locale(.hexInterface))
    }

    /// `Today, 9:30 AM`.
    static func when(_ date: Date) -> String { "\(day(date)), \(time(date))" }

    /// `0:02`, `12:40`, `1:04:12`: a moment in the recording, as its own clock reads.
    static func moment(_ ms: Int64) -> String { HexTheme.formatLongClock(TimeInterval(ms / 1000)) }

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

    static func turns(_ count: Int) -> String {
        count == 1 ? String(localized: "1 turn") : String(localized: "\(count) turns")
    }

    /// The people with names, as `You, Maya +1`; without any, how many voices there are.
    static func people(_ speakers: [MeetingSpeaker]) -> String? {
        guard !speakers.isEmpty else { return nil }
        let named = speakers.filter { $0.from != .voice }.map(\.name)
        guard !named.isEmpty else { return Self.speakers(speakers.count) }
        let shown = named.prefix(2)
        let more = speakers.count - shown.count
        return shown.joined(separator: ", ") + (more > 0 ? " +\(more)" : "")
    }
}

/// A quiet colour for each voice, the same everywhere the voice shows. They share one lightness
/// and differ in hue, so nobody is louder than anybody else. You are the colour of your own
/// voice in Hex's dictation: warm pearl.
enum MeetingPalette {
    private static let colors: [Color] = [
        Color(.displayP3, red: 0.874, green: 0.748, blue: 0.530), // sand
        Color(.displayP3, red: 0.637, green: 0.763, blue: 0.875), // ice
        Color(.displayP3, red: 0.649, green: 0.794, blue: 0.657), // sage
        Color(.displayP3, red: 0.862, green: 0.611, blue: 0.611), // rose
        Color(.displayP3, red: 0.678, green: 0.645, blue: 0.867), // iris
        Color(.displayP3, red: 0.641, green: 0.830, blue: 0.816), // seafoam
        Color(.displayP3, red: 0.818, green: 0.613, blue: 0.494), // clay
        Color(.displayP3, red: 0.785, green: 0.633, blue: 0.761), // mauve
    ]

    static func color(_ speaker: MeetingSpeaker) -> Color {
        if speaker.isYou { return Color(.displayP3, red: 0.965, green: 0.945, blue: 0.898) }
        let number = speaker.voice ?? Int(speaker.id.dropFirst()) ?? 1
        return colors[(max(1, number) - 1) % colors.count]
    }
}

/// A dot for each voice, evenly spaced.
struct MeetingSpeakerDots: View {
    let speakers: [MeetingSpeaker]
    var size: CGFloat = 6
    var limit = 5

    var body: some View {
        HStack(spacing: size * 0.6) {
            ForEach(speakers.prefix(limit)) { speaker in
                Circle()
                    .fill(MeetingPalette.color(speaker))
                    .frame(width: size, height: size)
            }
        }
        .accessibilityHidden(true)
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