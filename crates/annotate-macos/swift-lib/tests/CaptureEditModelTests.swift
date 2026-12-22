import CoreGraphics
import XCTest

@testable import AnnotateMacOS

/// The same cases as `apps/desktop/src/capture/video/layout.test.ts`.
final class CaptureEditModelTests: XCTestCase {
  func testThePictureIsCentredInsideItsPadding() {
    let frame = CaptureEdit.frame(
      video: CGSize(width: 1600, height: 1000), output: CGSize(width: 1920, height: 1080),
      padding: 0.1)
    XCTAssertEqual(frame.height, 864, accuracy: 0.001)
    XCTAssertEqual(frame.width, 1382.4, accuracy: 0.001)
    XCTAssertEqual(frame.minX, 268.8, accuracy: 0.001)
    XCTAssertEqual(frame.minY, 108, accuracy: 0.001)
  }

  func testAZoomClosesInHoldsAndOpensAgainWithoutLeavingThePicture() {
    let zooms = [CaptureZoom(startMs: 1000, endMs: 4000, scale: 2, x: 0.9, y: 0.5)]
    XCTAssertEqual(CaptureEdit.viewport(zooms, at: 500).width, 1)
    let held = CaptureEdit.viewport(zooms, at: 2500)
    XCTAssertEqual(held.width, 0.5, accuracy: 0.0001)
    XCTAssertEqual(held.minX, 0.5, accuracy: 0.0001)
    XCTAssertEqual(held.minY, 0.25, accuracy: 0.0001)
    XCTAssertEqual(CaptureEdit.viewport(zooms, at: 1300).width, 1 / 1.5, accuracy: 0.0001)
    XCTAssertEqual(
      CaptureEdit.viewport(zooms, at: 1300).width, CaptureEdit.viewport(zooms, at: 3700).width,
      accuracy: 0.0001)
  }

  func testTheEditedMoviesTimeFindsTheOriginals() {
    let clips = [CaptureClip(startMs: 1000, endMs: 2000), CaptureClip(startMs: 5000, endMs: 6000)]
    XCTAssertEqual(CaptureEdit.source(clips, at: 500), 1500)
    XCTAssertEqual(CaptureEdit.source(clips, at: 1000), 5000)
    XCTAssertEqual(CaptureEdit.source(clips, at: 9000), 6000)
    XCTAssertEqual(
      CaptureEdit.kept(clips + [CaptureClip(startMs: 7000, endMs: 9000)], duration: 5500),
      [CaptureClip(startMs: 1000, endMs: 2000), CaptureClip(startMs: 5000, endMs: 5500)])
  }
}
