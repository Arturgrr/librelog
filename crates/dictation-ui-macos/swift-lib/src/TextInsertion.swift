import Carbon
import Cocoa
import IOKit
import SwiftRs

private enum Message {
  static let accessibility =
    "Enable Librelog in System Settings > Privacy & Security > Accessibility to insert dictation into other apps."
  static var secureAtStart: String { secure("") }
  static var secureAtInsert: String {
    secure(" Copy your last dictation from Settings > Dictation.")
  }

  /// Names the app holding Secure Keyboard Entry when it is known, so the person knows what to
  /// close or switch off.
  private static func secure(_ suffix: String) -> String {
    let base =
      SecureInput.holderName().map {
        "Dictation is unavailable in password fields and while Secure Keyboard Entry is on in \($0)."
      } ?? "Dictation is unavailable in password fields and while Secure Keyboard Entry is on."
    return base + suffix
  }
  static let shortcutHeld =
    "Release the shortcut keys before inserting text. Copy your last dictation from Settings > Dictation."
  static let failed =
    "Could not insert text. Copy your last dictation from Settings > Dictation."
  static let clipboard =
    "Could not preserve the clipboard. Copy your last dictation from Settings > Dictation."
  static let prepare = "Could not prepare dictation for insertion."
  static let focusChanged = "The focused field changed after the dictation was inserted."
  static let typingFocusChanged =
    "The focused app changed. Copy your last dictation from Settings > Dictation."
  static let partlyTyped =
    "Only part of the dictation was typed because the focused app changed. Check the field, or copy your last dictation from Settings > Dictation."
}

/// How Settings > Dictation asked text to go in.
struct InsertionOptions: Decodable {
  let method: String
  let typeInTerminals: Bool
}

/// A dictation typed a block at a time off the main thread, while the app it started in keeps focus.
final class PendingTyping {
  /// Well under what coding agents fold into a "[Pasted text]" placeholder when it arrives at once.
  static let blockSize = 32
  static let blockPause: TimeInterval = 0.025

  let pid: pid_t
  let text: String
  /// The layout's keys per character, or nil to type the characters themselves.
  let keys: [Character: KeyboardInput.Key]?

  init(pid: pid_t, text: String, keys: [Character: KeyboardInput.Key]?) {
    self.pid = pid
    self.text = text
    self.keys = keys
  }

  /// Types every block; "" once all are in, or why typing stopped.
  func run() -> String {
    let characters = Array(text)
    var start = 0
    while start < characters.count {
      if start > 0 { Thread.sleep(forTimeInterval: Self.blockPause) }
      let block = String(characters[start..<min(start + Self.blockSize, characters.count)])
      let focused = onMain { Focus.current().map { $0.pid == pid && !$0.isSecure } ?? false }
      guard focused else { return start == 0 ? Message.typingFocusChanged : Message.partlyTyped }
      let typed = keys.map { KeyboardInput.type(block, keys: $0) } ?? KeyboardInput.type(block)
      guard typed else { return start == 0 ? Message.failed : Message.partlyTyped }
      start += Self.blockSize
    }
    return ""
  }
}

final class DictationPasteProvider: NSObject, NSPasteboardItemDataProvider {
  let text: String
  /// Signalled each time an app asks for the text, which it does once Command-V reaches it.
  let read = DispatchSemaphore(value: 0)
  var didRead: (() -> Void)?
  init(text: String) { self.text = text }
  func pasteboard(
    _ pasteboard: NSPasteboard?, item: NSPasteboardItem,
    provideDataForType type: NSPasteboard.PasteboardType
  ) {
    item.setString(text, forType: type)
    read.signal()
    // The pasteboard keeps the text once provided, so later reads never reach the provider.
    // Restore a moment after the first one: apps may read again, or a clipboard manager may have
    // read just before the target.
    guard let didRead else { return }
    self.didRead = nil
    DispatchQueue.main.asyncAfter(deadline: .now() + 1, execute: didRead)
  }
}

extension AXUIElement {
  fileprivate func value(_ attribute: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(self, attribute as CFString, &value) == .success
      ? value : nil
  }

  fileprivate func string(_ attribute: String) -> String? { value(attribute) as? String }

  fileprivate func int(_ attribute: String) -> Int? { (value(attribute) as? NSNumber)?.intValue }

