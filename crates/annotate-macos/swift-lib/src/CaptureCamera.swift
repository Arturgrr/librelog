// The camera in a recording: a round bubble on the screen to place where
// it should be, left out of the capture itself, and its last picture for
// the recorder to draw into the movie at the same place. Dragging moves
// it; a click changes its size, and a double click its shape. The windows
// live on the main thread, the pictures on their own queue.

import AVFoundation
import AppKit

enum CaptureCameraLook {
  /// The bubble's sides, in points; a click goes to the next.
  static let sides: [CGFloat] = [160, 220, 110]
  static let inset: CGFloat = 24
  /// The corners of the square shape, as a share of its side.
  static let corner: CGFloat = 0.18
}

final class CaptureCameraView: NSView {
  let preview: AVCaptureVideoPreviewLayer
  var onMove: (() -> Void)?
  var onClick: (() -> Void)?
  var onDoubleClick: (() -> Void)?
  private var grabbed: (mouse: NSPoint, origin: NSPoint)?
  private var moved = false

  init(session: AVCaptureSession, side: CGFloat) {
    preview = AVCaptureVideoPreviewLayer(session: session)
    super.init(frame: NSRect(x: 0, y: 0, width: side, height: side))
    wantsLayer = true
    layer?.masksToBounds = true
    layer?.borderWidth = 1
    layer?.borderColor = CGColor(gray: 1, alpha: 0.25)
    layer?.backgroundColor = CGColor(gray: 0.08, alpha: 1)
    preview.videoGravity = .resizeAspectFill
    if let connection = preview.connection, connection.isVideoMirroringSupported {
      connection.automaticallyAdjustsVideoMirroring = false
      connection.isVideoMirrored = true
    }
    layer?.addSublayer(preview)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { nil }

  override func layout() {
    super.layout()
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    preview.frame = bounds
    CATransaction.commit()
  }

  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  override func resetCursorRects() {
    addCursorRect(bounds, cursor: .openHand)
  }

  override func mouseDown(with event: NSEvent) {
    guard let window else { return }
    grabbed = (NSEvent.mouseLocation, window.frame.origin)
    moved = false
  }

  override func mouseDragged(with event: NSEvent) {
    guard let grabbed, let window else { return }
    let mouse = NSEvent.mouseLocation
    let (dx, dy) = (mouse.x - grabbed.mouse.x, mouse.y - grabbed.mouse.y)
    if !moved, hypot(dx, dy) < 4 { return }
    moved = true
    window.setFrameOrigin(NSPoint(x: grabbed.origin.x + dx, y: grabbed.origin.y + dy))
    onMove?()
  }

  override func mouseUp(with event: NSEvent) {
    grabbed = nil
    guard !moved else { return }
    if event.clickCount == 2 { onDoubleClick?() } else { onClick?() }
  }
}

final class CaptureCamera: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
  private struct Shared {
    var pixels: CVPixelBuffer?
    var rect = CGRect.zero
    var radius: CGFloat = 0.5
  }

  private let session = AVCaptureSession()
  private let queue = DispatchQueue(label: "librelog.capture.camera")
  private let shared = AnnotateLocked(Shared())
  private let panel: AnnotatePanel
  private let view: CaptureCameraView
  private var side = 0
  private var round = true
  /// What records, in AppKit's global points.
  private var region: CGRect

  /// Asks for the camera if nobody has; false when it is not allowed. Off
  /// the main thread.
  static func allowed() -> Bool { allowed(.video) }

  static func allowed(_ kind: AVMediaType) -> Bool {
    switch AVCaptureDevice.authorizationStatus(for: kind) {
    case .authorized: return true
    case .notDetermined:
      let answer = AnnotateLocked(false)
      let done = DispatchSemaphore(value: 0)
      AVCaptureDevice.requestAccess(for: kind) { granted in
        answer.set(granted)
        done.signal()
      }
      _ = done.wait(timeout: .now() + 120)
      return answer.get()
    default: return false
    }
  }

