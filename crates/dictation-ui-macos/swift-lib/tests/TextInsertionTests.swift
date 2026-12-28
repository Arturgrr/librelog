import AppKit
import Carbon
import XCTest

@testable import swift_lib

final class TextInsertionTests: XCTestCase {
  /// Key code 9 is V only where V sits on QWERTY. Dvorak moves it, and "Dvorak - QWERTY Command"
  /// switches back to QWERTY while Command is held.
  func testPasteKeyFollowsTheActiveLayoutsCommandLayer() throws {
    let expected: [(String, CGKeyCode)] = [
      ("com.apple.keylayout.US", 9),
      ("com.apple.keylayout.French", 9),
      ("com.apple.keylayout.Dvorak", 47),
      ("com.apple.keylayout.DVORAK-QWERTYCMD", 9),
      ("com.apple.keylayout.Russian", 9),
    ]
    for (id, keyCode) in expected {
      let filter = [kTISPropertyInputSourceID as String: id] as CFDictionary
      let sources = TISCreateInputSourceList(filter, true)?.takeRetainedValue() as? [TISInputSource]
      let layout = try XCTUnwrap(sources?.first.flatMap(KeyboardLayout.init), id)
      XCTAssertEqual(KeyboardInput.pasteKeyCode(active: layout, asciiCapable: nil), keyCode, id)
    }
  }