  fileprivate func element(_ attribute: String) -> AXUIElement? {
    guard let value = value(attribute), CFGetTypeID(value) == AXUIElementGetTypeID() else {
      return nil
    }
    let element = unsafeBitCast(value, to: AXUIElement.self)
    AXUIElementSetMessagingTimeout(element, 1)
    return element
  }

  fileprivate func range(_ attribute: String) -> CFRange? {
    guard let value = value(attribute), CFGetTypeID(value) == AXValueGetTypeID() else {
      return nil
    }
    var range = CFRange()
    return AXValueGetValue(unsafeBitCast(value, to: AXValue.self), .cfRange, &range) ? range : nil
  }

  fileprivate func isSettable(_ attribute: String) -> Bool {
    var settable = DarwinBoolean(false)
    return AXUIElementIsAttributeSettable(self, attribute as CFString, &settable) == .success
      && settable.boolValue
  }

  /// Whether the element belongs to a web page. Too deep to tell counts as yes.
  fileprivate var isInWebArea: Bool {
    var current: AXUIElement? = self
    for _ in 0..<32 {
      guard let node = current else { return false }
      let role = node.string(kAXRoleAttribute)
      if role == "AXWebArea" { return true }
      if role == kAXWindowRole || role == kAXApplicationRole { return false }
      current = node.element(kAXParentAttribute)
    }
    return true
  }
}

extension FocusedText {
  fileprivate init(_ element: AXUIElement) {
    role = element.string(kAXRoleAttribute)
    guard isTextControl else { return }
    selectedTextSettable = element.isSettable(kAXSelectedTextAttribute)
    guard selectedTextSettable else { return }
    characterCount = element.int(kAXNumberOfCharactersAttribute)
    inWebArea = element.isInWebArea
  }
}

private enum SecureInput {
  /// Whether `pid` turned on secure keyboard entry: password fields do while focused, and so does
  /// a terminal's Secure Keyboard Entry. Another app holding it, often by mistake, does not block
  /// typing into this one.
  static func isOn(in pid: pid_t) -> Bool {
    guard IsSecureEventInputEnabled() else { return false }
    return owner().map { $0 == pid } ?? true
  }

  /// The name of the app holding secure keyboard entry, nil while it is off or its owner is
  /// unknown.
  static func holderName() -> String? {
    guard IsSecureEventInputEnabled(), let pid = owner() else { return nil }
    if let name = NSRunningApplication(processIdentifier: pid)?.localizedName { return name }
    // Background processes, such as a password manager's helper, have no app name.
    var buffer = [CChar](repeating: 0, count: Int(MAXPATHLEN))
    guard proc_name(pid, &buffer, UInt32(buffer.count)) > 0 else { return nil }
    let name = String(cString: buffer)
    return name.isEmpty ? nil : name
  }

  /// The process macOS records as having turned secure keyboard entry on for this login session.
  private static func owner() -> pid_t? {
    let entry = IORegistryEntryFromPath(kIOMainPortDefault, "IOService:/IOResources")
    guard entry != 0 else { return nil }
    defer { IOObjectRelease(entry) }
    guard
      let sessions = IORegistryEntryCreateCFProperty(
        entry, "IOConsoleUsers" as CFString, kCFAllocatorDefault, 0)?
        .takeRetainedValue() as? [[String: Any]],
      let session = sessions.first(where: {
        ($0["kCGSSessionUserIDKey"] as? NSNumber)?.uint32Value == getuid()
      }),
      let pid = session["kCGSSessionSecureInputPID"] as? NSNumber
    else { return nil }
    return pid.int32Value
  }
}

/// Where keyboard input goes now: the focused app, and its focused element when that decides how
/// to insert.
private struct Focus {
  let pid: pid_t
  let route: InsertionRoute?
  let element: AXUIElement?
  var isTerminal = false

  static func current() -> Focus? {
    guard let pid = focusedPID() else { return nil }
    let running = NSRunningApplication(processIdentifier: pid)
    let app = AppTraits(
      bundleID: running?.bundleIdentifier, bundleURL: running?.bundleURL,
      isCurrentProcess: pid == getpid())
    if let route = InsertionRoute.forApp(app) {
      return Focus(pid: pid, route: route, element: nil, isTerminal: app.isTerminal)
    }
    let application = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(application, 1)
    return Focus(pid: pid, route: nil, element: application.element(kAXFocusedUIElementAttribute))
  }

