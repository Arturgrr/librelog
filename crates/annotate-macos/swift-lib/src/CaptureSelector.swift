// The selector as plain state: area or window mode, Space toggling them, a
// drag making an area, a click picking the front-most window under it,
// Return or a click without a drag taking the whole display in a
// recording's selector, Escape cancelling. What it shows on each display
// follows Hex (MIT, © 2026 Christopher Langton),
// `src/rune_ui/capture_capsule/picker.rs` (`window_at`, `Scene::at`).
// Points are each display's own, from its top-left corner; windows and
// displays come in Core Graphics' global top-left points.

import CoreGraphics
import Foundation

enum CaptureSelectMode: Equatable {
  case area
  case window
  /// A click takes the display under the pointer.
  case display
}

/// A width to a height, for an area kept in shape.
struct CaptureRatio: Codable, Equatable {
  var width: Int
  var height: Int

  static let all = [
    CaptureRatio(width: 16, height: 9), CaptureRatio(width: 16, height: 10),
    CaptureRatio(width: 4, height: 3), CaptureRatio(width: 3, height: 2),
    CaptureRatio(width: 1, height: 1), CaptureRatio(width: 4, height: 5),
    CaptureRatio(width: 9, height: 16), CaptureRatio(width: 21, height: 9),
  ]

  var value: CGFloat { CGFloat(width) / CGFloat(max(height, 1)) }
  var label: String { "\(width):\(height)" }
}

/// A corner or an edge of an area that a drag moves.
struct CaptureHandle: Equatable {
  /// -1 for the left edge, 1 for the right one, 0 for neither.
  var x: Int
  /// -1 for the top edge, 1 for the bottom one, 0 for neither.
  var y: Int

  static let all = [
    CaptureHandle(x: -1, y: -1), CaptureHandle(x: 1, y: -1), CaptureHandle(x: -1, y: 1),
    CaptureHandle(x: 1, y: 1), CaptureHandle(x: 0, y: -1), CaptureHandle(x: 0, y: 1),
    CaptureHandle(x: -1, y: 0), CaptureHandle(x: 1, y: 0),
  ]

  func point(on rect: CGRect) -> CGPoint {
    CGPoint(
      x: rect.midX + CGFloat(x) * rect.width / 2, y: rect.midY + CGFloat(y) * rect.height / 2)
  }
}

/// What the pointer would do to a chosen area.
enum CaptureGrip: Equatable {
  case draw
  case move
  case resize(CaptureHandle)
}

/// A window the selector can pick, from the window list.
struct CaptureWindow: Equatable {
  var id: UInt32
  var pid: Int32
  /// Global top-left points.
  var frame: CGRect
  var owner: String?
  var title: String?
}

/// A display as the window list measures it: `CGDisplayBounds`.
struct CaptureDisplay: Equatable {
  var id: UInt32
  var bounds: CGRect
}

enum CaptureSelection: Equatable {
  /// A dragged area, in the display's points.
  case area(display: UInt32, rect: CGRect)
  /// A window, its frame cut to the display.
  case window(display: UInt32, rect: CGRect, window: CaptureWindow)
  /// The whole display.
  case display(UInt32)
  case cancelled
}

/// What one display's selector view draws.
struct CaptureScene: Equatable {
  enum Kind: Equatable {
    /// Dim everywhere, the hint showing.
    case nothing
    case area
    case window
    /// A click takes the whole display.
    case display
  }

  var kind: Kind
  /// The target in the display's points; `.zero` for none.
  var target: CGRect
  /// The badge's text, nil for no badge.
  var badge: String?
  /// The pointer, which an area's badge sits beside.
  var pointer: CGPoint?
  /// The area is chosen: its handles show.
  var adjustable = false

  static let empty = CaptureScene(kind: .nothing, target: .zero, badge: nil, pointer: nil)
}

struct CaptureSelector {
  struct Spot: Equatable {
    var display: UInt32
    var point: CGPoint
  }

  let purpose: CapturePurpose
  let displays: [CaptureDisplay]
  /// Front to back.
  let windows: [CaptureWindow]
  private(set) var mode: CaptureSelectMode
  private(set) var pointer: Spot?
  /// Where the button went down, and where the drag is now (on the same
  /// display's points).
  private(set) var press: Spot?
  private(set) var dragTo: CGPoint?
  /// A drawn area stays up to be moved and resized until it is confirmed;
  /// without it, letting go takes the area.
  let adjusts: Bool
  /// The area being adjusted.
  private(set) var area: (display: UInt32, rect: CGRect)?
  private(set) var ratio: CaptureRatio?
  /// What the press under way does, with the area as it was then.
  private var grip: (kind: CaptureGrip, from: CGRect)?

