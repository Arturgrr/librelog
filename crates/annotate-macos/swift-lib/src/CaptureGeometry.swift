// Capture's arithmetic as pure functions: the selector's rectangles and
// badge, a frozen display's crop, the recording's and the thumbnail's
// pixel sizes, the outline around a region, the cards' stack and the GIF's
// frames. The selector's rectangles and badge follow Hex (MIT, © 2026
// Christopher Langton), `src/rune_ui/capture_capsule/picker.rs`
// (`drag_rect`, `area_rect`, `clip_rect`, `place_badge`); the cards' sizes
// and stack its `src/rune_ui/screenshot_thumbnail.rs` (`card_size`,
// `slots`).

import CoreGraphics
import Foundation

enum CaptureLook {
  /// The dim outside the target.
  static let dim: CGFloat = 0.32
  /// A window's tint, its outline and corner.
  static let windowTint: CGFloat = 0.13
  static let windowRing: CGFloat = 2
  static let windowRadius: CGFloat = 10
  /// The area's white ring, and the dark hairline just outside it so the
  /// area reads over white as well as dark.
  static let areaRing: CGFloat = 1
  static let areaEdge: CGFloat = 0.5
  static let badgeHeight: CGFloat = 22
  static let badgePadding: CGFloat = 8
  /// Clear of the crosshair's arms.
  static let pointerGap: CGFloat = 14
  static let badgeMargin: CGFloat = 8
  static let badgeMaxWidth: CGFloat = 480
  /// The recording's outline, just outside the region.
  static let outline: CGFloat = 2
}

enum CaptureGeometry {
  /// The smallest area the selector takes, points a side; a smaller drag is
  /// a click.
  static let minAreaSide: CGFloat = 36
  /// H.264's largest frame (level 5.2): at most 4096 pixels a side and
  /// 4096 × 2304 pixels in all, so a 16:9 5K display records at 4096 × 2304
  /// and a 16:10 one a little smaller.
  static let videoLongEdge = 4096
  static let videoMaxArea = 4096 * 2304

  static func clamp(_ point: CGPoint, _ size: CGSize) -> CGPoint {
    CGPoint(x: min(max(point.x, 0), size.width), y: min(max(point.y, 0), size.height))
  }

  /// The rectangle between a drag's ends, kept on the display.
  static func dragRect(_ a: CGPoint, _ b: CGPoint, size: CGSize) -> CGRect {
    let (a, b) = (clamp(a, size), clamp(b, size))
    return CGRect(
      x: min(a.x, b.x), y: min(a.y, b.y), width: abs(a.x - b.x), height: abs(a.y - b.y))
  }

  /// A dragged area, if it is big enough to take.
  static func areaRect(_ a: CGPoint, _ b: CGPoint, size: CGSize) -> CGRect? {
    let rect = dragRect(a, b, size: size)
    guard rect.width >= minAreaSide, rect.height >= minAreaSide else { return nil }
    return rect
  }

