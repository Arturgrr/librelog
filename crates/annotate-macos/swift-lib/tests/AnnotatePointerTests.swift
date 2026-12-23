import CoreGraphics
import Foundation
import XCTest

@testable import AnnotateMacOS

final class AnnotatePointerTests: XCTestCase {
  private let spot = CGPoint(x: 100, y: 50)

  /// Control held alone from `from` to `to`, a tick every 20 ms.
  private func hold(
    _ recorder: inout AnnotatePointerRecorder, from: Int, to: Int, keys: UInt32 = 7
  ) {
    for t in stride(from: from, through: to, by: 20) {
      let point = CGPoint(x: 100 + Double(t - from) / 10, y: 50)
      XCTAssertNil(recorder.tick(at: point, control: true, alone: true, keys: keys, tMs: t))
    }
  }

  func testControlHeldAlonePointsOnceTheGraceIsOver() {
    var recorder = AnnotatePointerRecorder(options: AnnotatePointerOptions())
    hold(&recorder, from: 1000, to: 1100)
    XCTAssertTrue(recorder.live.isEmpty)
    hold(&recorder, from: 1100, to: 2000)
    XCTAssertFalse(recorder.live.isEmpty)
    XCTAssertFalse(recorder.trail(nowMs: 2000).isEmpty)
    XCTAssertTrue(recorder.trail(nowMs: 9000).isEmpty)
    let ended = recorder.tick(at: spot, control: false, alone: false, keys: 7, tMs: 2020)
    XCTAssertEqual(ended, .hold(0))
    XCTAssertEqual(recorder.track.holds.count, 1)
    XCTAssertEqual(recorder.track.holds[0].points.last?.tMs, 2000)
    XCTAssertTrue(recorder.live.isEmpty)
  }

  func testAShortcutWithControlPointsAtNothing() {
    var recorder = AnnotatePointerRecorder(options: AnnotatePointerOptions())
    hold(&recorder, from: 0, to: 500)
    // Control-C: a key was pressed.
    XCTAssertNil(recorder.tick(at: spot, control: true, alone: true, keys: 8, tMs: 520))
    XCTAssertTrue(recorder.live.isEmpty)
    hold(&recorder, from: 540, to: 1500, keys: 8)
    XCTAssertTrue(recorder.live.isEmpty)
    XCTAssertNil(recorder.tick(at: spot, control: false, alone: false, keys: 8, tMs: 1520))
    // Another modifier with it.
    XCTAssertNil(recorder.tick(at: spot, control: true, alone: false, keys: 8, tMs: 1600))
    hold(&recorder, from: 1620, to: 2500, keys: 8)
    XCTAssertNil(recorder.tick(at: spot, control: false, alone: false, keys: 8, tMs: 2520))
    XCTAssertTrue(recorder.track.holds.isEmpty)
  }

  func testAStillPointerKeepsOnePointWithItsTime() {
    var recorder = AnnotatePointerRecorder(options: AnnotatePointerOptions())
    for t in stride(from: 0, through: 3000, by: 20) {
      _ = recorder.tick(at: spot, control: true, alone: true, keys: 1, tMs: t)
    }
    XCTAssertEqual(recorder.live.count, 2)
    XCTAssertEqual(recorder.end(), .hold(0))
    // Ink came on with Control still down: it doesn't start again.
    XCTAssertNil(recorder.tick(at: spot, control: true, alone: true, keys: 1, tMs: 3020))
    XCTAssertTrue(recorder.live.isEmpty)
  }

  func testTheWayIsSampledAsItMovesAndSaysWhenItLeft() {
    var recorder = AnnotatePointerRecorder(options: AnnotatePointerOptions())
    recorder.moved(to: spot, tMs: 0)
    recorder.moved(to: CGPoint(x: 140, y: 50), tMs: 16)
    recorder.moved(to: CGPoint(x: 160, y: 50), tMs: 110)
    recorder.moved(to: CGPoint(x: 160, y: 50), tMs: 400)
    recorder.moved(to: nil, tMs: 600)
    recorder.moved(to: nil, tMs: 800)
    XCTAssertEqual(
      recorder.track.samples,
      [
        AnnotatePoint(x: 100, y: 50, tMs: 0), AnnotatePoint(x: 160, y: 50, tMs: 110),
        AnnotatePoint(x: -1, y: -1, tMs: 600),
      ])
  }

  func testClicksKeepTheirNamesAndWhatIsOffIsNotKept() {
    var recorder = AnnotatePointerRecorder(options: AnnotatePointerOptions())
    XCTAssertNil(recorder.clicked(at: nil, tMs: 5, secondary: false))
    XCTAssertEqual(recorder.clicked(at: spot, tMs: 10, secondary: true), .click(0))
    let track = recorder.named([
      .click(0): AnnotatePointerName(label: "Save", role: "button"),
      .hold(3): AnnotatePointerName(label: "Gone", role: nil),
    ])
    XCTAssertEqual(
      track.clicks,
      [
        AnnotatePointerClick(
          tMs: 10, x: 100, y: 50, secondary: true, label: "Save", role: "button")
      ])

    var off = AnnotatePointerRecorder(options: .none)
    off.moved(to: spot, tMs: 0)
    XCTAssertNil(off.clicked(at: spot, tMs: 10, secondary: false))
    hold(&off, from: 0, to: 2000)
    XCTAssertNil(off.end())
    XCTAssertEqual(off.track, AnnotatePointerTrack())
  }

  func testOnlyAnotherAppsWindowIsAskedForNames() {
    func window(_ pid: Int32, layer: Int, alpha: Double = 1) -> AnnotateWindowInfo {
      AnnotateWindowInfo(
        number: 1, pid: pid, layer: layer, alpha: alpha,
        bounds: CGRect(x: 0, y: 0, width: 500, height: 500))
    }
    func pid(_ windows: [AnnotateWindowInfo]) -> Int32? {
      AnnotatePointerTarget.pid(at: spot, in: windows, own: 9)
    }
    // The ink over a menu of the app.
    XCTAssertEqual(pid([window(9, layer: 26), window(4, layer: 101), window(5, layer: 0)]), 4)
    XCTAssertNil(pid([window(9, layer: 0), window(5, layer: 0)]))
    XCTAssertEqual(pid([window(4, layer: 0, alpha: 0), window(5, layer: 0)]), 5)
    XCTAssertNil(pid([]))
  }

  func testRolesAreWordsAndTheInkColorIsSixDigits() {
    XCTAssertEqual(AnnotatePointerTarget.role("AXButton", subrole: nil), "button")
    XCTAssertEqual(AnnotatePointerTarget.role("AXRadioButton", subrole: "AXTabButton"), "tab")
    XCTAssertNil(AnnotatePointerTarget.role("AXStaticText", subrole: nil))
    XCTAssertEqual(AnnotateInkColor(hex: "#ff3b30"), .red)
    XCTAssertEqual(AnnotateInkColor(hex: "#ffffff"), AnnotateInkColor(r: 1, g: 1, b: 1))
    for wrong in ["", "ff3b30", "#ff3b3", "#ff3b300", "#gg3b30"] {
      XCTAssertNil(AnnotateInkColor(hex: wrong), wrong)
    }
  }
}