  init(
    purpose: CapturePurpose, mode: CaptureSelectMode, displays: [CaptureDisplay],
    windows: [CaptureWindow], adjusts: Bool = false
  ) {
    self.adjusts = adjusts
    self.purpose = purpose
    self.mode = mode
    self.displays = displays
    self.windows = windows
  }

  /// Space: area ↔ window; a drag under way is dropped.
  mutating func toggleMode() {
    setMode(mode == .area ? .window : .area)
  }

  mutating func setMode(_ next: CaptureSelectMode) {
    mode = next
    press = nil
    dragTo = nil
    grip = nil
  }

  /// Puts an area up as if it had been drawn, kept on its display.
  mutating func setArea(_ rect: CGRect, on display: UInt32) {
    guard adjusts, let size = displaySize(display) else { return }
    let kept = CaptureGeometry.clip(rect, size: size)
    guard kept.width >= CaptureGeometry.minAreaSide, kept.height >= CaptureGeometry.minAreaSide
    else { return }
    area = (display, kept)
  }

  mutating func clearArea() {
    area = nil
    grip = nil
  }

  /// Keeps areas in `ratio` from now on; the one that is up takes it.
  mutating func setRatio(_ ratio: CaptureRatio?) {
    self.ratio = ratio
    guard let ratio, let area, let size = displaySize(area.display) else { return }
    self.area = (area.display, CaptureGeometry.shaped(area.rect, ratio: ratio.value, size: size))
  }

  /// The typed size, from the area's top-left corner. A locked ratio gives
  /// the other side.
  mutating func setSize(width: CGFloat?, height: CGFloat?) {
    guard let area, let size = displaySize(area.display) else { return }
    self.area = (
      area.display,
      CaptureGeometry.sized(
        area.rect, width: width, height: height, ratio: ratio?.value, size: size)
    )
  }

  /// The arrow keys: the area moves, staying on its display.
  mutating func nudge(dx: CGFloat, dy: CGFloat) {
    guard mode == .area, let area, let size = displaySize(area.display) else { return }
    self.area = (
      area.display, CaptureGeometry.moved(area.rect, by: CGSize(width: dx, height: dy), size: size)
    )
  }

  /// What a press at `point` would do.
  func gripAt(_ point: CGPoint, on display: UInt32) -> CaptureGrip {
    guard adjusts, mode == .area, let area, area.display == display else { return .draw }
    return CaptureGeometry.grip(point, area: area.rect)
  }

  /// The area up, as a selection.
  var chosen: CaptureSelection? {
    guard mode == .area, let area else { return nil }
    return .area(display: area.display, rect: area.rect)
  }

  mutating func moved(_ point: CGPoint, on display: UInt32) {
    pointer = Spot(display: display, point: point)
  }

  mutating func down(_ point: CGPoint, on display: UInt32) {
    pointer = Spot(display: display, point: point)
    press = Spot(display: display, point: point)
    dragTo = nil
    grip = nil
    if adjusts, mode == .area {
      grip = (gripAt(point, on: display), area?.rect ?? .zero)
    }
  }

  /// The drag goes on in the display where it began, even past its edge.
  mutating func dragged(_ point: CGPoint) {
    guard let press else { return }
    dragTo = point
    if let size = displaySize(press.display) {
      pointer = Spot(display: press.display, point: CaptureGeometry.clamp(point, size))
      reshape(press, to: point, size: size)
    }
  }

  /// Moves or resizes the area that is up, if that is what the press took.
  private mutating func reshape(_ press: Spot, to point: CGPoint, size: CGSize) {
    guard let grip else { return }
    let by = CGSize(width: point.x - press.point.x, height: point.y - press.point.y)
    switch grip.kind {
    case .draw:
      break
    case .move:
      area = (press.display, CaptureGeometry.moved(grip.from, by: by, size: size))
    case .resize(let handle):
      area = (
        press.display,
        CaptureGeometry.resized(
          grip.from, handle: handle, by: by, ratio: ratio?.value, size: size)
      )
    }
  }

