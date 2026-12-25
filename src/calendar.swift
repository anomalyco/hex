import EventKit
import Foundation

/// One shared store: EventKit expects the store that asked for access to read
/// events, and its change notifications are what the reminder poll watches.
private let store = EKEventStore()
private let changeLock = NSLock()
/// Serializes store reads: Settings and the reminder poll read from
/// different threads.
private let storeLock = NSLock()
private var changes: UInt64 = 0
private var observer: NSObjectProtocol?
/// This process's request was granted. EventKit's class-level status can
/// keep answering from before the prompt (still not determined) until Hex
/// relaunches, so the answer itself is the evidence.
private var grantedHere = false

/// Notes beyond this are cut: call links sit near the top of invitations,
/// and Rust parses the text on every poll.
private let notesLimit = 16_384

private struct BridgeCalendar: Codable {
    let id: String
    let title: String
    let source: String
}

private struct BridgeEvent: Codable {
    let id: String
    let calendar: String
    let title: String
    let startMs: Double
    let endMs: Double
    let allDay: Bool
    let free: Bool
    let cancelled: Bool
    let declined: Bool
    /// The user was invited and hasn't answered yet.
    let pending: Bool
    let attendees: [String]
    let location: String?
    let notes: String?
    let url: String?
    /// The user's address on the event's calendar account, for joining a
    /// Google Meet call in that account.
    let account: String?
}

private func statusCode(_ status: EKAuthorizationStatus) -> Int32 {
    switch status {
    case .notDetermined: return 0
    case .restricted: return 1
    case .denied: return 2
    case .fullAccess: return 3
    case .writeOnly: return 4
    @unknown default: return 2
    }
}

private func json<T: Encodable>(_ value: T) -> UnsafeMutablePointer<CChar>? {
    guard let data = try? JSONEncoder().encode(value) else { return nil }
    return strdup(String(decoding: data, as: UTF8.self))
}

/// Called only once access is granted, never on the window's thread, so the
/// store is not created before Connect. The store may predate the grant (a
/// refusal, then Full Access in System Settings), so the first observation,
/// or `resetting` after a fresh grant, drops what it cached without access.
private func startObserving(resetting: Bool = false) {
    storeLock.lock()
    defer { storeLock.unlock() }
    if observer == nil || resetting {
        store.reset()
    }
    guard observer == nil else { return }
    observer = NotificationCenter.default.addObserver(
        forName: .EKEventStoreChanged,
        object: store,
        queue: nil
    ) { _ in
        changeLock.lock()
        changes &+= 1
        changeLock.unlock()
    }
}

/// EventKit's status, unless it still reports "not determined" after this
/// process was granted access. Once EventKit reports a decision it is
/// current, so the grant is forgotten: a later reset in System Settings
/// (back to not determined) shows Connect again.
private func currentStatus() -> EKAuthorizationStatus {
    let status = EKEventStore.authorizationStatus(for: .event)
    changeLock.lock()
    defer { changeLock.unlock() }
    if status != .notDetermined {
        grantedHere = false
    }
    return status == .notDetermined && grantedHere ? .fullAccess : status
}

@_cdecl("hex_calendar_authorization")
public func hexCalendarAuthorization() -> Int32 {
    statusCode(currentStatus())
}

private final class AccessAnswer: @unchecked Sendable {
    var granted = false
    var error: Error?
}

/// Shows the system prompt when access was never decided; blocks the calling
/// (background) thread until the user answers. Returns EventKit's status
/// afterwards and stores whether the request was granted, and any error's
/// description (owned; free it with `hex_calendar_free_string`).
@_cdecl("hex_calendar_request_access")
public func hexCalendarRequestAccess(
    _ granted: UnsafeMutablePointer<Bool>,
    _ error: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>
) -> Int32 {
    let semaphore = DispatchSemaphore(value: 0)
    let answer = AccessAnswer()
    store.requestFullAccessToEvents { allowed, failure in
        answer.granted = allowed
        answer.error = failure
        semaphore.signal()
    }
    semaphore.wait()
    granted.pointee = answer.granted
    error.pointee = answer.error.map { strdup($0.localizedDescription) } ?? nil
    changeLock.lock()
    grantedHere = answer.granted
    changeLock.unlock()
    if answer.granted {
        startObserving(resetting: true)
    }
    return statusCode(EKEventStore.authorizationStatus(for: .event))
}

