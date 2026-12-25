// Drawing on the screen while it records: a modifier held alone lends the
// pointer to an ink overlay, a drag draws, and the stroke fades as Annotate's
// does. The overlay is left out of the capture like every panel here, so the
// recorder draws the same strokes into the movie itself, which also puts
// them in a recording of one window.
//
// The modifier is Shift by default, which people also type with. So it only
// counts while it is the only thing held, any key pressed meanwhile ends it
// until it is let go, and a click that never moves is handed to the app
// below.

import AppKit
import CoreGraphics
import Foundation

extension CaptureModifiers {
  /// Caps Lock and Fn are left out: neither is part of a shortcut here.
  init(flags: UInt64) {
    self = []
    if flags & 0x4_0000 != 0 { insert(.control) }
    if flags & 0x8_0000 != 0 { insert(.option) }
    if flags & 0x2_0000 != 0 { insert(.shift) }
    if flags & 0x10_0000 != 0 { insert(.command) }
  }
}

/// Modifiers that draw while held alone, one side of each or either.
struct CaptureDrawKey: Equatable {
  private(set) var modifiers: CaptureModifiers = []
  /// The device-dependent bits (`NX_DEVICE…KEYMASK`) that must be down.
  private(set) var sides: UInt64 = 0

  private static let names: [String: (CaptureModifiers, UInt64)] = [
    "control": (.control, 0), "controlleft": (.control, 0x1), "controlright": (.control, 0x2000),
    "alt": (.option, 0), "altleft": (.option, 0x20), "altright": (.option, 0x40),
    "shift": (.shift, 0), "shiftleft": (.shift, 0x2), "shiftright": (.shift, 0x4),
    "super": (.command, 0), "metaleft": (.command, 0x8), "metaright": (.command, 0x10),
  ]

  /// "Shift", "ShiftLeft", "Control+Alt"; nil with any other key in it.
  init?(_ shortcut: String) {
    for part in shortcut.lowercased().split(separator: "+") {
      guard let (modifier, side) = Self.names[String(part)] else { return nil }
      modifiers.insert(modifier)
      sides |= side
    }
    if modifiers.isEmpty { return nil }
  }

  func isHeld(_ flags: UInt64) -> Bool {
    CaptureModifiers(flags: flags) == modifiers && flags & sides == sides
  }
}

/// Whether the pointer draws, from the modifiers down and the keys pressed.
struct CaptureDrawHold {
  let keys: [CaptureDrawKey]
  private(set) var isArmed = false
  private var held: CaptureModifiers = []
  /// Another modifier or key joined: nothing draws until all are let go.
  private var spoiled = false

  init(keys: [CaptureDrawKey]) {
    self.keys = keys
  }

  mutating func flags(_ flags: UInt64) {
    held = CaptureModifiers(flags: flags)
    if held.isEmpty {
      spoiled = false
    } else if !keys.contains(where: { held.isSubset(of: $0.modifiers) }) {
      spoiled = true
    }
    isArmed = !spoiled && keys.contains { $0.isHeld(flags) }
  }

  mutating func keyDown() {
    guard !held.isEmpty else { return }
    spoiled = true
    isArmed = false
  }
}

/// The strokes, shared with the recorder, which draws them on its queue.
final class CaptureInk {
  private struct Shared {
    var strokes: AnnotateStrokeRecorder
  }

  private let shared: AnnotateLocked<Shared>
  private let start = CaptureInk.seconds()

  init(size: CGSize) {
    shared = AnnotateLocked(Shared(strokes: AnnotateStrokeRecorder(size: size)))
  }

  private static func seconds() -> Double {
    AnnotateHostClock.timebase.seconds(AnnotateHostClock.now())
  }

  private var nowMs: Int { Int((Self.seconds() - start) * 1000) }

  var shows: Bool { !visible().isEmpty }

  func begin(_ point: CGPoint) {
    let now = nowMs
    shared.update { $0.strokes.begin(.drag, at: point, tMs: now) }
  }

  func add(_ point: CGPoint) {
    let now = nowMs
    shared.update { $0.strokes.add(point, tMs: now) }
  }

  func end() {
    let now = nowMs
    shared.update { $0.strokes.end(tMs: now) }
  }

  /// Forgets every stroke; the area may have another size now.
  func clear(size: CGSize) {
    shared.update { $0.strokes = AnnotateStrokeRecorder(size: size) }
  }

  func visible() -> [(points: [CGPoint], alpha: Double)] {
    let now = nowMs
    return AnnotateInkLook.visible(shared.get().strokes, nowMs: now).map { shown in
      (points: shown.stroke.points.map { CGPoint(x: $0.x, y: $0.y) }, alpha: shown.alpha)
    }
  }

