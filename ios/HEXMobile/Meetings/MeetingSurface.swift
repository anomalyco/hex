import SwiftUI

/// Meetings' inks over Hex's theme: three strengths of text, one live colour and one for a pause.
enum MeetingInk {
    static let primary = HexTheme.textBase
    static let secondary = HexTheme.textMuted
    /// Times and counts: read when looked for.
    static let tertiary = Color.white.opacity(0.42)
    /// Transcripts and notes. Warm and short of white, so a page of it doesn't glare.
    static let page = Color(.displayP3, red: 0.918, green: 0.910, blue: 0.890)
    /// Recording, and nothing else.
    static let live = HexTheme.meetingLive
    /// Paused, interrupted, not done yet.
    static let hold = HexTheme.meetingHold
}

enum MeetingMetric {
    static let hairline: CGFloat = 0.5
    /// The page's margin, on the same edge as the system's own title and search field.
    @MainActor static let margin: CGFloat = {
        let screen = UIApplication.shared.connectedScenes.lazy.compactMap { ($0 as? UIWindowScene)?.screen.bounds }.first
        return screen.map { min($0.width, $0.height) >= 414 } ?? false ? 20 : 16
    }()
    static let cardRadius: CGFloat = 22
    /// A card's inset. What sits in its corner has `cardRadius - inset` for a radius.
    static let inset: CGFloat = 16
    static let dockRadius: CGFloat = 34
    /// From here a meeting's notes have room beside its transcript.
    static let sideBySide: CGFloat = 700
}

/// Light from above on a dark sheet: the hairline is brightest along the top edge.
extension ShapeStyle where Self == LinearGradient {
    static func meetingEdge(_ tint: Color = .white, strength: Double = 1) -> LinearGradient {
        LinearGradient(
            stops: [
                .init(color: tint.opacity(0.17 * strength), location: 0),
                .init(color: tint.opacity(0.075 * strength), location: 0.35),
                .init(color: tint.opacity(0.05 * strength), location: 1),
            ],
            startPoint: .top, endPoint: .bottom
        )
    }

    static var meetingSheet: LinearGradient {
        LinearGradient(
            colors: [Color(red: 0.088, green: 0.094, blue: 0.106), Color(red: 0.066, green: 0.071, blue: 0.081)],
            startPoint: .top, endPoint: .bottom
        )
    }
}

/// The sheet Meetings' cards are cut from.
struct MeetingSheet<Outline: InsettableShape>: View {
    let outline: Outline
    /// Colours the edge; white where nothing is happening.
    var edge: Color = .white
    var strength: Double = 1

    var body: some View {
        outline
            .fill(.meetingSheet)
            .overlay { outline.strokeBorder(.meetingEdge(edge, strength: strength), lineWidth: MeetingMetric.hairline) }
    }
}

struct MeetingCard<Content: View>: View {
    var radius = MeetingMetric.cardRadius
    @ViewBuilder var content: Content

    var body: some View {
        VStack(spacing: 0) { content }
            .background { MeetingSheet(outline: RoundedRectangle(cornerRadius: radius, style: .continuous)) }
    }
}

extension View {
    /// Liquid Glass from iOS 26; before it, blurred material with the same edge.
    @ViewBuilder
    func meetingGlass(in shape: some InsettableShape, interactive: Bool = false) -> some View {
        if #available(iOS 26.0, *) {
            glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
        } else {
            background {
                shape
                    .fill(.ultraThinMaterial)
                    .overlay { shape.strokeBorder(.meetingEdge(strength: 1.2), lineWidth: MeetingMetric.hairline) }
                    .shadow(color: .black.opacity(0.38), radius: 18, y: 8)
            }
        }
    }

    /// The page behind Meetings' screens. iOS 26 softens what scrolls under the bar itself.
    @ViewBuilder
    func meetingPage() -> some View {
        if #available(iOS 26.0, *) {
            background(HexTheme.bgDeep.ignoresSafeArea())
        } else {
            background(HexTheme.bgDeep.ignoresSafeArea())
                .toolbarBackground(HexTheme.bgDeep, for: .navigationBar)
        }
    }

    /// What scrolls under a floating control fades out before it, with no line where it starts.
    func meetingBottomFade() -> some View {
        background {
            LinearGradient(
                stops: [
                    .init(color: HexTheme.bgDeep.opacity(0), location: 0),
                    .init(color: HexTheme.bgDeep.opacity(0.16), location: 0.10),
                    .init(color: HexTheme.bgDeep.opacity(0.62), location: 0.24),
                    .init(color: HexTheme.bgDeep.opacity(0.93), location: 0.36),
                    .init(color: HexTheme.bgDeep, location: 0.48),
                ],
                startPoint: .top, endPoint: .bottom
            )
            .ignoresSafeArea()
            .allowsHitTesting(false)
        }
    }
}

// MARK: - Buttons

/// Gives a little under the finger. For controls that draw themselves.
struct MeetingPressStyle: ButtonStyle {
    var scale: CGFloat = 0.95
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.78 : 1)
            .scaleEffect(configuration.isPressed && !reduceMotion ? scale : 1)
            .animation(.spring(duration: 0.22, bounce: 0), value: configuration.isPressed)
    }
}