  /// Unlike the frontmost app, Accessibility's focused app follows panels such as Spotlight that
  /// take keys without activating.
  private static func focusedPID() -> pid_t? {
    let system = AXUIElementCreateSystemWide()
    AXUIElementSetMessagingTimeout(system, 1)
    var pid: pid_t = 0
    if let app = system.element(kAXFocusedApplicationAttribute),
      AXUIElementGetPid(app, &pid) == .success
    {
      return pid
    }
    return NSWorkspace.shared.frontmostApplication?.processIdentifier
  }

  var isSecure: Bool {
    SecureInput.isOn(in: pid) || element?.string(kAXSubroleAttribute) == kAXSecureTextFieldSubrole
  }

  func resolvedRoute() -> InsertionRoute {
    route ?? InsertionRoute.forFocus(element.map(FocusedText.init))
  }
}

/// The windows dictations started in, by a number that names each one while Librelog runs.
private final class FrontWindows {
  static let shared = FrontWindows()
  private static let kept = 32

  private var windows: [(id: Int, element: AXUIElement)] = []
  private var lastID = 0

  /// The focused window of `pid`; 0 when it has none or can't be asked.
  func focused(in pid: pid_t) -> Int {
    guard pid != getpid(), AXIsProcessTrusted(),
      let window = Self.application(pid).element(kAXFocusedWindowAttribute)
    else { return 0 }
    if let known = windows.first(where: { CFEqual($0.element, window) }) { return known.id }
    lastID += 1
    windows.append((id: lastID, element: window))
    if windows.count > Self.kept { windows.removeFirst() }
    return lastID
  }

  /// Brings `pid` to the front, with window `id` over its others when it is still there.
  /// Activating an app from the background is only a request macOS may turn down; Accessibility,
  /// which inserting needs anyway, is not.
  func bringForward(_ pid: pid_t, id: Int) {
    guard pid != getpid(), AXIsProcessTrusted() else { return }
    if let window = windows.first(where: { $0.id == id })?.element {
      AXUIElementSetMessagingTimeout(window, 0.25)
      if (window.value(kAXMinimizedAttribute) as? NSNumber)?.boolValue == true {
        AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
      }
      AXUIElementPerformAction(window, kAXRaiseAction as CFString)
      AXUIElementSetAttributeValue(window, kAXMainAttribute as CFString, kCFBooleanTrue)
    }
    AXUIElementSetAttributeValue(
      Self.application(pid), kAXFrontmostAttribute as CFString, kCFBooleanTrue)
  }

  private static func application(_ pid: pid_t) -> AXUIElement {
    let element = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(element, 0.25)
    return element
  }
}

private final class DictationTarget {
  static let shared = DictationTarget()
  var token = ""
  var clipboardSnapshot: [NSPasteboardItem]?
  var clipboardChangeCount: Int?
  var clipboardProvider: DictationPasteProvider?
  /// The paste the last insertion made, until something waits for it to be read.
  var pendingPaste: DictationPasteProvider?
  /// Where the last insertion went whole, until Return is pressed there.
  var lastInsertion: (pid: pid_t, element: AXUIElement?)?
  var options: InsertionOptions?
  /// What the last insertion leaves to type off the main thread.
  var pendingTyping: PendingTyping?

  /// Text goes wherever focus is when the transcript is ready, so starting only checks what can
  /// already rule dictation out.
  func capture() -> String {
    token = ""
    guard AXIsProcessTrusted() else { return Message.accessibility }
    if Focus.current()?.isSecure == true { return Message.secureAtStart }
    token = UUID().uuidString
    return "ok:" + token
  }

  func takePendingPaste() -> DictationPasteProvider? {
    defer { pendingPaste = nil }
    return pendingPaste
  }

  func takePendingTyping() -> PendingTyping? {
    defer { pendingTyping = nil }
    return pendingTyping
  }

  func insert(token: String, text: String) -> String {
    pendingPaste = nil
    pendingTyping = nil
    lastInsertion = nil
    guard !token.isEmpty, token == self.token else { return Message.failed }
    self.token = ""
    // Posting keystrokes to other apps needs Accessibility too.
    guard AXIsProcessTrusted() else { return Message.accessibility }
    guard let focus = Focus.current() else { return Message.failed }
    if focus.isSecure { return Message.secureAtInsert }

    var route = focus.resolvedRoute()
    if let options {
      route = route.chosen(
        method: options.method, typeInTerminals: options.typeInTerminals,
        isTerminal: focus.isTerminal, text: text)
    }
    let result: String
    switch route {
    case .accessibility:
      if let element = focus.element, insertWithAccessibility(element, text: text) {
        result = ""
      } else {
        result = paste(text)
      }
    case .paste:
      result = paste(text)
    case .type:
      result = KeyboardInput.type(text) ? "" : Message.failed
    case .typeInBlocks(let keys):
      let layout = keys ? KeyboardLayout.current() ?? KeyboardLayout.asciiCapable() : nil
      pendingTyping = PendingTyping(
        pid: focus.pid, text: text,
        keys: keys ? KeyboardInput.keyMap(for: Set(text), layout: layout) : nil)
      result = ""
    }
    if result.isEmpty { lastInsertion = (pid: focus.pid, element: focus.element) }
    return result
  }