  /// What shows now, clear elsewhere; nil when nothing does.
  func picture(width: Int, height: Int) -> CGImage? {
    let strokes = visible()
    let size = shared.get().strokes.size
    guard !strokes.isEmpty, size.width > 0, size.height > 0,
      let space = CGColorSpace(name: CGColorSpace.sRGB),
      let context = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return nil }
    context.translateBy(x: 0, y: CGFloat(height))
    context.scaleBy(x: CGFloat(width) / size.width, y: -CGFloat(height) / size.height)
    AnnotateInkView.draw(strokes, color: .red, in: context)
    return context.makeImage()
  }
}

/// The overlay over what records. Main thread.
final class CaptureDrawing {
  /// Closer than this to where it was pressed, it is a click.
  static let slop: CGFloat = 3

  let ink: CaptureInk
  private let panel: AnnotateInkPanel
  private var hold: CaptureDrawHold
  private var isRecording: () -> Bool = { false }
  private var timer: Timer?
  private var keyDowns: UInt32 = 0
  private var pressed: CGPoint?
  private var moved = false
  /// The pointer is the apps' until then, for a click handed on.
  private var lentUntil = Date.distantPast
  private var showed = false
  private var takes = false

  /// Nil when no key draws.
  init?(keys: [CaptureDrawKey], on screen: AnnotateScreen, region: CGRect) {
    guard !keys.isEmpty else { return nil }
    hold = CaptureDrawHold(keys: keys)
    ink = CaptureInk(size: region.size)
    panel = AnnotateInkPanel(screen: screen, region: region)
  }

  func start(_ isRecording: @escaping () -> Bool) {
    self.isRecording = isRecording
    keyDowns = Self.countKeyDowns()
    panel.inkView.onMouse = { [weak self] kind, point in self?.mouse(kind, point) }
    // The first step of a scroll lends the pointer to the app below for the rest.
    panel.inkView.onPass = { [weak self] _ in self?.lend(for: 1) }
    panel.orderFrontRegardless()
    let timer = Timer(timeInterval: 1 / 60, repeats: true) { [weak self] _ in self?.tick() }
    RunLoop.main.add(timer, forMode: .common)
    self.timer = timer
  }

  func close() {
    timer?.invalidate()
    timer = nil
    panel.inkView.onMouse = nil
    panel.inkView.onPass = nil
    panel.orderOut(nil)
    panel.close()
  }

  /// The recorded window moved, in AppKit's global points.
  func follow(_ frame: CGRect) {
    guard frame != panel.frame else { return }
    if frame.size != panel.frame.size {
      pressed = nil
      ink.clear(size: frame.size)
    }
    panel.setFrame(frame, display: true)
  }

  func clear() {
    pressed = nil
    ink.clear(size: panel.frame.size)
  }

  /// How many keys went down so far, whichever they were: it says nothing
  /// about them and needs no permission.
  private static func countKeyDowns() -> UInt32 {
    CGEventSource.counterForEventType(.combinedSessionState, eventType: .keyDown)
  }

  private func tick() {
    hold.flags(CGEventSource.flagsState(.combinedSessionState).rawValue)
    let count = Self.countKeyDowns()
    if count != keyDowns {
      keyDowns = count
      hold.keyDown()
    }
    let draws = hold.isArmed && isRecording() && Date() >= lentUntil
    // A stroke goes on until the button is let go.
    take(draws || pressed != nil)
    let strokes = ink.visible()
    if !strokes.isEmpty || showed {
      panel.inkView.scene = AnnotateInkScene(strokes: strokes)
      panel.inkView.needsDisplay = true
    }
    showed = !strokes.isEmpty
  }

  /// Asks the window server only when it changes, not on every tick.
  private func take(_ takes: Bool) {
    guard takes != self.takes else { return }
    self.takes = takes
    panel.takesPointer(takes)
  }

  private func mouse(_ kind: AnnotateMouse, _ point: CGPoint) {
    switch kind {
    case .down:
      pressed = point
      moved = false
    case .dragged:
      guard let pressed else { return }
      if !moved {
        guard hypot(point.x - pressed.x, point.y - pressed.y) >= Self.slop else { return }
        moved = true
        ink.begin(pressed)
      }
      ink.add(point)
    case .up:
      guard pressed != nil else { return }
      pressed = nil
      if moved { ink.end() } else { handOn() }
    }
  }

  private func lend(for seconds: TimeInterval) {
    guard pressed == nil else { return }
    lentUntil = Date().addingTimeInterval(seconds)
    take(false)
  }

  /// A click without a drag was meant for the app below, such as Shift and
  /// a click to select up to there. Posting it needs Accessibility; without
  /// it, clicking again reaches the app.
  private func handOn() {
    guard AXIsProcessTrusted(), let at = CGEvent(source: nil)?.location else {
      lend(for: 1)
      return
    }
    let flags = CGEventSource.flagsState(.combinedSessionState)
    lend(for: 0.25)
    // The window server needs a moment to stop sending clicks here.
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
      for type in [CGEventType.leftMouseDown, .leftMouseUp] {
        let event = CGEvent(
          mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: .left)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
      }
    }
  }
}
