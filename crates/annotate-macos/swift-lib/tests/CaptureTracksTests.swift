import CoreGraphics
import XCTest

@testable import AnnotateMacOS

/// The marks' and the camera's cases are the ones of
/// `apps/desktop/src/capture/video/tracks.test.ts`.
final class CaptureTracksTests: XCTestCase {
  private func kept(
    _ code: UInt16, _ modifiers: CaptureModifiers, _ characters: String?, repeated: Bool = false,
    secure: Bool = false
  ) -> [String]? {
    CaptureShortcutKeys.kept(
      keyCode: code, modifiers: modifiers, characters: characters, repeated: repeated,
      secure: secure)
  }

  func testOnlyShortcutsAreKeptAndNothingTyped() {
    // S is key 1, 2 is key 19, Space is 49, Return is 36.
    XCTAssertEqual(kept(1, .command, "s"), ["⌘", "S"])
    XCTAssertEqual(kept(19, [.shift, .command], "2"), ["⇧", "⌘", "2"])
    XCTAssertEqual(kept(49, .control, " "), ["⌃", "␣"])
    XCTAssertEqual(kept(123, .option, "\u{F702}"), ["⌥", "←"])
    XCTAssertEqual(kept(96, [], "\u{F708}"), ["F5"])
    // What people type: letters, capitals, accents and symbols, Return.
    XCTAssertNil(kept(1, [], "s"))
    XCTAssertNil(kept(1, .shift, "s"))
    XCTAssertNil(kept(14, .option, "e"))
    XCTAssertNil(kept(19, [.shift, .option], "2"))
    XCTAssertNil(kept(36, [], "\r"))
    XCTAssertNil(kept(49, .shift, " "))
    // Nothing at all in a password field, and a held key counts once.
    XCTAssertNil(kept(1, .command, "s", secure: true))
    XCTAssertNil(kept(96, [], nil, secure: true))
    XCTAssertNil(kept(1, .command, "s", repeated: true))
  }

  func testAClicksRingOpensAndAShortcutsCaptionFades() {
    let clicks = [CaptureClick(tMs: 1000, x: 0.5, y: 0.5), CaptureClick(tMs: 1200, x: 0, y: 1)]
    XCTAssertEqual(CaptureMarks.clicks(clicks, at: 900).count, 0)
    let shown = CaptureMarks.clicks(clicks, at: 1250)
    XCTAssertEqual(shown.map { $0.progress }, [0.5, 0.1])
    XCTAssertEqual(CaptureMarks.clicks(clicks, at: 1500).map { $0.click.x }, [0])
    XCTAssertEqual(CaptureMarks.clickRadius(0.5), 0.023, accuracy: 0.0001)

    let keys = [
      CaptureKeyPress(tMs: 1000, keys: ["⌘", "C"]), CaptureKeyPress(tMs: 2000, keys: ["⌘", "V"]),
    ]
    XCTAssertNil(CaptureMarks.keys(keys, at: 999))
    XCTAssertEqual(CaptureMarks.keys(keys, at: 1500)?.keys, ["⌘", "C"])
    XCTAssertEqual(CaptureMarks.keys(keys, at: 2000)?.keys, ["⌘", "V"])
    XCTAssertEqual(CaptureMarks.keys(keys, at: 3275)?.alpha ?? 0, 0.5, accuracy: 0.0001)
    XCTAssertNil(CaptureMarks.keys(keys, at: 3400))
  }