  /// Presses Return where the last insertion went, only while the same app, and the same field
  /// where Accessibility tells fields apart, still has focus outside secure input.
  func pressReturn() -> String {
    defer { lastInsertion = nil }
    return pressReturn(shift: false)
  }

  /// Command-Return, which sends in apps where Return only adds a line, as [pressReturn] does.
  func pressCommandReturn() -> String {
    defer { lastInsertion = nil }
    return pressReturn(shift: false, flags: .maskCommand)
  }

  /// Shift-Return between the lines of one dictation: the next line goes to the same field, so
  /// the last insertion stays. Before any line is in, it goes where focus is.
  func pressShiftReturn() -> String {
    if lastInsertion == nil, let focus = Focus.current() {
      lastInsertion = (pid: focus.pid, element: focus.element)
    }
    return pressReturn(shift: true)
  }

  private func pressReturn(shift: Bool, flags: CGEventFlags = []) -> String {
    guard let last = lastInsertion, AXIsProcessTrusted(), let focus = Focus.current(),
      focus.pid == last.pid, !focus.isSecure
    else { return Message.focusChanged }
    if let element = last.element {
      guard let now = focus.element, CFEqual(element, now) else { return Message.focusChanged }
    }
    guard let keystroke = KeyboardInput.returnKeystroke() else { return Message.failed }
    if shift { keystroke.forEach { $0.flags = .maskShift } }
    if !flags.isEmpty { keystroke.forEach { $0.flags = flags } }
    KeyboardInput.post(keystroke)
    return ""
  }

  /// Sets the selected text, then checks the field changed: some apps report success and ignore it.
  private func insertWithAccessibility(_ element: AXUIElement, text: String) -> Bool {
    let count = element.int(kAXNumberOfCharactersAttribute)
    let range = element.range(kAXSelectedTextRangeAttribute)
    guard
      AXUIElementSetAttributeValue(element, kAXSelectedTextAttribute as CFString, text as CFString)
        == .success
    else { return false }
    if let after = element.int(kAXNumberOfCharactersAttribute), after != count { return true }
    if let range, let after = element.range(kAXSelectedTextRangeAttribute),
      after.location != range.location || after.length != range.length
    {
      return true
    }
    return false
  }

