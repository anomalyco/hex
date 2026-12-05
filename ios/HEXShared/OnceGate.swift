import Foundation

/// Coordinates a single-winner race between asynchronous work, a timeout, and task cancellation.
nonisolated final class OnceGate: @unchecked Sendable {
    private let lock = NSLock()
    private var claimed = false
    private var cancelled = false
    private var work: Task<Void, Never>?
    private var timeout: Task<Void, Never>?
    private var cancelHandler: (@Sendable () -> Void)?

    /// Succeeds for the first caller only.
    func claim() -> Bool {
        lock.withLock {
            guard !claimed else { return false }
            claimed = true
            return true
        }
    }

    /// Attaches cancellable tasks and a resumption handler after the continuation starts.
    /// If cancellation arrived before `attach`, cancels both tasks and invokes `onCancel` at once.
    func attach(
        work: Task<Void, Never>,
        timeout: Task<Void, Never>,
        onCancel: @escaping @Sendable () -> Void
    ) {
        let cancelNow: Bool = lock.withLock {
            self.work = work
            self.timeout = timeout
            self.cancelHandler = onCancel
            guard cancelled, !claimed else { return false }
            claimed = true
            self.work = nil
            self.timeout = nil
            self.cancelHandler = nil
            return true
        }
        guard cancelNow else { return }
        work.cancel()
        timeout.cancel()
        onCancel()
    }

    /// Invoked from a `withTaskCancellationHandler`'s `onCancel` block, which may run before `attach`.
    func cancel() {
        let actions: (Task<Void, Never>?, Task<Void, Never>?, (@Sendable () -> Void)?)? = lock.withLock {
            cancelled = true
            guard cancelHandler != nil, !claimed else { return nil }
            claimed = true
            let captured = (work, timeout, cancelHandler)
            work = nil
            timeout = nil
            cancelHandler = nil
            return captured
        }
        guard let (work, timeout, onCancel) = actions else { return }
        work?.cancel()
        timeout?.cancel()
        onCancel?()
    }
}