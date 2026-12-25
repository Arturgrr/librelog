// What a recording keeps beside its movie, as plain data and arithmetic:
// the camera's place as it was moved, the clicks and shortcuts, and how
// each shows at a moment. Which keys are kept is decided here, in one place:
// shortcuts only, never what is typed. The desktop app's preview
// (`apps/desktop/src/capture/video/tracks.ts`) does the same sums, and both
// are tested with the same numbers.

import CoreGraphics
import Foundation

/// Where the camera shows on the picture, 0 to 1 from its top-left corner,
/// with its corners' radius as a share of its shorter side.
struct CaptureCameraPlace: Codable, Equatable {
  var x: Double
  var y: Double
  var width: Double
  var height: Double
  var radius: Double

  var rect: CGRect { CGRect(x: x, y: y, width: width, height: height) }

  init(x: Double, y: Double, width: Double, height: Double, radius: Double) {
    self.x = x
    self.y = y
    self.width = width
    self.height = height
    self.radius = radius
  }

  init(rect: CGRect, radius: CGFloat) {
    self.init(
      x: Double(rect.minX), y: Double(rect.minY), width: Double(rect.width),
      height: Double(rect.height), radius: Double(radius))
  }
}

/// The camera's place from `tMs` of the movie on.
struct CaptureCameraMove: Codable, Equatable {
  var tMs: Int
  var place: CaptureCameraPlace

  enum CodingKeys: String, CodingKey {
    case tMs = "t_ms"
    case place
  }
}

/// The camera's places as they are recorded: a drag gives one a frame.
struct CaptureCameraTrack: Equatable {
  static let limit = 600

  private(set) var moves: [CaptureCameraMove] = []

  mutating func add(_ place: CaptureCameraPlace, tMs: Int) {
    if moves.last?.place == place { return }
    if moves.last?.tMs == tMs { moves.removeLast() }
    let move = CaptureCameraMove(tMs: tMs, place: place)
    // Past the limit only where it ends up matters.
    if moves.count >= Self.limit {
      moves[moves.count - 1] = move
    } else {
      moves.append(move)
    }
  }
}

/// A shortcut used during a recording, in the movie's time.
struct CaptureKeyPress: Codable, Equatable {
  var tMs: Int
  /// As a Mac writes them: "⌃", "⌥", "⇧", "⌘", then the key.
  var keys: [String]

  enum CodingKeys: String, CodingKey {
    case tMs = "t_ms"
    case keys
  }
}

struct CaptureModifiers: OptionSet, Equatable {
  let rawValue: Int
  static let control = CaptureModifiers(rawValue: 1)
  static let option = CaptureModifiers(rawValue: 2)
  static let shift = CaptureModifiers(rawValue: 4)
  static let command = CaptureModifiers(rawValue: 8)

  var symbols: [String] {
    let all: [(CaptureModifiers, String)] = [
      (.control, "⌃"), (.option, "⌥"), (.shift, "⇧"), (.command, "⌘"),
    ]
    return all.filter { contains($0.0) }.map { $0.1 }
  }
}

enum CaptureShortcutKeys {
  /// Keys that type nothing: kept alone too.
  static let moving: [UInt16: String] = [
    123: "←", 124: "→", 125: "↓", 126: "↑", 115: "↖", 119: "↘", 116: "⇞", 121: "⇟",
    53: "esc", 122: "F1", 120: "F2", 99: "F3", 118: "F4", 96: "F5", 97: "F6", 98: "F7", 100: "F8",
    101: "F9", 109: "F10", 103: "F11", 111: "F12", 105: "F13", 107: "F14", 113: "F15",
    106: "F16", 64: "F17", 79: "F18", 80: "F19", 90: "F20",
  ]
  /// Keys whose character says little, kept only in a shortcut.
  static let named: [UInt16: String] = [
    36: "↩", 76: "↩", 48: "⇥", 49: "␣", 51: "⌫", 117: "⌦",
  ]