  private func paste(_ text: String) -> String {
    guard let keystroke = KeyboardInput.pasteKeystroke() else { return Message.failed }
    let pasteboard = NSPasteboard.general
    if clipboardChangeCount != pasteboard.changeCount {
      clipboardSnapshot = nil
    }
    var saved = clipboardSnapshot ?? []
    if clipboardSnapshot == nil {
      for original in pasteboard.pasteboardItems ?? [] {
        let copy = NSPasteboardItem()
        for type in original.types {
          // An app may promise a type and never provide it; the rest still comes back.
          guard let data = original.data(forType: type) else { continue }
          guard copy.setData(data, forType: type) else { return Message.clipboard }
        }
        if !copy.types.isEmpty { saved.append(copy) }
      }
    }
    let item = NSPasteboardItem()
    let provider = DictationPasteProvider(text: text)
    item.setDataProvider(provider, forTypes: [.string])
    // nspasteboard.org markers: clipboard managers don't record the transcript.
    item.setString("", forType: NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType"))
    item.setString("", forType: NSPasteboard.PasteboardType("org.nspasteboard.TransientType"))
    // Keeps the transcript off Universal Clipboard.
    let clearedCount = pasteboard.prepareForNewContents(with: .currentHostOnly)
    guard pasteboard.writeObjects([item]) else {
      clipboardSnapshot = saved
      clipboardChangeCount = clearedCount
      restoreClipboard(saved, expectedChangeCount: clearedCount, retries: 2)
      return Message.prepare
    }
    let changeCount = pasteboard.changeCount
    clipboardSnapshot = saved
    clipboardChangeCount = changeCount
    clipboardProvider = provider
    pendingPaste = provider
    provider.didRead = {
      self.restoreClipboard(saved, expectedChangeCount: changeCount, retries: 2)
    }
    // A destination may ignore Command-V and never request the promised text.
    DispatchQueue.main.asyncAfter(deadline: .now() + 30) {
      self.restoreClipboard(saved, expectedChangeCount: changeCount, retries: 2)
    }
    KeyboardInput.post(keystroke)
    return ""
  }

  private func restoreClipboard(_ saved: [NSPasteboardItem], expectedChangeCount: Int, retries: Int)
  {
    guard clipboardChangeCount == expectedChangeCount else { return }
    let pasteboard = NSPasteboard.general
    if pasteboard.changeCount == expectedChangeCount {
      let count = pasteboard.clearContents()
      if !saved.isEmpty && !pasteboard.writeObjects(saved) {
        guard pasteboard.changeCount == count else {
          clipboardSnapshot = nil
          clipboardChangeCount = nil
          clipboardProvider = nil
          return
        }
        clipboardChangeCount = count
        if retries > 0 {
          DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
            self.restoreClipboard(saved, expectedChangeCount: count, retries: retries - 1)
          }
        } else {
          NSLog("Could not restore dictation clipboard; keeping its owned snapshot for recovery.")
        }
        return
      }
    }
    clipboardSnapshot = nil
    clipboardChangeCount = nil
    clipboardProvider = nil
  }

}

/// The part of a field a read keeps around its selection.
enum FieldWindow {
  /// `window` UTF-16 units on each side of `selection`, clamped to the field and never splitting
  /// a surrogate pair at either edge. `units` is the whole value when it was read.
  static func bounds(units: [UInt16]?, length: Int, selection: CFRange, window: Int) -> (Int, Int) {
    let end = selection.location + selection.length
    var from = max(0, selection.location - window)
    var to = min(length, end + window)
    if let units {
      if from > 0, from < selection.location, UTF16.isTrailSurrogate(units[from]) { from += 1 }
      if to < units.count, to > end, UTF16.isLeadSurrogate(units[to - 1]) { to -= 1 }
    }
    return (from, to)
  }
}

/// Reads of the focused text field and its window for the options a person turned on. Secure
/// fields, Secure Keyboard Entry and Librelog's own windows are never read.
private enum FieldReader {
  /// The focused text element. Without `deep`, only where insertion itself asks Accessibility;
  /// with it, also web views and Electron apps, whose accessibility trees cost to build.
  static func element(deep: Bool) -> AXUIElement? {
    guard AXIsProcessTrusted(), let focus = Focus.current(), !focus.isSecure else { return nil }
    var element = focus.element
    if element == nil, deep, focus.pid != getpid() {
      let running = NSRunningApplication(processIdentifier: focus.pid)
      let app = AppTraits(
        bundleID: running?.bundleIdentifier, bundleURL: nil, isCurrentProcess: false)
      // A terminal's Accessibility text is its screen, not a field.
      if !app.isTerminal {
        let application = AXUIElementCreateApplication(focus.pid)
        AXUIElementSetMessagingTimeout(application, 1)
        element = application.element(kAXFocusedUIElementAttribute)
      }
    }
    guard let element, element.string(kAXSubroleAttribute) != kAXSecureTextFieldSubrole,
      FocusedText(role: element.string(kAXRoleAttribute)).isTextControl
        || element.isSettable(kAXSelectedTextAttribute)
    else { return nil }
    return element
  }

  /// Whether what has focus surely takes no text. A terminal's always does.
  static func noTextField() -> Bool {
    guard AXIsProcessTrusted(), let focus = Focus.current(), !focus.isTerminal, !focus.isSecure,
      focus.pid != getpid()
    else { return false }
    let application = AXUIElementCreateApplication(focus.pid)
    AXUIElementSetMessagingTimeout(application, 1)
    guard let element = focus.element ?? application.element(kAXFocusedUIElementAttribute) else {
      return false
    }
    return InsertionRoute.takesNoText(
      role: element.string(kAXRoleAttribute),
      textSettable: element.isSettable(kAXSelectedTextAttribute),
      bundleID: NSRunningApplication(processIdentifier: focus.pid)?.bundleIdentifier)
  }

