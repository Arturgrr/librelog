import Foundation

/// Hands an action's work to the app and waits for its answer.
final class Bridge: @unchecked Sendable {
  typealias Handler = @convention(c) (UInt64, UnsafePointer<CChar>) -> Void

  static let shared = Bridge()

  private let lock = NSLock()
  private var handler: Handler?
  private var next: UInt64 = 0
  private var waiting: [UInt64: CheckedContinuation<String, Error>] = [:]
  // macOS may start the app for an action, before the app says it is there.
  private var early: [(UInt64, String)] = []

  func run(_ action: String) async throws -> String {
    try await withCheckedThrowingContinuation { continuation in
      let (id, handler) = lock.withLock {
        next += 1
        waiting[next] = continuation
        if self.handler == nil { early.append((next, action)) }
        return (next, self.handler)
      }
      if let handler { action.withCString { handler(id, $0) } }
    }
  }

  func install(_ handler: @escaping Handler) {
    let early = lock.withLock {
      self.handler = handler
      defer { self.early = [] }
      return self.early
    }
    for (id, action) in early { action.withCString { handler(id, $0) } }
  }

  func answer(_ id: UInt64, _ result: Result<String, Error>) {
    lock.withLock { waiting.removeValue(forKey: id) }?.resume(with: result)
  }
}

struct ActionError: Error, CustomLocalizedStringResourceConvertible {
  let message: String

  var localizedStringResource: LocalizedStringResource { "\(message)" }
}

@_cdecl("librelog_app_intents_install")
public func installAppIntents(
  _ handler: @escaping @convention(c) (UInt64, UnsafePointer<CChar>) -> Void
) {
  // Keeps the linker from dropping the actions, which only macOS calls, by name.
  _ = actions.count
  Bridge.shared.install(handler)
}

@_cdecl("librelog_app_intents_answer")
public func answerAppIntent(_ id: UInt64, _ succeeded: Bool, _ text: UnsafePointer<CChar>) {
  let text = String(cString: text)
  Bridge.shared.answer(
    id, succeeded ? .success(text) : .failure(ActionError(message: text)))
}
