// What the pointer does while ink is off, for the agent that reads the
// annotation: clicks, the way it moved, and Control held alone to show
// something without drawing or taking the pointer from the app. The hold's
// grace, a shortcut cancelling it and naming what was clicked only from
// other apps' windows follow Clipy (Apache-2.0, © 2026 Clipy),
// `desktop/src-tauri/src/cursor_track.rs`. Plain state here, driven with
// the caller's clock.

import CoreGraphics
import Foundation

/// What `start` lets the pointer tell; all of it when absent.
struct AnnotatePointerOptions: Codable, Equatable {
  /// Clicks, where the pointer rested and the names of what was clicked.
  var clicks = true
  /// Control held points.
  var pointing = true

  static let none = AnnotatePointerOptions(clicks: false, pointing: false)
}

struct AnnotatePointerClick: Codable, Equatable {
  var tMs: Int
  var x: Double
  var y: Double
  var secondary: Bool
  var label: String?
  var role: String?

  enum CodingKeys: String, CodingKey {
    case tMs = "t_ms"
    case x
    case y
    case secondary
    case label
    case role
  }
}

struct AnnotatePointerHold: Codable, Equatable {
  var points: [AnnotatePoint]
  var label: String?
  var role: String?
}

/// What crosses to the host: points from the recorded region's corner.
struct AnnotatePointerTrack: Codable, Equatable {
  /// Taken as the pointer moves; -1, -1 when it left the region.
  var samples: [AnnotatePoint] = []
  var clicks: [AnnotatePointerClick] = []
  var holds: [AnnotatePointerHold] = []
}

/// What accessibility calls something.
struct AnnotatePointerName: Equatable {
  var label: String?
  var role: String?
}

struct AnnotatePointerRecorder {
  /// The pointer's way is kept this often at most.
  static let sampleEvery = 100
  /// Control shorter than this is a shortcut starting, and shows nothing.
  static let graceMs = 120
  /// How long the trail stays behind the pointer.
  static let trailMs = 700
  static let maxSamples = 20_000
  static let maxClicks = 2_000

  /// The key a click's or hold's name comes back under.
  enum Key: Hashable {
    case click(Int)
    case hold(Int)
  }

  /// Control as the last tick saw it.
  private enum Control: Equatable {
    case up
    case held(since: Int, keys: UInt32)
    /// Another key or modifier made it a shortcut; until it is let go.
    case shortcut
  }

  let options: AnnotatePointerOptions
  private(set) var track = AnnotatePointerTrack()
  private(set) var live: [AnnotatePoint] = []
  private var control = Control.up

  init(options: AnnotatePointerOptions) {
    self.options = options
  }

  /// `point` in the region, nil off it.
  mutating func moved(to point: CGPoint?, tMs: Int) {
    guard options.clicks, track.samples.count < Self.maxSamples else { return }
    let next = AnnotatePoint(
      x: point.map { Double($0.x) } ?? -1, y: point.map { Double($0.y) } ?? -1, tMs: tMs)
    if let last = track.samples.last {
      let still = last.x == next.x && last.y == next.y
      guard !still, tMs - last.tMs >= Self.sampleEvery else { return }
    }
    track.samples.append(next)
  }

  /// Nil when it isn't kept.
  mutating func clicked(at point: CGPoint?, tMs: Int, secondary: Bool) -> Key? {
    guard options.clicks, let point, track.clicks.count < Self.maxClicks else { return nil }
    track.clicks.append(
      AnnotatePointerClick(
        tMs: tMs, x: Double(point.x), y: Double(point.y), secondary: secondary))
    return .click(track.clicks.count - 1)
  }

  /// `alone`: Control and no other modifier. `keys` counts the keys pressed
  /// since the system started. Returns a hold that just ended, to be named.
  mutating func tick(at point: CGPoint?, control down: Bool, alone: Bool, keys: UInt32, tMs: Int)
    -> Key?
  {
    guard options.pointing else { return nil }
    guard down else {
      let ended = end()
      control = .up
      return ended
    }
    switch control {
    case .shortcut:
      return nil
    case .up:
      control = alone ? .held(since: tMs, keys: keys) : .shortcut
      live = []
    case .held(let since, let before):
      guard alone, keys == before else {
        control = .shortcut
        live = []
        return nil
      }
      guard tMs - since >= Self.graceMs, let point else { return nil }
      let next = AnnotatePoint(x: Double(point.x), y: Double(point.y), tMs: tMs)
      // Still: the last point's time says how long it was shown.
      if live.count > 1, let last = live.last, last.x == next.x, last.y == next.y {
        live[live.count - 1].tMs = tMs
      } else {
        live.append(next)
      }
    }
    return nil
  }

  /// Ends what is under way: ink came on, or the recording stopped.
  @discardableResult
  mutating func end() -> Key? {
    defer {
      live = []
      if control != .up { control = .shortcut }
    }
    guard live.count > 1 else { return nil }
    track.holds.append(AnnotatePointerHold(points: live))
    return .hold(track.holds.count - 1)
  }

  /// The trail behind the pointer, newest last, and its opacities.
  func trail(nowMs: Int) -> [(point: CGPoint, alpha: Double)] {
    live.compactMap { point in
      let left = 1 - Double(nowMs - point.tMs) / Double(Self.trailMs)
      guard left > 0 else { return nil }
      return (CGPoint(x: point.x, y: point.y), min(left, 1))
    }
  }

  func named(_ names: [Key: AnnotatePointerName]) -> AnnotatePointerTrack {
    var track = track
    for (key, name) in names {
      switch key {
      case .click(let index) where track.clicks.indices.contains(index):
        track.clicks[index].label = name.label
        track.clicks[index].role = name.role
      case .hold(let index) where track.holds.indices.contains(index):
        track.holds[index].label = name.label
        track.holds[index].role = name.role
      default: break
      }
    }
    return track
  }
}

/// Whose window a click went to.
enum AnnotatePointerTarget {
  /// The app whose window is frontmost under `point`; nil for this app's
  /// own. Its overlays, which let the pointer through, are looked through.
  /// Asking accessibility about our own window off the main thread would run
  /// AppKit there and corrupt memory, so it is never asked.
  static func pid(at point: CGPoint, in windows: [AnnotateWindowInfo], own: Int32) -> Int32? {
    let hit = windows.first { window in
      window.alpha > 0 && window.bounds.contains(point)
        && !(window.pid == own && window.layer >= AnnotateScrollTarget.topLayer)
    }
    guard let hit, hit.pid != own else { return nil }
    return hit.pid
  }

  /// A role in plain words, and whether its title names a control; nil for
  /// a role that says nothing. What a control holds is never read.
  static func role(_ role: String, subrole: String?) -> String? {
    if subrole == "AXTabButton" { return "tab" }
    switch role {
    case "AXButton": return "button"
    case "AXLink": return "link"
    case "AXCheckBox": return "checkbox"
    case "AXRadioButton": return "radio button"
    case "AXMenuItem", "AXMenuBarItem": return "menu item"
    case "AXPopUpButton", "AXMenuButton": return "menu button"
    case "AXTextField", "AXTextArea", "AXComboBox", "AXSearchField": return "text field"
    case "AXSlider": return "slider"
    case "AXDisclosureTriangle": return "disclosure triangle"
    default: return nil
    }
  }
}
