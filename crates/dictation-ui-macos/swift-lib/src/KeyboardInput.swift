import Carbon
import CoreGraphics
import Foundation

/// One keyboard layout's Unicode key map.
struct KeyboardLayout {
  private let data: CFData

  init?(_ source: TISInputSource) {
    guard let property = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData)
    else { return nil }
    data = Unmanaged<CFData>.fromOpaque(property).takeUnretainedValue()
  }

  /// Text Input Sources must be read on the main thread.
  static func current() -> KeyboardLayout? {
    TISCopyCurrentKeyboardLayoutInputSource().flatMap { KeyboardLayout($0.takeRetainedValue()) }
  }

  static func asciiCapable() -> KeyboardLayout? {
    TISCopyCurrentASCIICapableKeyboardLayoutInputSource().flatMap {
      KeyboardLayout($0.takeRetainedValue())
    }
  }

  /// What `keyCode` types on this layout, with or without Command held.
  func character(for keyCode: CGKeyCode, command: Bool) -> String? {
    character(for: keyCode, modifiers: command ? UInt32(cmdKey >> 8) : 0)
  }

  /// What `keyCode` types with `modifiers` (Carbon modifier bits shifted right by 8) held.
  func character(for keyCode: CGKeyCode, modifiers: UInt32) -> String? {
    guard let bytes = CFDataGetBytePtr(data) else { return nil }
    let layout = UnsafeRawPointer(bytes).assumingMemoryBound(to: UCKeyboardLayout.self)
    var deadKeyState: UInt32 = 0
    var length = 0
    var characters = [UniChar](repeating: 0, count: 4)
    let status = UCKeyTranslate(
      layout, keyCode, UInt16(kUCKeyActionDisplay), modifiers,
      UInt32(LMGetKbdType()), OptionBits(kUCKeyTranslateNoDeadKeysMask), &deadKeyState,
      characters.count, &length, &characters)
    guard status == noErr, length > 0 else { return nil }
    return String(utf16CodeUnits: characters, count: length)
  }

  /// The first key that types `character`, ignoring case.
  func keyCode(typing character: String, command: Bool) -> CGKeyCode? {
    (0..<128).lazy.map { CGKeyCode($0) }.first {
      self.character(for: $0, command: command)?.lowercased() == character
    }
  }
}

enum KeyboardInput {
  /// Quartz keeps at most 20 UTF-16 units of a keyboard event's string.
  static let maxUnitsPerEvent = 20

  /// The key that pastes, matched the way AppKit matches Command-V: the Command layer first
  /// ("Dvorak - QWERTY Command" switches to QWERTY there), then the plain layer, then the
  /// ASCII-capable layout for layouts without Latin letters.
  static func pasteKeyCode(
    active: KeyboardLayout?, asciiCapable: @autoclosure () -> KeyboardLayout?
  ) -> CGKeyCode {
    let find = { (layout: KeyboardLayout?) in
      layout?.keyCode(typing: "v", command: true) ?? layout?.keyCode(typing: "v", command: false)
    }
    return find(active) ?? find(asciiCapable()) ?? CGKeyCode(kVK_ANSI_V)
  }