  /// The button came up at `point` (the pressed display's points): the
  /// selection, or nil to go on selecting.
  mutating func up(_ point: CGPoint) -> CaptureSelection? {
    guard let press, let size = displaySize(press.display) else { return nil }
    let held = grip
    self.press = nil
    dragTo = nil
    grip = nil
    switch mode {
    case .display:
      return .display(press.display)
    case .window:
      let at = CaptureGeometry.clamp(point, size)
      if let picked = hit(at, on: press.display) {
        return .window(display: press.display, rect: picked.rect, window: picked.window)
      }
      return .display(press.display)
    case .area where adjusts:
      // A click off the area drops it; a drag there draws another.
      guard held?.kind == .draw else { return nil }
      area = CaptureGeometry.areaRect(
        press.point, shaped(press.point, point), size: size
      ).map { (press.display, $0) }
      return nil
    case .area:
      if let rect = CaptureGeometry.areaRect(press.point, point, size: size) {
        return .area(display: press.display, rect: rect)
      }
      return purpose == .recording ? .display(press.display) : nil
    }
  }

  /// Return: a recording's selector takes the display under the pointer.
  func returnKey() -> CaptureSelection? {
    if let chosen { return chosen }
    guard purpose == .recording else { return nil }
    guard let display = pointer?.display ?? displays.first?.id else { return nil }
    return .display(display)
  }

  /// The drag's end with the ratio kept.
  private func shaped(_ from: CGPoint, _ to: CGPoint) -> CGPoint {
    guard let ratio else { return to }
    return CaptureGeometry.ratioPoint(from, to, ratio: ratio.value)
  }

  /// The front-most window holding `point` on `display`, with its frame
  /// cut to the display.
  func hit(_ point: CGPoint, on display: UInt32) -> (window: CaptureWindow, rect: CGRect)? {
    guard let bounds = displays.first(where: { $0.id == display })?.bounds else { return nil }
    let global = CGPoint(x: bounds.minX + point.x, y: bounds.minY + point.y)
    guard
      let found = windows.first(where: { candidate in
        global.x >= candidate.frame.minX && global.x <= candidate.frame.maxX
          && global.y >= candidate.frame.minY && global.y <= candidate.frame.maxY
      })
    else {
      return nil
    }
    let local = found.frame.offsetBy(dx: -bounds.minX, dy: -bounds.minY)
    return (found, CaptureGeometry.clip(local, size: bounds.size))
  }

  /// What `display`'s view shows now.
  func scene(on display: UInt32) -> CaptureScene {
    guard let size = displaySize(display) else { return .empty }
    let here = pointer?.display == display ? pointer?.point : nil
    switch mode {
    case .display:
      guard here != nil else { return .empty }
      return CaptureScene(
        kind: .display, target: CGRect(origin: .zero, size: size),
        badge: CaptureGeometry.sizeLabel(size), pointer: here)
    case .area:
      let drawing = press?.display == display && dragTo != nil && (grip?.kind ?? .draw) == .draw
      if !drawing, let area, area.display == display {
        return CaptureScene(
          kind: .area, target: area.rect, badge: nil, pointer: nil, adjustable: true)
      }
      guard let press, press.display == display, let dragTo else {
        return CaptureScene(kind: .nothing, target: .zero, badge: nil, pointer: here)
      }
      let rect = CaptureGeometry.dragRect(press.point, shaped(press.point, dragTo), size: size)
      return CaptureScene(
        kind: .area, target: rect, badge: CaptureGeometry.sizeLabel(rect.size),
        pointer: CaptureGeometry.clamp(dragTo, size))
    case .window:
      guard let here else {
        return CaptureScene(kind: .nothing, target: .zero, badge: nil, pointer: nil)
      }
      guard let hovered = hit(here, on: display) else {
        return CaptureScene(
          kind: .display, target: CGRect(origin: .zero, size: size), badge: nil, pointer: here)
      }
      let label = CaptureGeometry.windowLabel(
        app: hovered.window.owner, title: hovered.window.title, size: hovered.window.frame.size)
      return CaptureScene(kind: .window, target: hovered.rect, badge: label, pointer: here)
    }
  }

  private func displaySize(_ display: UInt32) -> CGSize? {
    displays.first { $0.id == display }?.bounds.size
  }
}