  func testTheCameraIsWhereItWasOrWhereTheEditPutsIt() {
    let corner = CaptureCameraPlace(x: 0.8, y: 0.7, width: 0.1, height: 0.2, radius: 0.5)
    let middle = CaptureCameraPlace(x: 0.4, y: 0.4, width: 0.2, height: 0.2, radius: 0.18)
    var track = CaptureCameraTrack()
    track.add(corner, tMs: 40)
    track.add(corner, tMs: 80)
    track.add(middle, tMs: 5000)
    XCTAssertEqual(track.moves.count, 2)
    XCTAssertEqual(CaptureMarks.camera(track.moves, fixed: nil, at: 0), corner)
    XCTAssertEqual(CaptureMarks.camera(track.moves, fixed: nil, at: 4999), corner)
    XCTAssertEqual(CaptureMarks.camera(track.moves, fixed: nil, at: 5000), middle)
    XCTAssertEqual(CaptureMarks.camera(track.moves, fixed: middle, at: 0), middle)
    for step in 0..<1000 {
      let x = Double(step) / 1000
      track.add(
        CaptureCameraPlace(x: x, y: 0, width: 0.1, height: 0.1, radius: 0.5), tMs: 6000 + step)
    }
    XCTAssertEqual(track.moves.count, CaptureCameraTrack.limit)
    XCTAssertEqual(track.moves.last?.place.x, 0.999)
  }

  func testAnExportHearsTheTracksItHasAtTheirVolumes() throws {
    func request(_ more: String) throws -> CaptureExportRequest {
      let json = """
        {"video": "/a.mp4", "out_path": "/b.mp4", "width": 100, "height": 100, "fps": 30,
         "clips": [{"start_ms": 0, "end_ms": 1000}], "zooms": [],
         "backdrop": {"colors": [], "angle": 0, "padding": 0, "radius": 0, "shadow": 0}\(more)}
        """
      return try JSONDecoder().decode(CaptureExportRequest.self, from: Data(json.utf8))
    }
    let old = try request("")
    XCTAssertEqual(old.sounds, [CaptureSound(path: "/a.mp4", gain: 1)])
    XCTAssertEqual(old.picturePath, "/a.mp4")
    XCTAssertNil(old.cameraPath)

    let parts = """
      , "parts": {"screen": "/s.mp4", "camera": "/c.mp4", "microphone": "/m.m4a",
      "system": "/y.m4a"}, "volumes": {"microphone": 0, "system": 0.5}
      """
    let apart = try request(parts)
    XCTAssertEqual(apart.sounds, [CaptureSound(path: "/y.m4a", gain: 0.5)])
    XCTAssertEqual(apart.picturePath, "/s.mp4")
    XCTAssertEqual(apart.cameraPath, "/c.mp4")
    let hidden = try request(parts + ", \"camera_hidden\": true")
    XCTAssertEqual(hidden.picturePath, "/s.mp4")
    XCTAssertNil(hidden.cameraPath)
    XCTAssertEqual(try request(parts + ", \"muted\": true").sounds, [])
  }
}

final class CaptureDrawingTests: XCTestCase {
  private let shift: UInt64 = 0x2_0000 | 0x2
  private let command: UInt64 = 0x10_0000 | 0x8

  func testADrawKeyIsModifiersOnly() {
    XCTAssertEqual(CaptureDrawKey("Shift")?.isHeld(shift), true)
    XCTAssertEqual(CaptureDrawKey("ShiftRight")?.isHeld(shift), false)
    XCTAssertEqual(CaptureDrawKey("Shift")?.isHeld(shift | command), false)
    XCTAssertEqual(CaptureDrawKey("Super+Shift")?.isHeld(shift | command), true)
    XCTAssertNil(CaptureDrawKey("Shift+KeyA"))
    XCTAssertNil(CaptureDrawKey(""))
  }

  func testShiftDrawsOnlyWhileHeldAloneAndNeverWhileTyping() {
    var hold = CaptureDrawHold(keys: [CaptureDrawKey("Shift")].compactMap { $0 })
    hold.keyDown()
    hold.flags(shift)
    XCTAssertTrue(hold.isArmed)
    hold.keyDown()
    XCTAssertFalse(hold.isArmed)
    hold.flags(shift)
    XCTAssertFalse(hold.isArmed)
    hold.flags(0)
    hold.flags(shift)
    XCTAssertTrue(hold.isArmed)
    // ⇧⌘ on the way to a shortcut, let go one after the other.
    hold.flags(shift | command)
    hold.flags(shift)
    XCTAssertFalse(hold.isArmed)
  }
}