  /// `rect` cut to a display of `size` (top-left points); empty when off it.
  static func clip(_ rect: CGRect, size: CGSize) -> CGRect {
    let x0 = min(max(rect.minX, 0), size.width)
    let y0 = min(max(rect.minY, 0), size.height)
    let x1 = min(max(rect.maxX, 0), size.width)
    let y1 = min(max(rect.maxY, 0), size.height)
    return CGRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0)
  }

  /// How near a corner or an edge the pointer takes it.
  static let gripReach: CGFloat = 9

  /// What a press at `point` does to `area`: its handles first, then its
  /// inside.
  static func grip(_ point: CGPoint, area: CGRect) -> CaptureGrip {
    let near = area.insetBy(dx: -gripReach, dy: -gripReach)
    guard near.contains(point) else { return .draw }
    // On a small area the handles leave its middle third to moving it.
    let (rx, ry) = (min(gripReach, area.width / 3), min(gripReach, area.height / 3))
    let x = point.x <= area.minX + rx ? -1 : point.x >= area.maxX - rx ? 1 : 0
    let y = point.y <= area.minY + ry ? -1 : point.y >= area.maxY - ry ? 1 : 0
    return x == 0 && y == 0 ? .move : .resize(CaptureHandle(x: x, y: y))
  }

  /// `rect` moved, stopping at the display's edges.
  static func moved(_ rect: CGRect, by: CGSize, size: CGSize) -> CGRect {
    let x = min(max(rect.minX + by.width, 0), max(size.width - rect.width, 0))
    let y = min(max(rect.minY + by.height, 0), max(size.height - rect.height, 0))
    return CGRect(x: x, y: y, width: rect.width, height: rect.height)
  }

  /// `rect` with the edges `handle` holds moved, at least `minAreaSide` a
  /// side and on the display. With a ratio, the side the handle does not
  /// move follows: from the opposite corner, or evenly around an edge's
  /// middle.
  static func resized(
    _ rect: CGRect, handle: CaptureHandle, by: CGSize, ratio: CGFloat?, size: CGSize
  ) -> CGRect {
    let low = minAreaSide
    var (x0, y0, x1, y1) = (rect.minX, rect.minY, rect.maxX, rect.maxY)
    if handle.x < 0 { x0 = min(max(x0 + by.width, 0), x1 - low) }
    if handle.x > 0 { x1 = max(min(x1 + by.width, size.width), x0 + low) }
    if handle.y < 0 { y0 = min(max(y0 + by.height, 0), y1 - low) }
    if handle.y > 0 { y1 = max(min(y1 + by.height, size.height), y0 + low) }
    guard let ratio, ratio > 0 else {
      return CGRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0)
    }
    // The room there is on each side of the point that stays put.
    let ax = handle.x < 0 ? rect.maxX : handle.x > 0 ? rect.minX : rect.midX
    let ay = handle.y < 0 ? rect.maxY : handle.y > 0 ? rect.minY : rect.midY
    let roomX =
      handle.x < 0 ? ax : handle.x > 0 ? size.width - ax : 2 * min(ax, size.width - ax)
    let roomY =
      handle.y < 0 ? ay : handle.y > 0 ? size.height - ay : 2 * min(ay, size.height - ay)
    var width = handle.x == 0 ? (y1 - y0) * ratio : x1 - x0
    if handle.x != 0 && handle.y != 0 { width = max(width, (y1 - y0) * ratio) }
    width = max(width, low, low * ratio)
    width = min(width, roomX, roomY * ratio)
    let height = width / ratio
    let x = handle.x < 0 ? ax - width : handle.x > 0 ? ax : ax - width / 2
    let y = handle.y < 0 ? ay - height : handle.y > 0 ? ay : ay - height / 2
    return CGRect(x: x, y: y, width: width, height: height)
  }

  /// `rect` given a ratio around its middle: as wide as it is, or smaller
  /// where the display ends.
  static func shaped(_ rect: CGRect, ratio: CGFloat, size: CGSize) -> CGRect {
    guard ratio > 0 else { return rect }
    let width = min(
      max(rect.width, minAreaSide, minAreaSide * ratio), size.width,
      size.height * ratio)
    let height = width / ratio
    let shaped = CGRect(
      x: rect.midX - width / 2, y: rect.midY - height / 2, width: width, height: height)
    return moved(shaped, by: .zero, size: size)
  }

  /// `rect` with a typed width or height, from its top-left corner; moved
  /// back when that would leave the display.
  static func sized(
    _ rect: CGRect, width: CGFloat?, height: CGFloat?, ratio: CGFloat?, size: CGSize
  ) -> CGRect {
    var (w, h) = (width ?? rect.width, height ?? rect.height)
    guard w.isFinite, h.isFinite else { return rect }
    if let ratio, ratio > 0 {
      if width != nil { h = w / ratio } else { w = h * ratio }
      let fit = min(1, size.width / w, size.height / h)
      let grow = max(1, minAreaSide / min(w, h))
      (w, h) = (w * min(fit, 1) * (fit < 1 ? 1 : grow), h * min(fit, 1) * (fit < 1 ? 1 : grow))
    } else {
      w = min(max(w, minAreaSide), size.width)
      h = min(max(h, minAreaSide), size.height)
    }
    return moved(
      CGRect(x: rect.minX, y: rect.minY, width: w, height: h), by: .zero, size: size)
  }

  /// Where a drag from `a` to `b` ends when its rectangle keeps `ratio`:
  /// the side dragged further leads.
  static func ratioPoint(_ a: CGPoint, _ b: CGPoint, ratio: CGFloat) -> CGPoint {
    guard ratio > 0 else { return b }
    let (dx, dy) = (b.x - a.x, b.y - a.y)
    let width = max(abs(dx), abs(dy) * ratio)
    return CGPoint(
      x: a.x + (dx < 0 ? -width : width), y: a.y + (dy < 0 ? -width : width) / ratio)
  }

  /// `region` on whole, even pixels, so a movie of it is never stretched by
  /// part of a pixel, which blurs text. Points in, points out.
  static func evenRegion(_ region: CGRect, scale: CGFloat, size: CGSize) -> CGRect {
    guard scale > 0 else { return region }
    func side(_ start: CGFloat, _ length: CGFloat, _ limit: CGFloat) -> (CGFloat, CGFloat) {
      let first = max((start * scale).rounded(), 0)
      let most = (limit * scale).rounded(.down)
      var pixels = max((length * scale).rounded(), 2)
      pixels -= pixels.truncatingRemainder(dividingBy: 2)
      if first + pixels > most { pixels = max(pixels - 2, 2) }
      return (first / scale, pixels / scale)
    }
    let (x, width) = side(region.minX, region.width, size.width)
    let (y, height) = side(region.minY, region.height, size.height)
    return CGRect(x: x, y: y, width: width, height: height)
  }

  /// "W × H" in points.
  static func sizeLabel(_ size: CGSize) -> String {
    "\(Int(size.width.rounded())) × \(Int(size.height.rounded()))"
  }

  /// "App — Title", the app alone when the title adds nothing, else the
  /// window's size.
  static func windowLabel(app: String?, title: String?, size: CGSize) -> String {
    if let app, !app.isEmpty {
      if let title, !title.isEmpty, title != app { return "\(app) — \(title)" }
      return app
    }
    if let title, !title.isEmpty { return title }
    return sizeLabel(size)
  }

  /// Where a badge of `badge` size sits by `target` on a display of `size`.
  /// With a pointer (an area being dragged) it sits beside the pointer on
  /// the outside of the area, flipping at the display's edges; without
  /// one, centred on the target. Always on the display.
  static func placeBadge(
    target: CGRect, badge: CGSize, display size: CGSize, pointer: CGPoint?
  ) -> CGPoint {
    let (bw, bh) = (badge.width, badge.height)
    let margin = CaptureLook.badgeMargin
    let x: CGFloat
    let y: CGFloat
    if let pointer {
      let px = min(max(pointer.x, target.minX), target.maxX)
      let py = min(max(pointer.y, target.minY), target.maxY)
      let gap = CaptureLook.pointerGap
      let (afterX, beforeX) = (px + gap, px - gap - bw)
      let (afterY, beforeY) = (py + gap, py - gap - bh)
      let fitsX = { (left: CGFloat) in left >= margin && left + bw <= size.width - margin }
      let fitsY = { (top: CGFloat) in top >= margin && top + bh <= size.height - margin }
      let (firstX, secondX) = px >= target.midX ? (afterX, beforeX) : (beforeX, afterX)
      let (firstY, secondY) = py >= target.midY ? (afterY, beforeY) : (beforeY, afterY)
      x = fitsX(firstX) ? firstX : secondX
      y = fitsY(firstY) ? firstY : secondY
    } else {
      x = target.minX + (target.width - bw) / 2
      y = target.minY + (target.height - bh) / 2
    }
    let maxX = max(size.width - margin - bw, margin)
    let maxY = max(size.height - margin - bh, margin)
    return CGPoint(x: min(max(x, margin), maxX), y: min(max(y, margin), maxY))
  }

  /// The pixels of a frozen display image under `region` (display points
  /// from its top-left corner): rounded outward to whole pixels, cut to the
  /// image. Nil when nothing is left.
  static func cropRect(
    _ region: CGRect, display size: CGSize, imageWidth: Int, imageHeight: Int
  ) -> CGRect? {
    guard size.width > 0, size.height > 0, imageWidth > 0, imageHeight > 0 else { return nil }
    let (width, height) = (CGFloat(imageWidth), CGFloat(imageHeight))
    let (sx, sy) = (width / size.width, height / size.height)
    // Float noise must not grow the crop by a whole pixel.
    let noise: CGFloat = 1e-6
    let x0 = min(max((region.minX * sx + noise).rounded(.down), 0), width)
    let y0 = min(max((region.minY * sy + noise).rounded(.down), 0), height)
    let x1 = min(max((region.maxX * sx - noise).rounded(.up), 0), width)
    let y1 = min(max((region.maxY * sy - noise).rounded(.up), 0), height)
    guard x1 > x0, y1 > y0 else { return nil }
    return CGRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0)
  }

  /// The movie's size for a region: its points × `scale`, never above the
  /// display's own pixels, `longEdge` a side nor `maxArea` in all, the
  /// aspect kept and both sides even. Nil for an empty region.
  static func recordingSize(
    _ region: CGSize, scale: CGFloat, nativeWidth: Int, nativeHeight: Int,
    longEdge: Int = CaptureGeometry.videoLongEdge, maxArea: Int = CaptureGeometry.videoMaxArea
  ) -> (width: Int, height: Int)? {
    let factor = scale.isFinite && scale > 0 ? Double(scale) : 1
    let width = min(Double(region.width) * factor, Double(max(nativeWidth, 2)))
    let height = min(Double(region.height) * factor, Double(max(nativeHeight, 2)))
    guard width.isFinite, height.isFinite, width > 0, height > 0 else { return nil }
    var fit = min(1, Double(longEdge) / max(width, height))
    var rule = FloatingPointRoundingRule.toNearestOrAwayFromZero
    // The pixel past the area's edge allows for float noise in an exact fit.
    if width * fit * height * fit > Double(maxArea) + 1 {
      fit = (Double(maxArea) / (width * height)).squareRoot()
      // Rounded down, so the area stays within the limit.
      rule = .down
    }
    func even(_ value: Double) -> Int {
      let pixels = (value * fit).rounded(rule)
      guard pixels < Double(Int32.max) else { return 2 }
      return max(Int(pixels) & ~1, 2)
    }
    return (even(width), even(height))
  }

  /// `rect` in `screen`'s top-left points as AppKit's global rectangle.
  static func global(_ rect: CGRect, on screen: AnnotateScreen) -> CGRect {
    CGRect(
      x: screen.frame.minX + rect.minX, y: screen.frame.maxY - rect.maxY, width: rect.width,
      height: rect.height)
  }

  /// The outline panel's frame: the region grown by the ring on every
  /// side, kept on the display (a whole display's ring sits just inside).
  static func outlineFrame(_ region: CGRect, on screen: AnnotateScreen) -> CGRect {
    let ring = CaptureLook.outline
    return global(region, on: screen).insetBy(dx: -ring, dy: -ring).intersection(screen.frame)
  }

  /// A picture's size with its long edge at most `longEdge`; never larger
  /// than it is.
  static func fitted(width: Int, height: Int, longEdge: Int) -> (width: Int, height: Int) {
    let (w, h) = (max(width, 1), max(height, 1))
    let long = max(w, h)
    guard long > longEdge, longEdge > 0 else { return (w, h) }
    let scale = Double(longEdge) / Double(long)
    return (
      max(Int((Double(w) * scale).rounded()), 1), max(Int((Double(h) * scale).rounded()), 1)
    )
  }
}