  /// Main thread; nil when there is no camera to use.
  init?(region: CGRect) {
    guard let device = AVCaptureDevice.default(for: .video),
      let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input)
    else { return nil }
    self.region = region
    let first = CaptureCameraLook.sides[0]
    view = CaptureCameraView(session: session, side: first)
    panel = AnnotatePanel(
      frame: NSRect(x: 0, y: 0, width: first, height: first), level: CaptureLevels.camera)
    super.init()
    session.beginConfiguration()
    session.sessionPreset = .high
    session.addInput(input)
    let output = AVCaptureVideoDataOutput()
    output.alwaysDiscardsLateVideoFrames = true
    output.videoSettings = [
      kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA
    ]
    output.setSampleBufferDelegate(self, queue: queue)
    if session.canAddOutput(output) { session.addOutput(output) }
    session.commitConfiguration()
    panel.contentView = view
    panel.hasShadow = true
    panel.ignoresMouseEvents = false
    view.onMove = { [weak self] in self?.publish() }
    view.onClick = { [weak self] in self?.nextSize() }
    view.onDoubleClick = { [weak self] in self?.switchShape() }
    shape()
    home()
  }

  func show() {
    panel.orderFrontRegardless()
    let session = session
    queue.async { session.startRunning() }
  }

  /// A new region to record: the bubble goes to its corner, unless it is
  /// already inside.
  func place(in region: CGRect) {
    self.region = region
    if region.contains(panel.frame) { publish() } else { home() }
  }

  /// The recorded window moved: the bubble goes with it.
  func follow(_ region: CGRect) {
    guard region != self.region else { return }
    let origin = panel.frame.origin
    let by = CGPoint(x: region.minX - self.region.minX, y: region.minY - self.region.minY)
    self.region = region
    panel.setFrameOrigin(NSPoint(x: origin.x + by.x, y: origin.y + by.y))
    publish()
  }

  func close() {
    view.onMove = nil
    view.onClick = nil
    view.onDoubleClick = nil
    panel.orderOut(nil)
    panel.close()
    let session = session
    queue.async { session.stopRunning() }
  }

  /// Any thread.
  func frame() -> CaptureCameraFrame? {
    let now = shared.get()
    guard let pixels = now.pixels else { return nil }
    return CaptureCameraFrame(pixels: pixels, rect: now.rect, radius: now.radius)
  }

  private func home() {
    let size = panel.frame.size
    let inset = CaptureCameraLook.inset
    panel.setFrameOrigin(
      NSPoint(
        x: max(region.maxX - inset - size.width, region.minX), y: region.minY + inset))
    publish()
  }

  private func nextSize() {
    side = (side + 1) % CaptureCameraLook.sides.count
    let length = CaptureCameraLook.sides[side]
    let old = panel.frame
    panel.setFrame(
      NSRect(x: old.midX - length / 2, y: old.midY - length / 2, width: length, height: length),
      display: true)
    shape()
    publish()
  }

  private func switchShape() {
    // The first click of the two changed the size: back to it.
    side = (side + CaptureCameraLook.sides.count - 2) % CaptureCameraLook.sides.count
    round.toggle()
    nextSize()
  }

  private func shape() {
    let share = round ? 0.5 : CaptureCameraLook.corner
    view.layer?.cornerRadius = view.bounds.width * share
    view.layer?.cornerCurve = round ? .circular : .continuous
    panel.invalidateShadow()
  }

  private func publish() {
    guard region.width > 0, region.height > 0 else { return }
    let frame = panel.frame
    let rect = CGRect(
      x: (frame.minX - region.minX) / region.width, y: (region.maxY - frame.maxY) / region.height,
      width: frame.width / region.width, height: frame.height / region.height)
    let radius = round ? 0.5 : CaptureCameraLook.corner
    shared.update {
      $0.rect = rect
      $0.radius = radius
    }
  }

  func captureOutput(
    _ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer,
    from connection: AVCaptureConnection
  ) {
    guard let pixels = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
    shared.update { $0.pixels = pixels }
  }
}
