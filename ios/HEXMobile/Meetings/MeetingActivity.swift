import ActivityKit
import Foundation

/// A meeting's Lock Screen and Dynamic Island activity. Its own kind, so the dictation
/// activity's clean-up (`LiveActivityCoordinator.endImmediately`) never ends it.
@MainActor
final class MeetingActivity {
    private var id: String?
    /// Changes go out one after another, so an old one never lands last.
    private var last: Task<Void, Never>?

    func show(_ state: HexMeetingActivityAttributes.ContentState) {
        var state = state
        state.title = String(state.title.prefix(HexMeetingActivityAttributes.ContentState.maxTitleLength))
        let capped = state
        if let id {
            send { await Self.update(id, capped) }
            return
        }
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        id = try? Activity.request(
            attributes: HexMeetingActivityAttributes(),
            content: ActivityContent(state: state, staleDate: nil),
            pushType: nil
        ).id
    }

    func end() {
        var targets = Set(Activity<HexMeetingActivityAttributes>.activities.map(\.id))
        if let id { targets.insert(id) }
        id = nil
        let snapshot = targets
        guard !snapshot.isEmpty else { return }
        send { await Self.end(snapshot) }
    }

    private func send(_ work: @escaping @Sendable () async -> Void) {
        let before = last
        last = Task.detached {
            await before?.value
            await work()
        }
    }

    private nonisolated static func update(_ id: String, _ state: HexMeetingActivityAttributes.ContentState) async {
        await Activity<HexMeetingActivityAttributes>.activities.first { $0.id == id }?
            .update(ActivityContent(state: state, staleDate: nil))
    }

    private nonisolated static func end(_ ids: Set<String>) async {
        for activity in Activity<HexMeetingActivityAttributes>.activities where ids.contains(activity.id) {
            await activity.end(nil, dismissalPolicy: .immediate)
        }
    }
}