  /// What to keep of a key going down; nil for anything that could be
  /// typing. A key counts with Command or Control held. Option and Shift
  /// alone still type (é, @, a password's capitals), so with only those,
  /// and with nothing held, it must be a key that writes no character.
  /// `characters` is what the key writes without Option and Control.
  static func kept(
    keyCode: UInt16, modifiers: CaptureModifiers, characters: String?, repeated: Bool, secure: Bool
  ) -> [String]? {
    guard !secure, !repeated else { return nil }
    if let name = moving[keyCode] { return modifiers.symbols + [name] }
    guard modifiers.contains(.command) || modifiers.contains(.control) else { return nil }
    if let name = named[keyCode] { return modifiers.symbols + [name] }
    guard let character = characters?.uppercased(), character.count == 1,
      character.unicodeScalars.allSatisfy({ $0.value > 32 && $0.value != 127 }),
      // The function keys AppKit names in Unicode's private area.
      character.unicodeScalars.allSatisfy({ !(0xE000...0xF8FF).contains($0.value) })
    else { return nil }
    return modifiers.symbols + [character]
  }
}

/// The volumes of an export, 0 to 1.
struct CaptureVolumes: Codable, Equatable {
  /// A recording with one track.
  var sound: Double?
  var microphone: Double?
  var system: Double?

  static func gain(_ volume: Double?) -> Float {
    guard let volume, volume.isFinite else { return 1 }
    return Float(min(max(volume, 0), 1))
  }
}

/// The files a recording's parts are in; the movie itself has them joined.
struct CaptureParts: Codable, Equatable {
  /// The picture without the camera.
  var screen: String?
  var camera: String?
  var microphone: String?
  var system: String?

  var isEmpty: Bool { screen == nil && camera == nil && microphone == nil && system == nil }
}

/// A click's ring and a shortcut's caption, over time and on the picture.
enum CaptureMarks {
  static let clickMs: Double = 500
  /// The ring's radius as it opens, as shares of the picture's shorter
  /// side, and its line.
  static let ringRadius: (from: Double, to: Double) = (0.012, 0.034)
  static let clickLine = 0.005
  static let clickAlpha = 0.9
  /// How dark the ring's edge is beside it.
  static let clickEdge = 0.4
  static let keysMs: Double = 1400
  static let keysFadeMs: Double = 250
  /// The caption's letters, padding, corners and gap below, as shares of
  /// the picture's shorter side.
  static let keysSize = 0.045
  static let keysPadding = 0.45
  static let keysRadius = 0.4
  static let keysBelow = 0.06
  /// How dark the caption's background is.
  static let keysAlpha = 0.72

  /// The clicks that show at `ms` and how far through each is, 0 to 1.
  static func clicks(_ clicks: [CaptureClick], at ms: Double) -> [(
    click: CaptureClick, progress: Double
  )] {
    clicks.compactMap { click in
      let age = ms - Double(click.tMs)
      guard age >= 0, age < clickMs else { return nil }
      return (click, age / clickMs)
    }
  }

  static func clickRadius(_ progress: Double) -> Double {
    ringRadius.from + (ringRadius.to - ringRadius.from) * CaptureEdit.ease(progress)
  }

  /// The last shortcut before `ms` while it shows, and its opacity.
  static func keys(_ presses: [CaptureKeyPress], at ms: Double) -> (keys: [String], alpha: Double)?
  {
    guard let last = presses.last(where: { Double($0.tMs) <= ms }) else { return nil }
    let left = Double(last.tMs) + keysMs - ms
    guard left > 0 else { return nil }
    return (last.keys, min(left / keysFadeMs, 1))
  }

  /// Where the camera is at `ms`: where the edit put it, else as recorded.
  static func camera(
    _ moves: [CaptureCameraMove], fixed: CaptureCameraPlace?, at ms: Double
  ) -> CaptureCameraPlace? {
    if let fixed { return fixed }
    return (moves.last(where: { Double($0.tMs) <= ms }) ?? moves.first)?.place
  }
}