  /// Command-V on the active layout, to post with `post(_:)`.
  static func pasteKeystroke() -> [CGEvent]? {
    let keyCode = pasteKeyCode(active: .current(), asciiCapable: .asciiCapable())
    guard let source = CGEventSource(stateID: .combinedSessionState),
      let down = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: true),
      let up = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: false)
    else { return nil }
    // Only V carries Command. Posting the Command key itself would read as a tap of it to a
    // double-tap Command dictation shortcut.
    down.flags = .maskCommand
    up.flags = .maskCommand
    return [down, up]
  }

  /// Return with no modifier, which sends in chats and runs the line in terminals.
  static func returnKeystroke() -> [CGEvent]? {
    let key = CGKeyCode(kVK_Return)
    guard let source = CGEventSource(stateID: .combinedSessionState),
      let down = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: true),
      let up = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: false)
    else { return nil }
    down.flags = []
    up.flags = []
    return [down, up]
  }

  /// Backspace pressed `count` times, to post with `post(_:)`.
  static func backspaces(_ count: Int) -> [CGEvent]? {
    guard let source = CGEventSource(stateID: .combinedSessionState) else { return nil }
    var events: [CGEvent] = []
    for _ in 0..<max(count, 0) {
      for keyDown in [true, false] {
        guard
          let event = CGEvent(
            keyboardEventSource: source, virtualKey: CGKeyCode(kVK_Delete), keyDown: keyDown)
        else { return nil }
        event.flags = []
        events.append(event)
      }
    }
    return events
  }

  static func post(_ events: [CGEvent]) {
    for event in events { event.post(tap: .cghidEventTap) }
  }

  enum Stroke: Equatable {
    case text([UniChar])
    case lineBreak
  }

  /// Splits text into events of at most `maxUnitsPerEvent` UTF-16 units without splitting a
  /// surrogate pair. `\r\n`, `\n` and `\r` each become one line break.
  static func strokes(_ text: String) -> [Stroke] {
    var strokes: [Stroke] = []
    var units: [UniChar] = []
    var scalars = text.unicodeScalars.makeIterator()
    var next = scalars.next()
    while let scalar = next {
      next = scalars.next()
      if scalar == "\r" || scalar == "\n" {
        if scalar == "\r" && next == "\n" { next = scalars.next() }
        if !units.isEmpty { strokes.append(.text(units)) }
        units = []
        strokes.append(.lineBreak)
        continue
      }
      let encoded = Array(String(scalar).utf16)
      if units.count + encoded.count > maxUnitsPerEvent {
        strokes.append(.text(units))
        units = []
      }
      units += encoded
    }
    if !units.isEmpty { strokes.append(.text(units)) }
    return strokes
  }

  /// Types text without the clipboard. Line breaks are Shift-Return, so chat boxes insert a
  /// newline instead of sending.
  static func type(_ text: String) -> Bool {
    guard let source = CGEventSource(stateID: .combinedSessionState) else { return false }
    var events: [CGEvent] = []
    for stroke in strokes(text) {
      for keyDown in [true, false] {
        let keyCode = stroke == .lineBreak ? CGKeyCode(kVK_Return) : 0
        guard
          let event = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: keyDown)
        else { return false }
        if case .text(let units) = stroke {
          event.flags = []
          event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
        } else {
          event.flags = .maskShift
        }
        events.append(event)
      }
    }
    // Every event exists before any is posted, so a failure never types part of the text.
    post(events)
    return true
  }

  /// The key, and the Shift and Option it needs, that types each of `characters` on `layout`.
  /// Read on the main thread, where Text Input Sources must be.
  static func keyMap(for characters: Set<Character>, layout: KeyboardLayout?) -> [Character: Key] {
    guard let layout else { return [:] }
    let layers: [(UInt32, CGEventFlags)] = [
      (0, []),
      (UInt32(shiftKey >> 8), .maskShift),
      (UInt32(optionKey >> 8), .maskAlternate),
      (UInt32((shiftKey | optionKey) >> 8), [.maskShift, .maskAlternate]),
    ]
    var keys: [Character: Key] = [:]
    for (modifiers, flags) in layers {
      for code in 0..<128 {
        guard let typed = layout.character(for: CGKeyCode(code), modifiers: modifiers),
          typed.count == 1, let character = typed.first, characters.contains(character),
          keys[character] == nil
        else { continue }
        keys[character] = Key(code: CGKeyCode(code), flags: flags)
      }
    }
    return keys
  }

  struct Key {
    let code: CGKeyCode
    let flags: CGEventFlags
  }

  /// Types `text` as the keys of `keys`, a character no key types as itself, and a line break as
  /// Shift-Return, as `type(_:)` does.
  static func type(_ text: String, keys: [Character: Key]) -> Bool {
    guard let source = CGEventSource(stateID: .combinedSessionState) else { return false }
    var events: [CGEvent] = []
    for character in text {
      let key: Key
      if character.isNewline {
        key = Key(code: CGKeyCode(kVK_Return), flags: .maskShift)
      } else if let known = keys[character] {
        key = known
      } else {
        guard type(String(character)) else { return false }
        continue
      }
      for keyDown in [true, false] {
        guard
          let event = CGEvent(keyboardEventSource: source, virtualKey: key.code, keyDown: keyDown)
        else { return false }
        event.flags = key.flags
        events.append(event)
      }
      post(events)
      events = []
    }
    return true
  }

  /// Waits for the keys of the dictation shortcut to come up, so a held Option or Shift can't turn
  /// Command-V into another shortcut. Blocks the calling thread; never call it on the main thread.
  static func waitForModifierRelease(timeout: TimeInterval = 2) -> Bool {
    let deadline = Date().addingTimeInterval(timeout)
    while true {
      let flags = CGEventSource.flagsState(.hidSystemState)
      let keyDown = modifierKeyCodes.contains {
        CGEventSource.keyState(.hidSystemState, key: CGKeyCode($0))
      }
      let released = releaseLock.withLock {
        release.isReleased(flags: flags, keyDown: keyDown, at: Date())
      }
      if released { return true }
      if Date() >= deadline { return false }
      Thread.sleep(forTimeInterval: 0.01)
    }
  }

  /// Kept between waits: live typing waits, checks that nobody typed, and then asks once more with
  /// no time left, when flags that no key holds must already be known as such.
  private static var release = ModifierRelease()
  private static let releaseLock = NSLock()

  private static let modifierKeyCodes = [
    kVK_Command, kVK_RightCommand, kVK_Option, kVK_RightOption, kVK_Control, kVK_RightControl,
    kVK_Shift, kVK_RightShift,
  ]
}

/// Tells a held modifier from one the flags only seem to hold.
///
/// Command-V is posted as a V that carries Command, and no Command key ever comes up after it, so
/// the flags can go on saying Command is down until the next real key. The insertion after a paste
/// waited for that and gave up, although nobody held anything.
struct ModifierRelease {
  /// How long the flags may be alone in saying a modifier is held before the keys are believed.
  static let disagreement: TimeInterval = 0.15
  private static let held: CGEventFlags = [
    .maskCommand, .maskAlternate, .maskControl, .maskShift, .maskSecondaryFn,
  ]

  /// How long after it was last asked it still counts what it saw then.
  private static let memory: TimeInterval = 1

  private var disagreeingSince: Date?
  private var lastAsked = Date.distantPast

  /// Fn has no key state to compare with, and nothing here posts it, so its flag is believed.
  mutating func isReleased(flags: CGEventFlags, keyDown: Bool, at now: Date) -> Bool {
    if now.timeIntervalSince(lastAsked) > Self.memory { disagreeingSince = nil }
    lastAsked = now
    let held = flags.intersection(Self.held)
    guard !held.isEmpty else {
      disagreeingSince = nil
      return true
    }
    guard !keyDown, !held.contains(.maskSecondaryFn) else {
      disagreeingSince = nil
      return false
    }
    let since = disagreeingSince ?? now
    disagreeingSince = since
    return now.timeIntervalSince(since) >= Self.disagreement
  }
}