// MARK: Cards

enum CaptureCardLayout {
  static let maxSize = CGSize(width: 240, height: 168)
  static let minSize = CGSize(width: 48, height: 32)
  /// From the display's edges to the cards', and between cards.
  static let inset: CGFloat = 16
  static let gap: CGFloat = 12
  static let radius: CGFloat = 14
  /// Room around a card for its shadow.
  static let shadow: CGFloat = 12
  static let perDisplay = 4
  static let button: CGFloat = 30
  static let buttonGap: CGFloat = 8
  static let closeButton: CGFloat = 22
  static let closeInset: CGFloat = 6

  /// A card's size: its thumbnail fitted into `maxSize`.
  static func cardSize(width: Int, height: Int) -> CGSize {
    let (w, h) = (CGFloat(max(width, 1)), CGFloat(max(height, 1)))
    let fit = min(maxSize.width / w, maxSize.height / h)
    return CGSize(
      width: max((w * fit).rounded(), minSize.width),
      height: max((h * fit).rounded(), minSize.height))
  }

  /// Each card's rectangle in `area` (AppKit points, y up), oldest first:
  /// the newest in the bottom-right corner, each older one above the one
  /// after it.
  static func slots(_ sizes: [CGSize], in area: CGRect) -> [CGRect] {
    var bottom = area.minY + inset
    var placed: [CGRect] = []
    for size in sizes.reversed() {
      placed.append(
        CGRect(
          x: area.maxX - inset - size.width, y: bottom, width: size.width, height: size.height))
      bottom += size.height + gap
    }
    return placed.reversed()
  }