  static func facts() -> String {
    guard AXIsProcessTrusted(), let focus = Focus.current() else { return "" }
    let running = NSRunningApplication(processIdentifier: focus.pid)
    let application = AXUIElementCreateApplication(focus.pid)
    AXUIElementSetMessagingTimeout(application, 1)
    var facts: [String: Any] = ["secure": focus.isSecure]
    facts["bundleId"] = running?.bundleIdentifier
    facts["appName"] = running?.localizedName
    facts["title"] = application.element(kAXFocusedWindowAttribute)?.string(kAXTitleAttribute)
    return json(facts)
  }

  /// The field around its selection, `window` UTF-16 units each side, as JSON; "" if unreadable.
  static func read(window: Int, deep: Bool) -> String {
    guard let element = element(deep: deep),
      let range = element.range(kAXSelectedTextRangeAttribute)
    else { return "" }
    var length = element.int(kAXNumberOfCharactersAttribute)
    var units: [UInt16]?
    if length.map({ $0 <= 200_000 }) ?? true, let value = element.string(kAXValueAttribute) {
      units = Array(value.utf16)
      length = units?.count
    }
    guard let length, range.location >= 0, range.length >= 0, range.length <= 100_000,
      range.location + range.length <= length
    else { return "" }
    let end = range.location + range.length
    let (from, to) = FieldWindow.bounds(
      units: units, length: length, selection: range, window: window)
    func slice(_ start: Int, _ stop: Int) -> String? {
      if start >= stop { return "" }
      if let units { return String(decoding: units[start..<stop], as: UTF16.self) }
      var part = CFRange(location: start, length: stop - start)
      guard let value = AXValueCreate(.cfRange, &part) else { return nil }
      var text: CFTypeRef?
      guard
        AXUIElementCopyParameterizedAttributeValue(
          element, kAXStringForRangeParameterizedAttribute as CFString, value, &text) == .success
      else { return nil }
      return text as? String
    }
    guard let before = slice(from, range.location), let selected = slice(range.location, end),
      let after = slice(end, to)
    else { return "" }
    // Text fields, combo and search boxes hold one line; text areas and web text areas more.
    let role = element.string(kAXRoleAttribute)
    let singleLine = role == kAXTextFieldRole || role == kAXComboBoxRole
    return json([
      "length": length, "start": range.location, "before": before, "selected": selected,
      "after": after, "singleLine": singleLine,
    ])
  }

  /// Where the caret is on screen, in AppKit's coordinates (from the bottom left); nil where the
  /// field doesn't say.
  @MainActor static func caretRect() -> NSRect? {
    guard let element = element(deep: true),
      let range = element.range(kAXSelectedTextRangeAttribute)
    else { return nil }
    func bounds(_ location: Int, _ length: Int) -> CGRect? {
      var part = CFRange(location: location, length: length)
      guard let value = AXValueCreate(.cfRange, &part) else { return nil }
      var result: CFTypeRef?
      guard
        AXUIElementCopyParameterizedAttributeValue(
          element, kAXBoundsForRangeParameterizedAttribute as CFString, value, &result) == .success,
        let result, CFGetTypeID(result) == AXValueGetTypeID()
      else { return nil }
      var rect = CGRect.zero
      // swiftlint:disable:next force_cast
      guard AXValueGetValue(result as! AXValue, .cgRect, &rect), rect.height > 0 else { return nil }
      return rect
    }
    // Some apps give an empty range no bounds: the letter before the caret ends where it is.
    let rect: CGRect
    if let caret = bounds(range.location, 0) {
      rect = caret
    } else if range.location > 0, let letter = bounds(range.location - 1, 1) {
      rect = CGRect(x: letter.maxX, y: letter.minY, width: 0, height: letter.height)
    } else {
      return nil
    }
    guard let primary = NSScreen.screens.first else { return nil }
    return NSRect(
      x: rect.minX, y: primary.frame.maxY - rect.maxY, width: rect.width, height: rect.height)
  }