/// Counts EventKit store changes since the first call with access.
@_cdecl("hex_calendar_change_count")
public func hexCalendarChangeCount() -> UInt64 {
    guard currentStatus() == .fullAccess else { return 0 }
    startObserving()
    changeLock.lock()
    defer { changeLock.unlock() }
    return changes
}

@_cdecl("hex_calendar_calendars")
public func hexCalendarCalendars() -> UnsafeMutablePointer<CChar>? {
    // Called from Hex's own threads, which have no autorelease pool to drain.
    autoreleasepool {
        guard currentStatus() == .fullAccess else { return nil }
        storeLock.lock()
        defer { storeLock.unlock() }
        let calendars = store.calendars(for: .event).map {
            BridgeCalendar(
                id: $0.calendarIdentifier,
                title: $0.title,
                source: $0.source?.title ?? ""
            )
        }
        return json(calendars)
    }
}

/// An attendee's lowercased email address, without `mailto:`.
private func address(_ participant: EKParticipant) -> String {
    let raw = participant.url.absoluteString
        .replacingOccurrences(of: "mailto:", with: "", options: .caseInsensitive)
    return (raw.removingPercentEncoding ?? raw).lowercased()
}

/// The user's own address for a calendar's account, as a best-effort extra
/// check beside `isCurrentUser`: Google and many CalDAV accounts appear to
/// title the account with the address invitations go to. Only the account
/// is used, never a calendar's own title, since a colleague's added calendar
/// can be titled with their address. Not yet checked against a real account.
private func ownAddress(_ calendar: EKCalendar?) -> String? {
    guard let title = calendar?.source?.title.trimmingCharacters(in: .whitespaces).lowercased(),
          title.contains("@"), !title.contains(" ") else { return nil }
    return title
}

/// Events overlapping the window; Rust applies calendar filters before its limit.
@_cdecl("hex_calendar_events")
public func hexCalendarEvents(_ fromMs: Double, _ toMs: Double, _ limit: Int32) -> UnsafeMutablePointer<CChar>? {
    autoreleasepool {
        guard currentStatus() == .fullAccess else { return nil }
        storeLock.lock()
        defer { storeLock.unlock() }
        let predicate = store.predicateForEvents(
            withStart: Date(timeIntervalSince1970: fromMs / 1000),
            end: Date(timeIntervalSince1970: toMs / 1000),
            calendars: nil
        )
        let events = store.events(matching: predicate)
            .sorted { $0.startDate < $1.startDate }
            .map { event -> BridgeEvent in
                let attendees = (event.attendees ?? []) + (event.organizer.map { [$0] } ?? [])
                let own = ownAddress(event.calendar)
                let isSelf = { (participant: EKParticipant) in
                    participant.isCurrentUser || (own != nil && address(participant) == own)
                }
                let declined = attendees.contains { isSelf($0) && $0.participantStatus == .declined }
                let organizedBySelf = event.organizer.map(isSelf) ?? false
                let pending = !organizedBySelf && (event.attendees ?? []).contains {
                    isSelf($0) && $0.participantStatus == .pending
                }
                // The account's own address, else the address of the attendee
                // EventKit marks as the user.
                let account = own ?? attendees.first(where: { $0.isCurrentUser })
                    .map(address)
                    .flatMap { $0.contains("@") ? $0 : nil }
                let others = attendees
                    .filter { !isSelf($0) && $0.participantType != .room && $0.participantType != .resource }
                    .map { $0.name ?? $0.url.absoluteString.replacingOccurrences(of: "mailto:", with: "", options: .caseInsensitive) }
                return BridgeEvent(
                    id: event.eventIdentifier ?? event.calendarItemIdentifier,
                    calendar: event.calendar?.calendarIdentifier ?? "",
                    title: event.title ?? "",
                    startMs: event.startDate.timeIntervalSince1970 * 1000,
                    endMs: event.endDate.timeIntervalSince1970 * 1000,
                    allDay: event.isAllDay,
                    free: event.availability == .free,
                    cancelled: event.status == .canceled,
                    declined: declined,
                    pending: pending,
                    attendees: others,
                    location: event.location,
                    notes: event.notes.map { String($0.prefix(notesLimit)) },
                    url: event.url?.absoluteString,
                    account: account
                )
            }
        return json(Array(events))
    }
}

@_cdecl("hex_calendar_free_string")
public func hexCalendarFreeString(_ string: UnsafeMutablePointer<CChar>?) {
    free(string)
}