  /// The hover buttons on a card of `size` (its own points, y up): ✕ in the
  /// top-left corner, the others centred: in one row when they fit, in more
  /// on a narrow card, and beside ✕ on a flat one. What still doesn't fit is
  /// left out, the pin last.
  static func buttons(_ actions: [CaptureCardAction], size: CGSize) -> [(
    CaptureCardAction, CGRect
  )] {
    var placed: [(CaptureCardAction, CGRect)] = []
    let step = button + buttonGap
    let corner = closeInset + closeButton
    // A centred row would reach ✕.
    let flat = size.height < 2 * corner + button
    let columns = Int((size.width - (flat ? 2 * corner : 0) - 8 + buttonGap) / step)
    // Several rows stay below ✕.
    let rows = flat ? 1 : max(Int((size.height - 2 * corner + buttonGap) / step), 1)
    var shown = actions.filter { $0 != .close }
    let room = size.height >= button && columns > 0 ? columns * rows : 0
    while shown.count > room {
      shown.remove(at: shown.lastIndex { $0 != .attach } ?? 0)
    }
    if !shown.isEmpty {
      let lines = stride(from: 0, to: shown.count, by: columns).map {
        Array(shown[$0..<min($0 + columns, shown.count)])
      }
      let tall = CGFloat(lines.count) * step - buttonGap
      var y = ((size.height + tall) / 2 - button).rounded()
      for line in lines {
        var x = ((size.width - CGFloat(line.count) * step + buttonGap) / 2).rounded()
        for action in line {
          placed.append((action, CGRect(x: x, y: y, width: button, height: button)))
          x += step
        }
        y -= step
      }
    }
    if actions.contains(.close) {
      let y = size.height - closeInset - closeButton
      let rect = CGRect(x: closeInset, y: y, width: closeButton, height: closeButton)
      placed.append((CaptureCardAction.close, rect))
    }
    return placed
  }
}