  /// Static text of the field's window in reading order, the newest `max` characters, within a
  /// small time and node budget. Secure fields and the field itself are skipped.
  static func windowText(max: Int) -> String {
    guard let element = element(deep: true), let window = element.element(kAXWindowAttribute)
    else { return "" }
    let deadline = Date().addingTimeInterval(0.25)
    var parts: [String] = []
    var visited = 0
    func walk(_ node: AXUIElement, depth: Int) {
      guard visited < 800, depth < 30, Date() < deadline, !CFEqual(node, element) else { return }
      visited += 1
      AXUIElementSetMessagingTimeout(node, 0.2)
      if node.string(kAXSubroleAttribute) == kAXSecureTextFieldSubrole { return }
      if node.string(kAXRoleAttribute) == kAXStaticTextRole,
        let text = node.string(kAXValueAttribute)?.trimmingCharacters(in: .whitespacesAndNewlines),
        !text.isEmpty
      {
        parts.append(text)
      }
      guard let children = node.value(kAXChildrenAttribute) as? [AXUIElement] else { return }
      for child in children { walk(child, depth: depth + 1) }
    }
    walk(window, depth: 0)
    return String(parts.joined(separator: "\n").suffix(max))
  }

  /// The http(s) address of the page the focused browser window shows, from the first web
  /// area's `AXURL`, searched breadth first within a small node and time budget; a web area's
  /// content is never entered. "" if none. Adapted from Hex at 96d8ed31
  /// (`src/dictation/browser_page.rs`), MIT, Copyright (c) 2026 Christopher Langton.
  static func browserURL() -> String {
    guard AXIsProcessTrusted(), let focus = Focus.current() else { return "" }
    let application = AXUIElementCreateApplication(focus.pid)
    AXUIElementSetMessagingTimeout(application, 0.25)
    guard
      let window = application.element(kAXFocusedWindowAttribute)
        ?? application.element(kAXMainWindowAttribute)
    else { return "" }
    let deadline = Date().addingTimeInterval(0.15)
    var queue: [(AXUIElement, Int)] = [(window, 0)]
    var read = 0
    while !queue.isEmpty, read < 400, Date() < deadline {
      let (node, depth) = queue.removeFirst()
      read += 1
      AXUIElementSetMessagingTimeout(node, 0.1)
      if node.string(kAXRoleAttribute) == "AXWebArea" {
        if let url = node.value("AXURL") as? URL, url.scheme == "https" || url.scheme == "http" {
          return url.absoluteString
        }
        continue
      }
      guard depth < 40, let children = node.value(kAXChildrenAttribute) as? [AXUIElement] else {
        continue
      }
      queue.append(contentsOf: children.map { ($0, depth + 1) })
    }
    return ""
  }

  private static func json(_ object: [String: Any]) -> String {
    guard let data = try? JSONSerialization.data(withJSONObject: object) else { return "" }
    return String(decoding: data, as: UTF8.self)
  }
}

private func onMain<T>(_ work: () -> T) -> T {
  Thread.isMainThread ? work() : DispatchQueue.main.sync(execute: work)
}

@_cdecl("_capture_dictation_target")
public func captureDictationTarget() -> SRString {
  SRString(onMain { DictationTarget.shared.capture() })
}

@_cdecl("_dictation_no_text_field")
public func dictationNoTextField() -> Bool {
  onMain { FieldReader.noTextField() }
}

@_cdecl("_insert_dictation_text")
public func insertDictationText(target: SRString, text: SRString) -> SRString {
  let token = target.toString()
  let text = text.toString()
  // Rust calls this off the main thread, so waiting here doesn't stall the indicator.
  guard KeyboardInput.waitForModifierRelease() else { return SRString(Message.shortcutHeld) }
  let result = onMain { DictationTarget.shared.insert(token: token, text: text) }
  guard result.isEmpty, let typing = onMain({ DictationTarget.shared.takePendingTyping() }) else {
    return SRString(result)
  }
  return SRString(typing.run())
}

/// The focused window of the app `pid`, as a number; 0 when it can't be told.
@_cdecl("_dictation_front_window")
public func dictationFrontWindow(pid: Int) -> Int {
  onMain { FrontWindows.shared.focused(in: pid_t(pid)) }
}

/// Brings the app `pid` to the front, with its window `window` over its others.
@_cdecl("_dictation_bring_forward")
public func dictationBringForward(pid: Int, window: Int) {
  onMain { FrontWindows.shared.bringForward(pid_t(pid), id: window) }
}

@_cdecl("_press_dictation_shift_return")
public func pressDictationShiftReturn() -> SRString {
  guard KeyboardInput.waitForModifierRelease() else { return SRString(Message.shortcutHeld) }
  return SRString(onMain { DictationTarget.shared.pressShiftReturn() })
}

