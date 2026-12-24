import ApplicationServices
import Foundation

/// How dictated text reaches the app that has keyboard focus.
enum InsertionRoute: Equatable {
  /// Replaces the focused field's selection through Accessibility, leaving the clipboard alone.
  case accessibility
  /// Puts the text on the clipboard, posts Command-V, then restores the clipboard.
  case paste
  /// Posts the text as keystrokes.
  case type
  /// Posts the text as keystrokes a short block at a time, off the main thread, so a terminal reads
  /// each block apart; with `keys`, as the keys of the active layout, which remote desktops pass on.
  case typeInBlocks(keys: Bool)

  /// Chromium 155 and 156 on macOS can drop a Command-V that races their own pasteboard change
  /// notification, however long the paste waits (fixed in 157).
  static let clipboardRaceChromium = 155...156

  /// Terminals send keystrokes and pastes to a shell. Their Accessibility text is the screen.
  static let terminalBundleIDs: Set<String> = [
    "com.apple.Terminal",
    "com.cmuxterm.app",
    "com.github.wez.wezterm",
    "com.googlecode.iterm2",
    "com.mitchellh.ghostty",
    "com.raphaelamorim.rio",
    "net.kovidgoyal.kitty",
    "org.alacritty",
  ]

  /// Remote desktops that pass on the keys of the keyboard, not typed text, and not a clipboard they
  /// have not synced yet: Apple's Screen Sharing, Omnissa Horizon Client and the VMware Horizon
  /// Client it was before.
  static let remoteDesktopBundleIDs: Set<String> = [
    "com.apple.ScreenSharing",
    "com.omnissa.horizon.client.mac",
    "com.vmware.horizon",
  ]

  /// The route an app takes whatever is focused in it, or nil when the focused element decides.
  /// Chromium, Electron and Gecko accept Accessibility edits they never apply, so they are never
  /// asked; querying them would also build their accessibility trees.
  static func forApp(_ app: AppTraits) -> InsertionRoute? {
    if app.isRemoteDesktop { return .typeInBlocks(keys: true) }
    if app.chromiumMajorVersions.contains(where: clipboardRaceChromium.contains) { return .type }
    // Librelog would have to answer its own Accessibility requests on the blocked main thread.
    if app.isCurrentProcess || app.embedsChromium || app.embedsGecko || app.isTerminal {
      return .paste
    }
    return nil
  }

  /// The route Settings > Dictation's insertion method takes instead of this one, the app's own.
  /// macOS pastes with Command-V whichever paste keys were chosen. A line break typed into a
  /// terminal would run the line, so a terminal gets text that breaks lines pasted.
  func chosen(method: String, typeInTerminals: Bool, isTerminal: Bool, text: String)
    -> InsertionRoute
  {
    let pasteInTerminal = isTerminal && text.contains(where: \.isNewline)
    switch method {
    case "controlV", "controlShiftV", "shiftInsert":
      return .paste
    case "type":
      guard isTerminal else { return .type }
      return pasteInTerminal ? .paste : .typeInBlocks(keys: false)
    case "keys":
      return pasteInTerminal ? .paste : .typeInBlocks(keys: true)
    default:
      return isTerminal && typeInTerminals && !pasteInTerminal ? .typeInBlocks(keys: false) : self
    }
  }

  /// The controls whose role alone rules text out. Groups, tables, web areas and windows stay out:
  /// games, spreadsheets, web editors and remote desktops take keys through them.
  static let textlessRoles: Set<String> = [
    kAXButtonRole, kAXCheckBoxRole, kAXDisclosureTriangleRole, kAXImageRole, "AXLink",
    kAXListRole, kAXMenuBarItemRole, kAXMenuBarRole, kAXMenuButtonRole, kAXMenuItemRole,
    kAXMenuRole, kAXOutlineRole, kAXPopUpButtonRole, kAXRadioButtonRole, kAXSliderRole,
    kAXToolbarRole,
  ]

  /// Whether what has focus surely takes no text. The Finder's icons and desktop have roles of
  /// their own, but it only takes text in its text fields. A remote desktop may be drawn as an image.
  static func takesNoText(role: String?, textSettable: Bool, bundleID: String?) -> Bool {
    guard let role, !textSettable, !FocusedText(role: role).isTextControl,
      !remoteDesktopBundleIDs.contains(bundleID ?? "")
    else { return false }
    return textlessRoles.contains(role) || bundleID == "com.apple.finder"
  }

  /// Accessibility only for an editable native text control. Web content may ignore the edit, or
  /// apply it without telling the page's editor.
  static func forFocus(_ focus: FocusedText?) -> InsertionRoute {
    guard let focus, focus.isTextControl, focus.selectedTextSettable,
      focus.characterCount != nil, !focus.inWebArea
    else { return .paste }
    return .accessibility
  }
}

/// What an app's bundle says about how it handles text input.
struct AppTraits {
  var bundleID: String?
  var isCurrentProcess = false
  /// Electron, CEF and Chromium browsers ship `<Name> Framework.framework`.
  var embedsChromium = false
  /// Every Chromium version in the bundle: a browser that staged an update has two.
  var chromiumMajorVersions: [Int] = []
  /// Firefox and its forks ship Gecko as `Contents/MacOS/XUL`.
  var embedsGecko = false

  var isTerminal: Bool {
    guard let bundleID else { return false }
    return InsertionRoute.terminalBundleIDs.contains(bundleID)
      || bundleID.hasPrefix("dev.warp.Warp")
  }

  var isRemoteDesktop: Bool {
    bundleID.map(InsertionRoute.remoteDesktopBundleIDs.contains) ?? false
  }

  init(bundleID: String?, bundleURL: URL?, isCurrentProcess: Bool) {
    self.bundleID = bundleID
    self.isCurrentProcess = isCurrentProcess
    guard let contents = bundleURL?.appendingPathComponent("Contents") else { return }
    let files = FileManager.default
    embedsGecko = files.fileExists(atPath: contents.appendingPathComponent("MacOS/XUL").path)
    let frameworks = contents.appendingPathComponent("Frameworks")
    for name in (try? files.contentsOfDirectory(atPath: frameworks.path)) ?? []
    where name.hasSuffix("Framework.framework") {
      embedsChromium = true
      // Chromium names its versions `<major>.<minor>.<build>.<patch>`; Electron uses `A`.
      let versions = frameworks.appendingPathComponent(name).appendingPathComponent("Versions")
      chromiumMajorVersions += ((try? files.contentsOfDirectory(atPath: versions.path)) ?? [])
        .compactMap(Self.chromiumMajorVersion)
    }
  }

  static func chromiumMajorVersion(_ version: String) -> Int? {
    let components = version.split(separator: ".", omittingEmptySubsequences: false)
      .compactMap { Int($0) }
    return components.count == 4 ? components[0] : nil
  }
}

/// The focused element, as far as choosing a route needs it.
struct FocusedText {
  var role: String?
  var selectedTextSettable = false
  /// Read before inserting, so the insertion can be checked afterwards.
  var characterCount: Int?
  var inWebArea = false

  var isTextControl: Bool {
    [kAXTextFieldRole, kAXTextAreaRole, kAXComboBoxRole].contains(role ?? "")
  }
}