  /// Electron, Chromium and terminals took the Accessibility path, which reports success without
  /// inserting; Chromium 155 and 156 also drop a pasted Command-V.
  func testAppsWithUnreliableAccessibilityTextNeverUseIt() throws {
    let root = FileManager.default.temporaryDirectory
      .appendingPathComponent("dictation-route-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: root) }
    func bundle(_ name: String, _ paths: [String]) throws -> URL {
      let bundle = root.appendingPathComponent(name)
      for path in paths {
        let url = bundle.appendingPathComponent("Contents").appendingPathComponent(path)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
      }
      return bundle
    }
    func route(_ bundleID: String, _ url: URL?) -> InsertionRoute? {
      InsertionRoute.forApp(AppTraits(bundleID: bundleID, bundleURL: url, isCurrentProcess: false))
    }

    let electron = try bundle("Slack.app", ["Frameworks/Electron Framework.framework/Versions/A"])
    let staged = try bundle(
      "Chrome.app",
      [
        "Frameworks/Google Chrome Framework.framework/Versions/156.0.8078.48",
        "Frameworks/Google Chrome Framework.framework/Versions/157.0.8103.15",
      ])
    let fixed = try bundle(
      "Edge.app", ["Frameworks/Microsoft Edge Framework.framework/Versions/157.0.8103.15"])
    let firefox = try bundle("Firefox.app", ["MacOS/XUL"])
    let native = try bundle("TextEdit.app", ["Frameworks/Sparkle.framework/Versions/B"])

    XCTAssertEqual(route("com.tinyspeck.slackmacgap", electron), .paste)
    XCTAssertEqual(route("com.google.Chrome", staged), .type)
    XCTAssertEqual(route("com.microsoft.edgemac", fixed), .paste)
    XCTAssertEqual(route("org.mozilla.firefox", firefox), .paste)
    XCTAssertEqual(route("com.mitchellh.ghostty", nil), .paste)
    XCTAssertNil(route("com.apple.TextEdit", native))
    XCTAssertEqual(route("com.omnissa.horizon.client.mac", nil), .typeInBlocks(keys: true))
    XCTAssertEqual(route("com.apple.ScreenSharing", nil), .typeInBlocks(keys: true))

    let field = FocusedText(
      role: kAXTextAreaRole, selectedTextSettable: true, characterCount: 0, inWebArea: false)
    XCTAssertEqual(InsertionRoute.forFocus(field), .accessibility)
    var webField = field
    webField.inWebArea = true
    XCTAssertEqual(InsertionRoute.forFocus(webField), .paste)
    XCTAssertEqual(InsertionRoute.forFocus(nil), .paste)
  }

  /// A dictation finished over a button or the Finder's files was pasted into nothing. A game, a
  /// spreadsheet or a web editor, whose focus isn't a text field either, must still get it.
  func testOnlyWhatSurelyTakesNoTextCountsAsNoTextField() {
    func takesNone(_ role: String?, settable: Bool = false, app: String = "com.example.app") -> Bool
    { InsertionRoute.takesNoText(role: role, textSettable: settable, bundleID: app) }
    XCTAssertTrue(takesNone(kAXButtonRole))
    XCTAssertFalse(takesNone(kAXImageRole, app: "com.apple.ScreenSharing"))
    XCTAssertTrue(takesNone(kAXGroupRole, app: "com.apple.finder"))
    XCTAssertFalse(takesNone(kAXTextFieldRole, app: "com.apple.finder"))
    XCTAssertFalse(takesNone(kAXListRole, settable: true))
    for role in [nil, kAXWindowRole, kAXGroupRole, kAXTableRole, "AXWebArea"] {
      XCTAssertFalse(takesNone(role))
    }
  }

  /// A Quartz keyboard event carries at most 20 UTF-16 units; a split surrogate pair types
  /// garbage, and a bare Return sends a chat message.
  func testTypedTextKeepsSurrogatePairsWholeAndBreaksLinesWithShiftReturn() {
    let text = { (text: String) in KeyboardInput.Stroke.text(Array(text.utf16)) }
    XCTAssertEqual(
      KeyboardInput.strokes("abcdefghijklmnopqrs😀z\r\nnext\n"),
      [text("abcdefghijklmnopqrs"), text("😀z"), .lineBreak, text("next"), .lineBreak])
  }

  /// A read that cut an emoji in half at its window's edge sent a broken character to the model
  /// and made the selection's fingerprint differ on every read.
  func testAFieldReadNeverSplitsASurrogatePairAtItsEdges() {
    let units = Array("ab😀cd😀ef".utf16)
    let selection = CFRange(location: 4, length: 2)
    let (from, to) = FieldWindow.bounds(
      units: units, length: units.count, selection: selection, window: 1)
    XCTAssertEqual(from, 4)
    XCTAssertEqual(to, 6)
    let (all, end) = FieldWindow.bounds(
      units: units, length: units.count, selection: selection, window: 100)
    XCTAssertEqual(all, 0)
    XCTAssertEqual(end, units.count)
  }

  /// The Command that a paste's V carried stayed in the flags with no key down, and the next
  /// dictation failed after waiting two seconds for it to come up.
  func testAModifierNoKeyHoldsDoesNotKeepTheNextInsertionWaiting() {
    let start = Date()
    let at = { (seconds: TimeInterval) in start.addingTimeInterval(seconds) }
    var left = ModifierRelease()
    XCTAssertFalse(left.isReleased(flags: .maskCommand, keyDown: false, at: start))
    XCTAssertFalse(left.isReleased(flags: .maskCommand, keyDown: false, at: at(0.1)))
    XCTAssertTrue(left.isReleased(flags: .maskCommand, keyDown: false, at: at(0.2)))
    // Live typing asks again with no time to wait, but not much later.
    XCTAssertTrue(left.isReleased(flags: .maskCommand, keyDown: false, at: at(0.4)))
    XCTAssertFalse(left.isReleased(flags: .maskCommand, keyDown: false, at: at(5)))

    var held = ModifierRelease()
    for second in 0..<5 {
      XCTAssertFalse(
        held.isReleased(flags: .maskCommand, keyDown: true, at: at(TimeInterval(second))))
    }
    XCTAssertFalse(held.isReleased(flags: .maskSecondaryFn, keyDown: false, at: at(9)))
    XCTAssertFalse(held.isReleased(flags: .maskSecondaryFn, keyDown: false, at: at(10)))
    XCTAssertTrue(held.isReleased(flags: [], keyDown: false, at: at(10)))
  }

  /// A fixed wait after Command-V let the next insertion replace the clipboard before a slow app
  /// read it. The next one now waits until the app asks the paste's provider for the text.
  func testAPasteCountsAsReadOnlyOnceAnAppAsksForTheText() {
    let provider = DictationPasteProvider(text: "Hello")
    XCTAssertEqual(provider.read.wait(timeout: .now()), .timedOut)
    let item = NSPasteboardItem()
    provider.pasteboard(nil, item: item, provideDataForType: .string)
    XCTAssertEqual(provider.read.wait(timeout: .now()), .success)
    XCTAssertEqual(item.string(forType: .string), "Hello")
  }
}