@_cdecl("_set_dictation_insertion")
public func setDictationInsertion(json: SRString) {
  let options = try? JSONDecoder().decode(
    InsertionOptions.self, from: Data(json.toString().utf8))
  // Never waits for the main thread: a caller without a main run loop, such as a test, would
  // hang. The main queue is serial, so the next insertion still sees these options.
  DispatchQueue.main.async { DictationTarget.shared.options = options }
}

@_cdecl("_press_dictation_return")
public func pressDictationReturn() -> SRString {
  // A held Shift would make it a new line, Command or Option another shortcut.
  guard KeyboardInput.waitForModifierRelease() else { return SRString(Message.shortcutHeld) }
  return SRString(onMain { DictationTarget.shared.pressReturn() })
}

@_cdecl("_press_dictation_key")
public func pressDictationKey(code: Int, command: Bool, count: Int) -> SRString {
  guard KeyboardInput.waitForModifierRelease() else { return SRString(Message.shortcutHeld) }
  return SRString(
    onMain { () -> String in
      guard AXIsProcessTrusted(), let focus = Focus.current(), !focus.isSecure else {
        return Message.focusChanged
      }
      guard let source = CGEventSource(stateID: .combinedSessionState) else {
        return Message.failed
      }
      let flags: CGEventFlags = command ? .maskCommand : []
      for _ in 0..<max(count, 0) {
        guard
          let down = CGEvent(
            keyboardEventSource: source, virtualKey: CGKeyCode(code), keyDown: true),
          let up = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(code), keyDown: false)
        else { return Message.failed }
        down.flags = flags
        up.flags = flags
        KeyboardInput.post([down, up])
      }
      return ""
    })
}

/// Erases `erase` characters before the caret and types `text`, for a dictation typed while it is
/// spoken. 0 once done; 1 when a modifier key stayed down for `timeout` seconds and 2 when keys
/// can't go to the focused app, with nothing pressed either way.
@_cdecl("_dictation_retype")
public func dictationRetype(erase: Int, text: SRString, timeout: Double) -> Int {
  let text = text.toString()
  guard KeyboardInput.waitForModifierRelease(timeout: timeout) else { return 1 }
  return onMain { () -> Int in
    guard AXIsProcessTrusted(), let focus = Focus.current(), !focus.isSecure,
      let backspaces = KeyboardInput.backspaces(erase)
    else { return 2 }
    KeyboardInput.post(backspaces)
    return KeyboardInput.type(text) ? 0 : 2
  }
}

@_cdecl("_press_dictation_command_return")
public func pressDictationCommandReturn() -> SRString {
  guard KeyboardInput.waitForModifierRelease() else { return SRString(Message.shortcutHeld) }
  return SRString(onMain { DictationTarget.shared.pressCommandReturn() })
}

@_cdecl("_dictation_field_facts")
public func dictationFieldFacts() -> SRString {
  SRString(onMain { FieldReader.facts() })
}

@_cdecl("_dictation_field_read")
public func dictationFieldRead(window: Int, deep: Bool) -> SRString {
  SRString(onMain { FieldReader.read(window: window, deep: deep) })
}

@_cdecl("_dictation_window_text")
public func dictationWindowText(max: Int) -> SRString {
  SRString(onMain { FieldReader.windowText(max: max) })
}

@_cdecl("_dictation_secure_input_holder")
public func dictationSecureInputHolder() -> SRString {
  SRString(SecureInput.holderName() ?? "")
}

@_cdecl("_dictation_browser_url")
public func dictationBrowserURL() -> SRString {
  SRString(onMain { FieldReader.browserURL() })
}

/// Shows an autocomplete suggestion beside the caret, with the `key` that takes it; an empty
/// `text` hides it.
@_cdecl("_show_suggestion")
public func showSuggestion(text: SRString, key: SRString) {
  let text = text.toString()
  let key = key.toString()
  DispatchQueue.main.async {
    SuggestionPanel.shared.show(text, key: key, caret: text.isEmpty ? nil : FieldReader.caretRect())
  }
}

/// Waits up to `timeout` seconds for the app to read what the last insertion pasted, so the next
/// one doesn't replace it first. True once it has, or when that insertion pasted nothing.
@_cdecl("_wait_for_dictation_paste_read")
public func waitForDictationPasteRead(timeout: Double) -> Bool {
  // The read arrives on the main thread, which waiting there would hold up.
  if Thread.isMainThread { return false }
  guard let paste = onMain({ DictationTarget.shared.takePendingPaste() }) else { return true }
  return paste.read.wait(timeout: .now() + timeout) == .success
}