/// The small capsule buttons inside cards. A `prominent` one is the card's reason to be there.
struct MeetingChipStyle: ButtonStyle {
    var prominent = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.subheadline.weight(.medium))
            .lineLimit(1)
            .foregroundStyle(prominent ? HexTheme.textContrast : HexTheme.textBase)
            .padding(.horizontal, 14)
            .frame(minHeight: 32)
            .background {
                if prominent {
                    Capsule().fill(HexTheme.warmPearl)
                } else {
                    Capsule()
                        .fill(Color.white.opacity(0.085))
                        .overlay { Capsule().strokeBorder(.meetingEdge(), lineWidth: MeetingMetric.hairline) }
                }
            }
            // A finger is taller than the capsule.
            .contentShape(Rectangle().inset(by: -6))
            .opacity(isEnabled ? configuration.isPressed ? 0.75 : 1 : 0.4)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1)
            .animation(.spring(duration: 0.22, bounce: 0), value: configuration.isPressed)
    }
}

/// Record, floating over the list: a lit dot in a glass capsule.
struct MeetingRecordButton: View {
    let action: () -> Void
    @ScaledMetric(relativeTo: .body) private var height: CGFloat = 56

    var body: some View {
        Button(action: action) {
            HStack(spacing: 11) {
                Circle()
                    .fill(MeetingInk.live.gradient)
                    .frame(width: 14, height: 14)
                    .padding(3.5)
                    .overlay { Circle().strokeBorder(Color.white.opacity(0.55), lineWidth: 1.25) }
                    .shadow(color: MeetingInk.live.opacity(0.55), radius: 7)
                Text("Record")
                    .font(.body.weight(.semibold))
                    .foregroundStyle(MeetingInk.primary)
            }
            .padding(.leading, 22)
            .padding(.trailing, 26)
            .frame(minWidth: 148, minHeight: height)
            .contentShape(Capsule())
        }
        .buttonStyle(MeetingPressStyle(scale: 0.97))
        .meetingGlass(in: Capsule(), interactive: true)
        .accessibilityLabel("Record meeting")
    }
}

// MARK: - Status

/// A lit dot. A live one breathes.
struct MeetingDot: View {
    var color = MeetingInk.live
    var size: CGFloat = 7
    var breathes = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: size, height: size)
            .background {
                if breathes, !reduceMotion {
                    TimelineView(.animation(minimumInterval: 1 / 30)) { context in
                        let breath = 0.5 - 0.5 * cos(context.date.timeIntervalSinceReferenceDate * 2 * .pi / 2.4)
                        Circle()
                            .fill(color)
                            .scaleEffect(1.2 + 1.3 * breath)
                            .opacity(0.36 - 0.24 * breath)
                    }
                } else {
                    Circle().fill(color.opacity(0.2)).scaleEffect(1.9)
                }
            }
            .accessibilityHidden(true)
    }
}

/// A line of light as thin as a divider, that never jumps.
struct MeetingProgressBar: View {
    let fraction: Double
    var height: CGFloat = 3
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var shown: Double { min(1, max(0, fraction)) }

    var body: some View {
        GeometryReader { geo in
            Capsule()
                .fill(Color.white.opacity(0.09))
                .overlay(alignment: .leading) {
                    Capsule()
                        .fill(LinearGradient(
                            colors: [HexTheme.warmPearl.opacity(0.62), HexTheme.warmPearl],
                            startPoint: .leading, endPoint: .trailing
                        ))
                        .frame(width: max(height, geo.size.width * shown))
                        .shadow(color: HexTheme.warmPearl.opacity(0.35), radius: 4)
                }
        }
        .frame(height: height)
        .animation(reduceMotion ? nil : .smooth(duration: 0.5), value: fraction)
        .accessibilityElement()
        .accessibilityLabel("Progress")
        .accessibilityValue(Text(shown, format: .percent.precision(.fractionLength(0))))
    }
}

/// How far along, around a point.
struct MeetingProgressRing: View {
    /// Nil turns without saying how far.
    let fraction: Double?
    var size: CGFloat = 18
    var line: CGFloat = 2
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            Circle().strokeBorder(Color.white.opacity(0.13), lineWidth: line)
            if let fraction {
                Circle()
                    .inset(by: line / 2)
                    .trim(from: 0, to: max(0.02, min(1, fraction)))
                    .stroke(HexTheme.warmPearl, style: StrokeStyle(lineWidth: line, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                    .animation(reduceMotion ? nil : .smooth(duration: 0.5), value: fraction)
            } else {
                TimelineView(.animation(minimumInterval: 1 / 60, paused: reduceMotion)) { context in
                    Circle()
                        .inset(by: line / 2)
                        .trim(from: 0, to: 0.24)
                        .stroke(HexTheme.warmPearl, style: StrokeStyle(lineWidth: line, lineCap: .round))
                        .rotationEffect(.degrees(context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1) * 360))
                }
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// Something that didn't work, with what to do about it in reach.
struct MeetingProblemCard<Action: View>: View {
    let message: String
    @ViewBuilder var action: Action

    var body: some View {
        HStack(spacing: 12) {
            MeetingDot(size: 7)
                .frame(width: 14)
            Text(message)
                .font(.subheadline)
                .foregroundStyle(MeetingInk.primary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            action
        }
        .padding(.leading, 14)
        .padding(.trailing, 12)
        .padding(.vertical, 12)
        .background {
            MeetingSheet(outline: RoundedRectangle(cornerRadius: 18, style: .continuous), edge: MeetingInk.live, strength: 2.2)
        }
    }
}

/// A line of small text between or under cards.
struct MeetingFootnote: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.footnote)
            .lineSpacing(1.5)
            .foregroundStyle(MeetingInk.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, MeetingMetric.inset)
    }
}