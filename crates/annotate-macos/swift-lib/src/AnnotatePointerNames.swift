// The names of what was clicked or pointed at, from accessibility.

import ApplicationServices
import Foundation

/// Names what is at a point through accessibility, off the main thread: an
/// app that hangs never holds the recording up. Without the permission
/// nothing is asked.
final class AnnotatePointerNames {
  private static let queue = DispatchQueue(label: "librelog.annotate.names", qos: .userInitiated)
  private static let timeout: Float = 0.25
  /// How far up from what was hit the control is looked for.
  private static let climb = 5

  private let names = AnnotateLocked<[AnnotatePointerRecorder.Key: AnnotatePointerName]>([:])
  private let pending = DispatchGroup()

  /// `point` from the main display's top-left corner, as Quartz has it.
  func ask(_ key: AnnotatePointerRecorder.Key, at point: CGPoint) {
    guard AXIsProcessTrusted() else { return }
    let own = ProcessInfo.processInfo.processIdentifier
    Self.queue.async(group: pending) { [names] in
      guard let pid = AnnotatePointerTarget.pid(at: point, in: AnnotateWindows.read(), own: own),
        let name = Self.name(at: point, pid: pid, own: own)
      else { return }
      names.update { $0[key] = name }
    }
  }

  /// Every name that came, waiting a moment for the last ones.
  func collect() -> [AnnotatePointerRecorder.Key: AnnotatePointerName] {
    _ = pending.wait(timeout: .now() + 1)
    return names.get()
  }

  private static func name(at point: CGPoint, pid: Int32, own: Int32) -> AnnotatePointerName? {
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, timeout)
    var hit: AXUIElement?
    guard
      AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &hit) == .success
    else { return nil }
    var current = hit
    for _ in 0..<climb {
      guard let element = current else { return nil }
      var owner: pid_t = 0
      guard AXUIElementGetPid(element, &owner) == .success, owner != own else { return nil }
      AXUIElementSetMessagingTimeout(element, timeout)
      if let role = string(element, kAXRoleAttribute),
        let word = AnnotatePointerTarget.role(
          role, subrole: string(element, kAXSubroleAttribute))
      {
        let label = [kAXTitleAttribute, kAXDescriptionAttribute].lazy
          .compactMap { string(element, $0) }.first
        return AnnotatePointerName(label: label, role: word)
      }
      current = parent(element)
    }
    return nil
  }

  private static func string(_ element: AXUIElement, _ attribute: String) -> String? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success,
      let text = value as? String
    else { return nil }
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.isEmpty ? nil : String(trimmed.prefix(200))
  }

  private static func parent(_ element: AXUIElement) -> AXUIElement? {
    var value: CFTypeRef?
    guard
      AXUIElementCopyAttributeValue(element, kAXParentAttribute as CFString, &value) == .success,
      let value, CFGetTypeID(value) == AXUIElementGetTypeID()
    else { return nil }
    return unsafeBitCast(value, to: AXUIElement.self)
  }
}
