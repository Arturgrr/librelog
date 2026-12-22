import CoreGraphics
import XCTest

@testable import AnnotateMacOS

/// The area that stays up to be adjusted, and the bar beside it.
final class CaptureAdjustTests: XCTestCase {
  private let display = CGSize(width: 1512, height: 982)

  private func make(_ ratio: CaptureRatio? = nil) -> CaptureSelector {
    var selector = CaptureSelector(
      purpose: .recording, mode: .area,
      displays: [CaptureDisplay(id: 1, bounds: CGRect(origin: .zero, size: display))],
      windows: [], adjusts: true)
    selector.setRatio(ratio)
    return selector
  }

  private func drag(_ selector: inout CaptureSelector, _ from: CGPoint, _ to: CGPoint)
    -> CaptureSelection?
  {
    selector.down(from, on: 1)
    selector.dragged(to)
    return selector.up(to)
  }

  func testADrawnAreaStaysUpUntilItIsConfirmed() {
    var selector = make()
    XCTAssertNil(drag(&selector, CGPoint(x: 100, y: 100), CGPoint(x: 500, y: 400)))
    let rect = CGRect(x: 100, y: 100, width: 400, height: 300)
    XCTAssertEqual(selector.chosen, .area(display: 1, rect: rect))
    XCTAssertTrue(selector.scene(on: 1).adjustable)
    XCTAssertEqual(selector.returnKey(), .area(display: 1, rect: rect))
    // A click off it drops it, and Return takes the display again.
    selector.down(CGPoint(x: 900, y: 900), on: 1)
    XCTAssertNil(selector.up(CGPoint(x: 900, y: 900)))
    XCTAssertNil(selector.chosen)
    XCTAssertEqual(selector.returnKey(), .display(1))
  }

  func testAnAreaMovesAndResizesWithinTheDisplay() {
    var selector = make()
    _ = drag(&selector, CGPoint(x: 100, y: 100), CGPoint(x: 500, y: 400))
    _ = drag(&selector, CGPoint(x: 300, y: 250), CGPoint(x: 0, y: 260))
    XCTAssertEqual(selector.area?.rect, CGRect(x: 0, y: 110, width: 400, height: 300))
    _ = drag(&selector, CGPoint(x: 400, y: 410), CGPoint(x: 450, y: 2000))
    XCTAssertEqual(selector.area?.rect, CGRect(x: 0, y: 110, width: 450, height: 872))
    // An edge past the opposite one stops at the smallest side.
    _ = drag(&selector, CGPoint(x: 450, y: 500), CGPoint(x: -300, y: 500))
    XCTAssertEqual(selector.area?.rect.width, CaptureGeometry.minAreaSide)
    selector.nudge(dx: -10, dy: 1)
    XCTAssertEqual(selector.area?.rect.minX, 0)
  }

  func testALockedRatioHoldsWhileDrawingResizingAndTyping() throws {
    let wide = CaptureRatio(width: 16, height: 9)
    var selector = make(wide)
    _ = drag(&selector, CGPoint(x: 100, y: 100), CGPoint(x: 740, y: 200))
    XCTAssertEqual(selector.area?.rect, CGRect(x: 100, y: 100, width: 640, height: 360))
    for (from, to) in [
      (CGPoint(x: 740, y: 460), CGPoint(x: 1500, y: 970)),
      (CGPoint(x: 100, y: 100), CGPoint(x: 0, y: 0)),
    ] {
      _ = drag(&selector, from, to)
      let rect = try XCTUnwrap(selector.area?.rect)
      XCTAssertEqual(rect.width / rect.height, wide.value, accuracy: 0.001)
      XCTAssertTrue(
        CGRect(origin: .zero, size: display).insetBy(dx: -0.01, dy: -0.01).contains(rect))
    }
    selector.setSize(width: 1280, height: nil)
    XCTAssertEqual(selector.area?.rect.size, CGSize(width: 1280, height: 720))
    selector.setSize(width: 9000, height: nil)
    XCTAssertEqual(selector.area?.rect.size, CGSize(width: 1512, height: 850.5))
    selector.setRatio(CaptureRatio(width: 1, height: 1))
    let square = try XCTUnwrap(selector.area?.rect)
    XCTAssertEqual(square.width, square.height, accuracy: 0.001)
  }

  func testDisplayModeTakesTheDisplayClicked() {
    var selector = make()
    selector.setMode(.display)
    selector.down(CGPoint(x: 5, y: 5), on: 1)
    XCTAssertEqual(selector.up(CGPoint(x: 5, y: 5)), .display(1))
  }

  func testARecordedRegionIsWholeEvenPixels() {
    let region = CaptureGeometry.evenRegion(
      CGRect(x: 10.3, y: 20.6, width: 333.5, height: 200.7), scale: 2, size: display)
    for value in [region.width * 2, region.height * 2] {
      XCTAssertEqual(value.truncatingRemainder(dividingBy: 2), 0)
    }
    XCTAssertEqual(region.minX * 2, (region.minX * 2).rounded())
    let whole = CaptureGeometry.evenRegion(
      CGRect(origin: .zero, size: display), scale: 2, size: display)
    XCTAssertEqual(whole.size, display)
  }

  func testTheBarSitsUnderTheAreaAboveItOrInside() {
    let work = CGRect(x: 0, y: 30, width: 1512, height: 900)
    let bar = CGSize(width: 700, height: 56)
    let under = CaptureBarLayout.origin(
      bar: bar, area: CGRect(x: 400, y: 100, width: 600, height: 400), work: work)
    XCTAssertEqual(under, CGPoint(x: 350, y: 516))
    let above = CaptureBarLayout.origin(
      bar: bar, area: CGRect(x: 0, y: 400, width: 300, height: 520), work: work)
    XCTAssertEqual(above, CGPoint(x: 12, y: 328))
    let inside = CaptureBarLayout.origin(
      bar: bar, area: CGRect(x: 0, y: 0, width: 1512, height: 982), work: work)
    XCTAssertEqual(inside.y, 862)
  }
}
