import AudioNotesCore
import Foundation

/// Library writes, one after another in the order the user made them.
private let writeQueue = DispatchQueue(label: "library-writes", qos: .userInitiated)

/// Runs blocking Rust work on a GCD thread (never on the cooperative pool:
/// some calls wait for minutes).
func offMain<T: Sendable>(
    on queue: DispatchQueue = .global(qos: .userInitiated),
    _ work: @escaping @Sendable () throws -> T
) async throws -> T {
    try await withCheckedThrowingContinuation { done in
        queue.async { done.resume(with: Result(catching: work)) }
    }
}

/// Runs a library write off the main thread, in order.
func inOrder<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
    try await offMain(on: writeQueue, work)
}

extension Error {
    /// The readable reason: Rust errors carry a Chinese one.
    var reason: String {
        if case .Failed(let reason)? = self as? AppError { return reason }
        return localizedDescription
    }
}