// MARK: GIF

/// Which frames of a movie make its GIF, and how long each shows.
struct CaptureGifPlan: Equatable {
  /// GIF delays count in hundredths of a second; 2 is the shortest every
  /// viewer honours.
  static let minDelay = 0.02
  private static let minHundredths = 2.0
  static let maxFps = 50.0
  /// ImageIO keeps every frame until the file is finished: the frames'
  /// pixels together stay under this, but there are always at least
  /// `minFrames`.
  static let maxPixels = 150_000_000
  static let minFrames = 10

  var fps: Double
  /// Seconds into the movie, one per frame.
  var times: [Double]
  /// Seconds each frame shows, summing to the movie's length (to the
  /// hundredth), each at least `minDelay`.
  var delays: [Double]
  var width: Int
  var height: Int

  var frames: Int { times.count }

  /// Frames at `fps`, lowered so there are at most `maxFrames` (and at
  /// most `maxPixels` of them in all); the width at most `maxWidth`, never
  /// scaled up. Nil for a movie with no length or no picture.
  static func make(
    duration: Double, fps requested: Double, maxFrames: Int, width: Int, height: Int,
    maxWidth: Int
  ) -> CaptureGifPlan? {
    guard duration.isFinite, duration > 0, width > 0, height > 0 else { return nil }
    let size: (width: Int, height: Int)
    if width <= maxWidth || maxWidth <= 0 {
      size = (width, height)
    } else {
      let scaled = (Double(height) * Double(maxWidth) / Double(width)).rounded()
      size = (maxWidth, max(Int(scaled), 1))
    }
    let wanted = requested.isFinite && requested > 0 ? min(requested, maxFps) : 15
    let budget = max(maxPixels / max(size.width * size.height, 1), minFrames)
    let limit = min(max(maxFrames, 1), budget)
    let needed = max(Int((duration * wanted - 1e-9).rounded(.up)), 1)
    let (fps, count) = needed <= limit ? (wanted, needed) : (Double(limit) / duration, limit)
    let times = (0..<count).map { Double($0) / fps }
    // Delays from the times rounded to hundredths, so rounding never adds
    // up to drift.
    let ends = times.map { ($0 * 100).rounded() } + [(duration * 100).rounded()]
    let delays = (0..<count).map { index in
      max(ends[index + 1] - ends[index], minHundredths) / 100
    }
    return CaptureGifPlan(
      fps: fps, times: times, delays: delays, width: size.width, height: size.height)
  }
}
